//! The pairing cores every device kind's handlers call: the device's open and token poll,
//! and the signed-in user's preview and approve. `SessionUser` is the callers' job (a
//! delegated credential never pairs a device); one lookup core
//! (`devices::pairing::find_live`, per kind), one generic `404` for an unknown, expired,
//! already used, malformed or other-kind code. Code guessing is bounded by the 40-bit code,
//! its 10-minute life, and two limiters: the per-user General bucket and each kind's per-IP
//! claim class.

use super::dto::{
    ApprovePairingRequest, DevicePairRequest, DevicePairResponse, DeviceTokenRequest,
    PairingPreview,
};
use crate::{
    devices::{
        self, DeviceKind, MAX_DEVICE_FIELD_CHARS, MAX_DEVICE_NAME_CHARS,
        PAIRING_POLL_INTERVAL_SECS, PAIRING_TTL, codes,
        pairing::{self, Approval, Exchange},
    },
    entities::{paired_device, user},
    error::AppError,
    state::AppState,
};

/// The device opens a pairing of `kind` (unauthenticated; per-IP limited by the caller's
/// route class). `verification_url` is exactly `{PUBLIC_SITE_URL}{pair page}?code=<code>`.
pub async fn pair_for(
    state: &AppState,
    kind: DeviceKind,
    body: DevicePairRequest,
) -> Result<DevicePairResponse, AppError> {
    let model = devices::clean_optional(body.model.as_deref(), "model", MAX_DEVICE_FIELD_CHARS)?;
    let firmware =
        devices::clean_optional(body.firmware.as_deref(), "firmware", MAX_DEVICE_FIELD_CHARS)?;
    let opened = pairing::open(&state.db, kind, model, firmware).await?;
    let user_code = codes::display(&opened.user_code);
    Ok(DevicePairResponse {
        device_secret: opened.device_secret,
        verification_url: format!(
            "{}{}?code={user_code}",
            state.config.public_site_url,
            kind.pair_page()
        ),
        user_code,
        expires_in: PAIRING_TTL.num_seconds(),
        interval: PAIRING_POLL_INTERVAL_SECS,
    })
}

/// A token poll that is not the `401`.
pub enum TokenPoll {
    Pending,
    /// The token's one appearance; each kind shapes its own response around it.
    Approved {
        token: String,
        device: paired_device::Model,
    },
}

/// The device's token poll on `kind`'s route; an unknown, expired, already exchanged or
/// other-kind secret is the `401`.
pub async fn token_for(
    state: &AppState,
    kind: DeviceKind,
    body: DeviceTokenRequest,
) -> Result<TokenPoll, AppError> {
    let invalid = || AppError::Unauthorized("invalid or expired pairing".to_string());
    if body.device_secret.is_empty() || body.device_secret.len() > 128 {
        return Err(invalid());
    }
    match pairing::exchange(&state.db, kind, &body.device_secret).await? {
        Exchange::Invalid => Err(invalid()),
        Exchange::Pending => Ok(TokenPoll::Pending),
        Exchange::Approved { token, device } => Ok(TokenPoll::Approved { token, device }),
    }
}

/// What device of `kind` a typed code would pair, before the user approves it.
pub async fn preview_for(
    state: &AppState,
    kind: DeviceKind,
    code: &str,
) -> Result<PairingPreview, AppError> {
    let found = pairing::find_live(&state.db, kind, code)
        .await?
        .ok_or_else(pairing::not_found)?;
    Ok(PairingPreview {
        model: found.model,
        firmware: found.firmware,
        created_at: found.created_at,
        expires_at: found.expires_at,
    })
}

/// Pair the device of `kind` to the signed-in `user`'s account. The name is validated
/// first, so a typo never spends the code; `422` at the kind's cap.
pub async fn approve_for(
    state: &AppState,
    kind: DeviceKind,
    user: &user::Model,
    body: ApprovePairingRequest,
) -> Result<paired_device::Model, AppError> {
    let name = devices::clean_required(&body.name, "name", MAX_DEVICE_NAME_CHARS)?;
    match pairing::approve(
        &state.db,
        kind,
        user.id,
        user.session_version,
        &body.code,
        &name,
    )
    .await?
    {
        Approval::Approved(device) => Ok(device),
        Approval::NotFound => Err(pairing::not_found()),
        Approval::AtCap => Err(AppError::Validation(format!(
            "you already have the maximum of {} {}s; unpair one first",
            kind.max_per_user(),
            kind.noun()
        ))),
    }
}
