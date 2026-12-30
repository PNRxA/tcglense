//! The print queue: one row per raster queued for one printer.
//!
//! Lifecycle: `queued` → `sent` (the device's claim) → `printed` | `failed` (its ack), or
//! `queued` → `canceled` (the owner) | `expired` (still queued [`JOB_TTL`] after creation).
//! Delivery is **at most once**: the claim is one conditional `UPDATE … WHERE status =
//! 'queued'`, so two polls can never both get a job, and a claimed job is never handed out
//! again (a device that loses it mid-print shows `sent` forever; the user re-queues). The
//! TTL is enforced **in the claim's own predicate**, so an expired job is never delivered
//! whether or not the prune has run yet. The raster bytes are dropped on every terminal
//! transition.

use chrono::{DateTime, Utc};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DatabaseConnection, EntityTrait,
    FromQueryResult, PaginatorTrait, QueryFilter, QueryOrder, QuerySelect, Set, TransactionTrait,
    sea_query::Expr,
};
use serde::{Deserialize, Serialize};

use super::{JOB_TTL, MAX_QUEUED_JOBS_PER_PRINTER, raster::BYTES_PER_ROW};
use crate::{
    devices::{DeviceKind, store},
    entities::{prelude::PrintJob, print_job},
    error::AppError,
};

/// A job's state on the wire (and, as its `as_str`, in the `status` column).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[derive(utoipa::ToSchema)]
pub enum PrintJobStatus {
    Queued,
    Sent,
    Printed,
    Failed,
    Expired,
    Canceled,
}

impl PrintJobStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Sent => "sent",
            Self::Printed => "printed",
            Self::Failed => "failed",
            Self::Expired => "expired",
            Self::Canceled => "canceled",
        }
    }

    fn parse(stored: &str) -> Self {
        match stored {
            "queued" => Self::Queued,
            "sent" => Self::Sent,
            "printed" => Self::Printed,
            "failed" => Self::Failed,
            "canceled" => Self::Canceled,
            // Only this module writes the column; anything else reads as dead.
            _ => Self::Expired,
        }
    }
}

/// The two outcomes a device may report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AckStatus {
    Printed,
    Failed,
}

impl AckStatus {
    fn job_status(self) -> PrintJobStatus {
        match self {
            Self::Printed => PrintJobStatus::Printed,
            Self::Failed => PrintJobStatus::Failed,
        }
    }
}

/// The oldest moment a still-queued job may have been created and still be deliverable.
fn live_cutoff(now: DateTime<Utc>) -> DateTime<Utc> {
    now - JOB_TTL
}

/// A job as the owner's list shows it: every column but the raster.
#[derive(Debug, Clone, FromQueryResult)]
pub struct JobRow {
    pub id: i32,
    pub title: String,
    pub card_id: Option<String>,
    pub status: String,
    pub copies: i32,
    pub height: i32,
    pub created_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
    pub detail: Option<String>,
}

impl JobRow {
    /// The status the owner sees: a queued job past its TTL reads `expired` even before
    /// the prune has rewritten it (it can no longer be delivered).
    pub fn display_status(&self, now: DateTime<Utc>) -> PrintJobStatus {
        let stored = PrintJobStatus::parse(&self.status);
        if stored == PrintJobStatus::Queued && self.created_at <= live_cutoff(now) {
            PrintJobStatus::Expired
        } else {
            stored
        }
    }

    fn from_model(model: print_job::Model) -> Self {
        Self {
            id: model.id,
            title: model.title,
            card_id: model.card_id,
            status: model.status,
            copies: model.copies,
            height: model.height,
            created_at: model.created_at,
            finished_at: model.finished_at,
            detail: model.detail,
        }
    }
}

fn row_columns<E: QuerySelect>(select: E) -> E {
    select.select_only().columns([
        print_job::Column::Id,
        print_job::Column::Title,
        print_job::Column::CardId,
        print_job::Column::Status,
        print_job::Column::Copies,
        print_job::Column::Height,
        print_job::Column::CreatedAt,
        print_job::Column::FinishedAt,
        print_job::Column::Detail,
    ])
}

/// A validated job to queue.
pub struct NewJob {
    pub title: String,
    pub card_id: Option<String>,
    pub copies: i32,
    pub height: i32,
    pub raster: Vec<u8>,
}

pub enum Enqueue {
    Queued(JobRow),
    /// Not the caller's printer (or no such printer).
    NotFound,
    /// [`MAX_QUEUED_JOBS_PER_PRINTER`] live jobs are already waiting.
    QueueFull,
}

/// Queue `job` on `printer_id` for its owner `user_id`. One transaction that locks the
/// printer row first (a no-op `UPDATE`, which is also the ownership check), so the
/// queue-cap count and the insert are atomic against a concurrent enqueue.
pub async fn enqueue(
    db: &DatabaseConnection,
    printer_id: i32,
    user_id: i32,
    job: NewJob,
) -> Result<Enqueue, AppError> {
    let txn = db.begin().await?;
    if !store::lock_for_write(&txn, DeviceKind::Printer, printer_id, user_id).await? {
        txn.rollback().await?;
        return Ok(Enqueue::NotFound);
    }
    let Some(row) = insert_locked(&txn, printer_id, user_id, job).await? else {
        txn.rollback().await?;
        return Ok(Enqueue::QueueFull);
    };
    txn.commit().await?;
    Ok(Enqueue::Queued(row))
}

/// The queue-cap count and the insert, on a transaction that already holds the printer row's
/// lock (`store::lock_for_write`). `None` for a full queue: roll back.
pub(crate) async fn insert_locked<C: ConnectionTrait>(
    txn: &C,
    printer_id: i32,
    user_id: i32,
    job: NewJob,
) -> Result<Option<JobRow>, AppError> {
    let now = Utc::now();
    let waiting = PrintJob::find()
        .filter(print_job::Column::PrinterId.eq(printer_id))
        .filter(print_job::Column::Status.eq(PrintJobStatus::Queued.as_str()))
        .filter(print_job::Column::CreatedAt.gt(live_cutoff(now)))
        .count(txn)
        .await?;
    if waiting >= MAX_QUEUED_JOBS_PER_PRINTER {
        return Ok(None);
    }
    let inserted = print_job::ActiveModel {
        printer_id: Set(printer_id),
        user_id: Set(user_id),
        title: Set(job.title),
        card_id: Set(job.card_id),
        status: Set(PrintJobStatus::Queued.as_str().to_string()),
        copies: Set(job.copies),
        width: Set(super::raster::WIDTH_DOTS),
        height: Set(job.height),
        raster: Set(Some(job.raster)),
        detail: Set(None),
        created_at: Set(now),
        sent_at: Set(None),
        finished_at: Set(None),
        ..Default::default()
    }
    .insert(txn)
    .await?;
    Ok(Some(JobRow::from_model(inserted)))
}

/// What the device is told about the job it just claimed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClaimedJob {
    pub id: i32,
    pub width: i32,
    pub height: i32,
    pub size: usize,
    pub copies: i32,
}

/// Claim the printer's oldest live queued job (queued → sent), or `None`. At most once per
/// job: the claim is a conditional `UPDATE` that only one poll can win; a lost race simply
/// looks at the next candidate (a few tries, then "nothing" — the device polls again).
pub async fn claim_next(
    db: &DatabaseConnection,
    printer_id: i32,
) -> Result<Option<ClaimedJob>, AppError> {
    for _ in 0..4 {
        let now = Utc::now();
        let candidate: Option<(i32, i32, i32, i32)> = PrintJob::find()
            .select_only()
            .columns([
                print_job::Column::Id,
                print_job::Column::Width,
                print_job::Column::Height,
                print_job::Column::Copies,
            ])
            .filter(print_job::Column::PrinterId.eq(printer_id))
            .filter(print_job::Column::Status.eq(PrintJobStatus::Queued.as_str()))
            .filter(print_job::Column::CreatedAt.gt(live_cutoff(now)))
            .order_by_asc(print_job::Column::Id)
            .into_tuple()
            .one(db)
            .await?;
        let Some((id, width, height, copies)) = candidate else {
            return Ok(None);
        };
        let claimed = PrintJob::update_many()
            .col_expr(
                print_job::Column::Status,
                Expr::value(PrintJobStatus::Sent.as_str()),
            )
            .col_expr(print_job::Column::SentAt, Expr::value(now))
            .filter(print_job::Column::Id.eq(id))
            .filter(print_job::Column::Status.eq(PrintJobStatus::Queued.as_str()))
            .filter(print_job::Column::CreatedAt.gt(live_cutoff(now)))
            .exec(db)
            .await?;
        if claimed.rows_affected == 1 {
            let size = usize::try_from(height).unwrap_or(0) * BYTES_PER_ROW;
            return Ok(Some(ClaimedJob {
                id,
                width,
                height,
                size,
                copies,
            }));
        }
    }
    Ok(None)
}

/// The raster of the printer's own job in state `sent`, or `None` (another printer's,
/// unknown, not claimed, finished, its bytes already dropped, or claimed
/// [`super::SENT_RASTER_TTL`] ago or more — the TTL is enforced **in this read's own
/// predicate**, so the bytes stop being served on time whether or not the prune has run).
pub async fn sent_raster(
    db: &DatabaseConnection,
    printer_id: i32,
    job_id: i32,
) -> Result<Option<Vec<u8>>, AppError> {
    let raster: Option<Option<Vec<u8>>> = PrintJob::find()
        .select_only()
        .column(print_job::Column::Raster)
        .filter(print_job::Column::Id.eq(job_id))
        .filter(print_job::Column::PrinterId.eq(printer_id))
        .filter(print_job::Column::Status.eq(PrintJobStatus::Sent.as_str()))
        .filter(print_job::Column::SentAt.gt(Utc::now() - super::SENT_RASTER_TTL))
        .into_tuple()
        .one(db)
        .await?;
    Ok(raster.flatten())
}

/// The device's report on a job it claimed. `true` = accepted (`204`): the printer's own
/// `sent` job moved to the reported terminal state (raster dropped), or a repeat of the
/// same report on a job already in that state. `false` = the generic `404`.
pub async fn ack(
    db: &DatabaseConnection,
    printer_id: i32,
    job_id: i32,
    status: AckStatus,
    detail: Option<String>,
) -> Result<bool, AppError> {
    let terminal = status.job_status();
    let updated = PrintJob::update_many()
        .col_expr(print_job::Column::Status, Expr::value(terminal.as_str()))
        .col_expr(print_job::Column::Detail, Expr::value(detail))
        .col_expr(print_job::Column::FinishedAt, Expr::value(Utc::now()))
        .col_expr(
            print_job::Column::Raster,
            Expr::value(Option::<Vec<u8>>::None),
        )
        .filter(print_job::Column::Id.eq(job_id))
        .filter(print_job::Column::PrinterId.eq(printer_id))
        .filter(print_job::Column::Status.eq(PrintJobStatus::Sent.as_str()))
        .exec(db)
        .await?;
    if updated.rows_affected == 1 {
        return Ok(true);
    }
    // An idempotent repeat (the device retried after a lost 204).
    let repeat = PrintJob::find()
        .filter(print_job::Column::Id.eq(job_id))
        .filter(print_job::Column::PrinterId.eq(printer_id))
        .filter(print_job::Column::Status.eq(terminal.as_str()))
        .count(db)
        .await?;
    Ok(repeat == 1)
}

pub enum Cancel {
    Canceled,
    /// Not a job of the caller's printer.
    NotFound,
    /// The job exists but is no longer waiting (claimed, finished, expired).
    NotQueued,
}

/// The owner cancels a job still waiting in the queue.
pub async fn cancel(
    db: &DatabaseConnection,
    printer_id: i32,
    user_id: i32,
    job_id: i32,
) -> Result<Cancel, AppError> {
    let now = Utc::now();
    let canceled = PrintJob::update_many()
        .col_expr(
            print_job::Column::Status,
            Expr::value(PrintJobStatus::Canceled.as_str()),
        )
        .col_expr(print_job::Column::FinishedAt, Expr::value(now))
        .col_expr(
            print_job::Column::Raster,
            Expr::value(Option::<Vec<u8>>::None),
        )
        .filter(print_job::Column::Id.eq(job_id))
        .filter(print_job::Column::PrinterId.eq(printer_id))
        .filter(print_job::Column::UserId.eq(user_id))
        .filter(print_job::Column::Status.eq(PrintJobStatus::Queued.as_str()))
        .filter(print_job::Column::CreatedAt.gt(live_cutoff(now)))
        .exec(db)
        .await?;
    if canceled.rows_affected == 1 {
        return Ok(Cancel::Canceled);
    }
    let exists = PrintJob::find()
        .filter(print_job::Column::Id.eq(job_id))
        .filter(print_job::Column::PrinterId.eq(printer_id))
        .filter(print_job::Column::UserId.eq(user_id))
        .count(db)
        .await?;
    Ok(if exists == 1 {
        Cancel::NotQueued
    } else {
        Cancel::NotFound
    })
}

/// How many live jobs are waiting on the printer (queued and inside the TTL).
pub async fn queued_count(db: &DatabaseConnection, printer_id: i32) -> Result<u64, AppError> {
    Ok(PrintJob::find()
        .filter(print_job::Column::PrinterId.eq(printer_id))
        .filter(print_job::Column::Status.eq(PrintJobStatus::Queued.as_str()))
        .filter(print_job::Column::CreatedAt.gt(live_cutoff(Utc::now())))
        .count(db)
        .await?)
}

/// The printer's most recent jobs, newest first (never the raster).
pub async fn list(
    db: &DatabaseConnection,
    printer_id: i32,
    limit: u64,
) -> Result<Vec<JobRow>, AppError> {
    Ok(row_columns(PrintJob::find())
        .filter(print_job::Column::PrinterId.eq(printer_id))
        .order_by_desc(print_job::Column::Id)
        .limit(limit)
        .into_model::<JobRow>()
        .all(db)
        .await?)
}

/// Housekeeping, in order: mark queued jobs past their TTL `expired` (dropping the bytes),
/// drop the bytes of claimed jobs the device never fetched in time, delete rows older than
/// the retention. Returns `(expired, rasters_dropped, deleted)`.
pub async fn prune(db: &DatabaseConnection) -> Result<(u64, u64, u64), AppError> {
    let now = Utc::now();
    let expired = PrintJob::update_many()
        .col_expr(
            print_job::Column::Status,
            Expr::value(PrintJobStatus::Expired.as_str()),
        )
        .col_expr(print_job::Column::FinishedAt, Expr::value(now))
        .col_expr(
            print_job::Column::Raster,
            Expr::value(Option::<Vec<u8>>::None),
        )
        .filter(print_job::Column::Status.eq(PrintJobStatus::Queued.as_str()))
        .filter(print_job::Column::CreatedAt.lte(live_cutoff(now)))
        .exec(db)
        .await?
        .rows_affected;
    let dropped = PrintJob::update_many()
        .col_expr(
            print_job::Column::Raster,
            Expr::value(Option::<Vec<u8>>::None),
        )
        .filter(print_job::Column::Status.eq(PrintJobStatus::Sent.as_str()))
        .filter(print_job::Column::SentAt.lte(now - super::SENT_RASTER_TTL))
        .filter(print_job::Column::Raster.is_not_null())
        .exec(db)
        .await?
        .rows_affected;
    let deleted = PrintJob::delete_many()
        .filter(print_job::Column::CreatedAt.lte(now - super::JOB_RETENTION))
        .exec(db)
        .await?
        .rows_affected;
    Ok((expired, dropped, deleted))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(status: &str, age_minutes: i64, now: DateTime<Utc>) -> JobRow {
        JobRow {
            id: 1,
            title: "t".to_string(),
            card_id: None,
            status: status.to_string(),
            copies: 1,
            height: 1,
            created_at: now - chrono::Duration::minutes(age_minutes),
            finished_at: None,
            detail: None,
        }
    }

    #[test]
    fn a_queued_job_past_its_ttl_reads_expired() {
        let now = Utc::now();
        assert_eq!(
            row("queued", 1, now).display_status(now),
            PrintJobStatus::Queued
        );
        assert_eq!(
            row("queued", 11, now).display_status(now),
            PrintJobStatus::Expired
        );
        assert_eq!(
            row("sent", 60, now).display_status(now),
            PrintJobStatus::Sent
        );
        assert_eq!(
            row("printed", 60, now).display_status(now),
            PrintJobStatus::Printed
        );
    }

    #[test]
    fn statuses_round_trip_through_the_column() {
        for status in [
            PrintJobStatus::Queued,
            PrintJobStatus::Sent,
            PrintJobStatus::Printed,
            PrintJobStatus::Failed,
            PrintJobStatus::Expired,
            PrintJobStatus::Canceled,
        ] {
            assert_eq!(PrintJobStatus::parse(status.as_str()), status);
        }
    }
}
