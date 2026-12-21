//! Pairing a device to an account — a device authorization flow (RFC 8628 in spirit),
//! the same for every [`DeviceKind`], each kind's codes and secrets matching only on its
//! own routes.
//!
//! 1. The device opens a pairing ([`open`]): it keeps a high-entropy `device_secret` and
//!    shows a short `user_code`; both are stored as SHA-256 only, live [`PAIRING_TTL`].
//! 2. The signed-in user types the code; [`find_live`] backs the preview and [`approve`]
//!    claims it — one validation core, single use — creating the device row (no token
//!    yet) under the password reset's per-user lock with the session generation
//!    re-checked, exactly like API-key creation, and the per-account, per-kind cap checked
//!    inside it.
//! 3. The device, polling with its secret, gets `pending` until then, and the token
//!    **exactly once** after ([`exchange`]): the exchange atomically spends the pairing and
//!    stamps the token's hash on the device row; the plaintext exists only in that
//!    response. A lost response leaves a paired device row whose token nobody holds — the
//!    user unpairs it and pairs again.

use chrono::{DateTime, Utc};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, PaginatorTrait, QueryFilter,
    Set, TransactionTrait, sea_query::Expr,
};

use super::{DeviceKind, PAIRING_TTL, codes};
use crate::{
    auth::secret::{generate_secret, sha256_hex},
    entities::{
        device_pairing, paired_device,
        prelude::{DevicePairing, PairedDevice, User},
    },
    error::AppError,
};

/// A freshly opened pairing: the two secrets in plaintext (their only appearance).
pub struct OpenedPairing {
    pub device_secret: String,
    /// Normalised (no separator); [`codes::display`] formats it.
    pub user_code: String,
}

/// Open a pairing of `kind` for a device that reported `model` / `firmware` (already
/// cleaned).
pub async fn open(
    db: &DatabaseConnection,
    kind: DeviceKind,
    model: Option<String>,
    firmware: Option<String>,
) -> Result<OpenedPairing, AppError> {
    // A 40-bit code collides with a live one essentially never; a unique-index violation is
    // retried with a fresh code a couple of times before it is a real error.
    let mut last_err = None;
    for _ in 0..3 {
        let device_secret = generate_secret();
        let user_code = codes::generate();
        let now = Utc::now();
        let inserted = device_pairing::ActiveModel {
            device_secret_hash: Set(sha256_hex(&device_secret)),
            user_code_hash: Set(codes::hash(&user_code)),
            model: Set(model.clone()),
            firmware: Set(firmware.clone()),
            created_at: Set(now),
            expires_at: Set(now + PAIRING_TTL),
            user_id: Set(None),
            device_id: Set(None),
            approved_at: Set(None),
            exchanged_at: Set(None),
            kind: Set(kind.slug().to_string()),
            ..Default::default()
        }
        .insert(db)
        .await;
        match inserted {
            Ok(_) => {
                return Ok(OpenedPairing {
                    device_secret,
                    user_code,
                });
            }
            Err(err) => last_err = Some(err),
        }
    }
    Err(last_err.map_or_else(
        || AppError::Internal("pairing insert failed".to_string()),
        AppError::from,
    ))
}

/// The one "unknown, expired, already used, malformed or another kind's" answer of preview
/// and approve.
pub fn not_found() -> AppError {
    AppError::NotFound("pairing code not found or expired".to_string())
}

/// The live, still-unapproved pairing of `kind` a typed code names — the preview, and the
/// approval's own lookup. `None` for a malformed, unknown, expired, already approved or
/// another kind's code.
pub async fn find_live<C: sea_orm::ConnectionTrait>(
    db: &C,
    kind: DeviceKind,
    typed_code: &str,
) -> Result<Option<device_pairing::Model>, AppError> {
    let Some(code) = codes::normalise(typed_code) else {
        return Ok(None);
    };
    Ok(DevicePairing::find()
        .filter(device_pairing::Column::UserCodeHash.eq(codes::hash(&code)))
        .filter(device_pairing::Column::Kind.eq(kind.slug()))
        .filter(device_pairing::Column::ApprovedAt.is_null())
        .filter(device_pairing::Column::ExpiresAt.gt(Utc::now()))
        .one(db)
        .await?)
}

/// How an approval ended.
pub enum Approval {
    Approved(paired_device::Model),
    /// Unknown / expired / already approved / malformed / another kind's — the generic 404.
    NotFound,
    /// The account already has [`DeviceKind::max_per_user`] devices of this kind; nothing
    /// written.
    AtCap,
}

/// Approve the pairing of `kind` that `typed_code` names for the signed-in session
/// `(user_id, session_version)`, naming the device `name` (already validated).
///
/// One transaction under the password reset's per-user lock
/// (`auth::refresh::lock_user_session_state`), the generation re-read under it — so an
/// approval racing a reset either lands before the reset's sweep (which then removes it) or
/// is refused — and the per-kind cap count + insert atomic. The claim itself is a
/// conditional `UPDATE … WHERE approved_at IS NULL`, so a code is approved once.
pub async fn approve(
    db: &DatabaseConnection,
    kind: DeviceKind,
    user_id: i32,
    session_version: i64,
    typed_code: &str,
    name: &str,
) -> Result<Approval, AppError> {
    let txn = db.begin().await?;
    if !crate::auth::refresh::lock_user_session_state(&txn, user_id).await? {
        txn.rollback().await?;
        return Err(AppError::Unauthorized("user no longer exists".to_string()));
    }
    let current = User::find_by_id(user_id)
        .one(&txn)
        .await?
        .map(|user| user.session_version);
    if current != Some(session_version) {
        txn.rollback().await?;
        return Err(AppError::Unauthorized("session has expired".to_string()));
    }
    let Some(pairing) = find_live(&txn, kind, typed_code).await? else {
        txn.rollback().await?;
        return Ok(Approval::NotFound);
    };
    let owned = PairedDevice::find()
        .filter(paired_device::Column::UserId.eq(user_id))
        .filter(paired_device::Column::Kind.eq(kind.slug()))
        .count(&txn)
        .await?;
    if owned >= kind.max_per_user() {
        txn.rollback().await?;
        return Ok(Approval::AtCap);
    }
    let now = Utc::now();
    let created = paired_device::ActiveModel {
        user_id: Set(user_id),
        name: Set(name.to_string()),
        model: Set(pairing.model.clone()),
        firmware: Set(pairing.firmware.clone()),
        token_hash: Set(None),
        created_at: Set(now),
        last_seen_at: Set(None),
        kind: Set(kind.slug().to_string()),
        ..Default::default()
    }
    .insert(&txn)
    .await?;
    let claimed = DevicePairing::update_many()
        .col_expr(device_pairing::Column::ApprovedAt, Expr::value(now))
        .col_expr(device_pairing::Column::UserId, Expr::value(user_id))
        .col_expr(device_pairing::Column::DeviceId, Expr::value(created.id))
        // The device's exchange window starts now.
        .col_expr(
            device_pairing::Column::ExpiresAt,
            Expr::value(now + PAIRING_TTL),
        )
        .filter(device_pairing::Column::Id.eq(pairing.id))
        .filter(device_pairing::Column::Kind.eq(kind.slug()))
        .filter(device_pairing::Column::ApprovedAt.is_null())
        .exec(&txn)
        .await?;
    if claimed.rows_affected != 1 {
        txn.rollback().await?;
        return Ok(Approval::NotFound);
    }
    txn.commit().await?;
    Ok(Approval::Approved(created))
}

/// How a device's token poll ended.
pub enum Exchange {
    /// Live and not approved yet: poll again.
    Pending,
    /// Approved: the token's one appearance.
    Approved {
        token: String,
        device: paired_device::Model,
    },
    /// Unknown, expired, already exchanged, or another kind's secret — the device starts
    /// over.
    Invalid,
}

/// The device's poll with its `device_secret`, on `kind`'s token route. See the module docs
/// for the exactly-once guarantee.
pub async fn exchange(
    db: &DatabaseConnection,
    kind: DeviceKind,
    device_secret: &str,
) -> Result<Exchange, AppError> {
    let now = Utc::now();
    let Some(pairing) = DevicePairing::find()
        .filter(device_pairing::Column::DeviceSecretHash.eq(sha256_hex(device_secret)))
        .filter(device_pairing::Column::Kind.eq(kind.slug()))
        .one(db)
        .await?
    else {
        return Ok(Exchange::Invalid);
    };
    if pairing.exchanged_at.is_some() || !is_live(pairing.expires_at, now) {
        return Ok(Exchange::Invalid);
    }
    let (Some(_), Some(device_id)) = (pairing.approved_at, pairing.device_id) else {
        return Ok(Exchange::Pending);
    };

    let token = format!("{}{}", kind.token_prefix(), generate_secret());
    let txn = db.begin().await?;
    // Spend the pairing first: only one concurrent poll can match `exchanged_at IS NULL`.
    let spent = DevicePairing::update_many()
        .col_expr(device_pairing::Column::ExchangedAt, Expr::value(now))
        .filter(device_pairing::Column::Id.eq(pairing.id))
        .filter(device_pairing::Column::Kind.eq(kind.slug()))
        .filter(device_pairing::Column::ExchangedAt.is_null())
        .filter(device_pairing::Column::ExpiresAt.gt(now))
        .exec(&txn)
        .await?;
    // …then stamp the token on the device — still there (not unpaired or swept by a
    // password reset in between), of this kind, and never given a token before.
    let stamped = if spent.rows_affected == 1 {
        PairedDevice::update_many()
            .col_expr(
                paired_device::Column::TokenHash,
                Expr::value(sha256_hex(&token)),
            )
            .filter(paired_device::Column::Id.eq(device_id))
            .filter(paired_device::Column::Kind.eq(kind.slug()))
            .filter(paired_device::Column::TokenHash.is_null())
            .exec(&txn)
            .await?
            .rows_affected
    } else {
        0
    };
    let device = if stamped == 1 {
        PairedDevice::find_by_id(device_id).one(&txn).await?
    } else {
        None
    };
    let Some(device) = device else {
        txn.rollback().await?;
        return Ok(Exchange::Invalid);
    };
    txn.commit().await?;
    Ok(Exchange::Approved { token, device })
}

fn is_live(expires_at: DateTime<Utc>, now: DateTime<Utc>) -> bool {
    expires_at > now
}
