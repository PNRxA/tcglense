//! What the print assistant proposed to one life counter, in `life_device_proposals`: all its
//! token may print. A proposal is good for [`PROPOSAL_TTL`] (judged here, on read, whatever the
//! prune has done) and prints at most once — [`print_once`] queues the job and stamps the row
//! with it in one transaction, so a confirmation that is repeated, or sent twice at once, finds
//! the first one's job. One that printed keeps answering for as long as its row exists, past
//! the ten minutes too: a late retry must never be told that nothing was queued.
//!
//! Rows say what to print, never what was said.

use std::time::Duration;

use chrono::{DateTime, Utc};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, ConnectionTrait, DatabaseConnection, DbErr,
    EntityTrait, QueryFilter, Set, TransactionTrait, sea_query::Expr,
};

use super::{PRINTED_PROPOSAL_RETENTION, PROPOSAL_TTL};
use crate::{
    auth::secret::generate_secret,
    devices::{DeviceKind, store},
    entities::{life_device_proposal, prelude::LifeDeviceProposal},
    error::AppError,
    handlers::printers::dto::SlipRequest,
    printers::jobs::{self, Enqueue, NewJob},
};

/// What a proposal prints.
#[derive(Debug, Clone, PartialEq)]
pub enum Subject {
    /// A catalog card's external id, in [`super::DEVICE_GAME`].
    Card(String),
    /// A slip, already validated (a custom token's art is its card's id, looked up again when
    /// it prints).
    Slip(SlipRequest),
}

/// A device's proposal, as it stands now.
#[derive(Debug)]
pub enum Found {
    /// Not printed yet, and still good.
    Open { id: i32, subject: Subject },
    /// It became this job.
    Printed(i32),
}

/// Remember `subjects` for `device_id`: the ids to give the device, in order. `None` when the
/// device was unpaired meanwhile (nothing is remembered). Takes the device's row lock first,
/// so an unpair can't slip between the two.
pub async fn remember(
    db: &DatabaseConnection,
    device_id: i32,
    user_id: i32,
    subjects: Vec<Subject>,
) -> Result<Option<Vec<String>>, AppError> {
    let txn = db.begin().await?;
    if !store::lock_for_write(&txn, DeviceKind::LifeCounter, device_id, user_id).await? {
        txn.rollback().await?;
        return Ok(None);
    }
    let now = Utc::now();
    let mut ids = Vec::with_capacity(subjects.len());
    for subject in subjects {
        let proposal_id = generate_secret();
        let (card_id, slip) = match subject {
            Subject::Card(card_id) => (Some(card_id), None),
            Subject::Slip(slip) => (None, Some(slip_json(&slip)?)),
        };
        life_device_proposal::ActiveModel {
            device_id: Set(device_id),
            proposal_id: Set(proposal_id.clone()),
            card_id: Set(card_id),
            slip: Set(slip),
            job_id: Set(None),
            created_at: Set(now),
            ..Default::default()
        }
        .insert(&txn)
        .await?;
        ids.push(proposal_id);
    }
    txn.commit().await?;
    Ok(Some(ids))
}

fn slip_json(slip: &SlipRequest) -> Result<String, AppError> {
    serde_json::to_string(slip).map_err(|err| AppError::Internal(format!("slip proposal: {err}")))
}

/// The proposal `device_id` was given as `proposal_id`. `None` for an unknown one, another
/// device's, or one whose time is up unprinted.
pub async fn find(
    db: &DatabaseConnection,
    device_id: i32,
    proposal_id: &str,
    now: DateTime<Utc>,
) -> Result<Option<Found>, AppError> {
    let Some(row) = LifeDeviceProposal::find()
        .filter(life_device_proposal::Column::DeviceId.eq(device_id))
        .filter(life_device_proposal::Column::ProposalId.eq(proposal_id))
        .one(db)
        .await?
    else {
        return Ok(None);
    };
    if let Some(job_id) = row.job_id {
        return Ok(Some(Found::Printed(job_id)));
    }
    if row.created_at <= now - PROPOSAL_TTL {
        return Ok(None);
    }
    let subject = match (row.card_id, row.slip) {
        (Some(card_id), None) => Subject::Card(card_id),
        (None, Some(slip)) => Subject::Slip(
            serde_json::from_str(&slip)
                .map_err(|err| AppError::Internal(format!("slip proposal {}: {err}", row.id)))?,
        ),
        _ => {
            return Err(AppError::Internal(format!(
                "proposal {} is neither a card nor a slip",
                row.id
            )));
        }
    };
    Ok(Some(Found::Open {
        id: row.id,
        subject,
    }))
}

/// What [`print_once`] came to.
pub enum PrintOnce {
    /// The queue's own answer; a job only when it is `Queued`.
    Enqueued(Enqueue),
    /// It was printed first by another confirmation: that one's job.
    Already(i32),
    /// The proposal is gone (the device was unpaired, or the prune took it).
    Gone,
    /// The commit's outcome was lost and couldn't be read back: the job may exist or not.
    Unknown,
}

/// How long [`settle`] may take before the answer is "unknown".
const SETTLE_WITHIN: Duration = Duration::from_secs(5);

/// What a proposal turned out to be after a commit that reported an error.
#[derive(Debug, PartialEq, Eq)]
enum Settled {
    /// It is this job.
    Job(i32),
    /// It is no job, and the failed commit can't make it one any more.
    NotQueued,
    /// Neither can be said.
    Unknown,
}

/// What became of the proposal row `id`. A commit can fail to answer and still have happened, or
/// still be about to: the connection went, not the transaction. So this takes the row's lock
/// before it reads. The transaction in question holds that lock until it is over, one way or the
/// other, which makes an unstamped row read under it a definite "not queued"; a plain read
/// would not be. No lock in time, no database or no row (deleted since, stamped or not) is
/// [`Settled::Unknown`].
async fn settle(db: &DatabaseConnection, id: i32, within: Duration) -> Settled {
    let read = async {
        let txn = db.begin().await?;
        let row = lock(&txn, id).await?;
        txn.rollback().await?;
        Ok::<_, DbErr>(row)
    };
    match tokio::time::timeout(within, read).await {
        Ok(Ok(Some(row))) => row.job_id.map_or(Settled::NotQueued, Settled::Job),
        Ok(Ok(None)) | Err(_) => Settled::Unknown,
        Ok(Err(err)) => {
            tracing::warn!(error = %err, proposal = id, "could not settle a proposal's print");
            Settled::Unknown
        }
    }
}

/// Take the proposal row's lock (a no-op write), then read it. `None` when it is gone.
async fn lock<C: ConnectionTrait>(
    txn: &C,
    id: i32,
) -> Result<Option<life_device_proposal::Model>, DbErr> {
    LifeDeviceProposal::update_many()
        .col_expr(
            life_device_proposal::Column::ProposalId,
            Expr::col(life_device_proposal::Column::ProposalId).into(),
        )
        .filter(life_device_proposal::Column::Id.eq(id))
        .exec(txn)
        .await?;
    LifeDeviceProposal::find_by_id(id).one(txn).await
}

/// Queue `job` for the proposal row `id`, unless it already became one. One transaction: the
/// printer's row lock, then the proposal's (the lock order in `devices::store`), then the job
/// and the stamp together — so there is no moment at which a proposal is spent without its job,
/// and anything but a job leaves it to be tried again. An `Err` means this attempt queued
/// nothing: a commit that fails is settled first ([`settle`]). The TTL is not judged a second time: it
/// was confirmed in time, however long the render took.
pub async fn print_once(
    db: &DatabaseConnection,
    id: i32,
    user_id: i32,
    printer_id: i32,
    job: NewJob,
) -> Result<PrintOnce, AppError> {
    let txn = db.begin().await?;
    if !store::lock_for_write(&txn, DeviceKind::Printer, printer_id, user_id).await? {
        txn.rollback().await?;
        return Ok(PrintOnce::Enqueued(Enqueue::NotFound));
    }
    let Some(row) = lock(&txn, id).await? else {
        txn.rollback().await?;
        return Ok(PrintOnce::Gone);
    };
    if let Some(job_id) = row.job_id {
        txn.rollback().await?;
        return Ok(PrintOnce::Already(job_id));
    }
    let Some(queued) = jobs::insert_locked(&txn, printer_id, user_id, job).await? else {
        txn.rollback().await?;
        return Ok(PrintOnce::Enqueued(Enqueue::QueueFull));
    };
    LifeDeviceProposal::update_many()
        .col_expr(life_device_proposal::Column::JobId, Expr::value(queued.id))
        .filter(life_device_proposal::Column::Id.eq(id))
        .exec(&txn)
        .await?;
    if let Err(err) = txn.commit().await {
        tracing::warn!(error = %err, proposal = id, "a print's commit failed; settling it");
        return match settle(db, id, SETTLE_WITHIN).await {
            Settled::Job(job_id) if job_id == queued.id => {
                Ok(PrintOnce::Enqueued(Enqueue::Queued(queued)))
            }
            // Ours was rolled back, and another confirmation got in since.
            Settled::Job(job_id) => Ok(PrintOnce::Already(job_id)),
            Settled::NotQueued => Err(err.into()),
            Settled::Unknown => Ok(PrintOnce::Unknown),
        };
    }
    Ok(PrintOnce::Enqueued(Enqueue::Queued(queued)))
}

/// Delete the proposals nothing can ask about any more: unprinted ones past
/// [`PROPOSAL_TTL`], printed ones past [`PRINTED_PROPOSAL_RETENTION`] (the device prune).
pub async fn prune(db: &DatabaseConnection) -> Result<u64, AppError> {
    let now = Utc::now();
    Ok(LifeDeviceProposal::delete_many()
        .filter(
            Condition::any()
                .add(
                    life_device_proposal::Column::JobId
                        .is_null()
                        .and(life_device_proposal::Column::CreatedAt.lte(now - PROPOSAL_TTL)),
                )
                .add(life_device_proposal::Column::CreatedAt.lte(now - PRINTED_PROPOSAL_RETENTION)),
        )
        .exec(db)
        .await?
        .rows_affected)
}

/// Exactly-once under real concurrency, on either backend: run on a file-backed SQLite pool by
/// `security_tests::life_device_voice` and by `integration_pg.rs` on Postgres.
#[cfg(test)]
pub(crate) mod checks {
    use sea_orm::PaginatorTrait;

    use super::*;
    use crate::{
        entities::{paired_device, prelude::PrintJob, print_job},
        printers::MAX_QUEUED_JOBS_PER_PRINTER,
    };

    async fn device(db: &DatabaseConnection, user_id: i32, kind: DeviceKind) -> i32 {
        paired_device::ActiveModel {
            user_id: Set(user_id),
            name: Set("Desk".into()),
            created_at: Set(Utc::now()),
            kind: Set(kind.slug().into()),
            ..Default::default()
        }
        .insert(db)
        .await
        .expect("device")
        .id
    }

    fn job() -> NewJob {
        NewJob {
            title: "Treasure".into(),
            card_id: None,
            copies: 1,
            height: 1,
            raster: vec![0; 48],
        }
    }

    /// The row id behind a fresh proposal of `device_id`'s.
    async fn proposal(db: &DatabaseConnection, device_id: i32, user_id: i32) -> i32 {
        let subject = Subject::Card("card-1".into());
        let ids = remember(db, device_id, user_id, vec![subject.clone()])
            .await
            .unwrap()
            .expect("paired");
        match find(db, device_id, &ids[0], Utc::now()).await.unwrap() {
            Some(Found::Open { id, subject: found }) => {
                assert_eq!(found, subject);
                id
            }
            other => panic!("{other:?}"),
        }
    }

    /// What a lost commit is taken for, by what its transaction did or is still doing.
    async fn settles(db: &DatabaseConnection, counter: i32, user_id: i32) {
        const LONG: Duration = Duration::from_secs(10);
        let stamp = LifeDeviceProposal::update_many()
            .col_expr(life_device_proposal::Column::JobId, Expr::value(4_242));

        // Rolled back.
        let id = proposal(db, counter, user_id).await;
        assert_eq!(settle(db, id, LONG).await, Settled::NotQueued);

        // Not over yet: an unstamped row is all a plain read would see, and it proves nothing.
        let open = db.begin().await.unwrap();
        let mine = life_device_proposal::Column::Id.eq(id);
        stamp.filter(mine).exec(&open).await.unwrap();
        let short = Duration::from_millis(300);
        assert_eq!(settle(db, id, short).await, Settled::Unknown);

        // Over while it is waited for.
        let waiting = tokio::spawn({
            let db = db.clone();
            async move { settle(&db, id, LONG).await }
        });
        tokio::time::sleep(short).await;
        assert!(!waiting.is_finished());
        open.commit().await.unwrap();
        assert_eq!(waiting.await.unwrap(), Settled::Job(4_242));

        // Gone: it may have printed first.
        LifeDeviceProposal::delete_by_id(id).exec(db).await.unwrap();
        assert_eq!(settle(db, id, LONG).await, Settled::Unknown);
    }

    /// Print a fresh proposal while every commit that queues a job is made to fail: refused as a
    /// definite failure, and printable once `heal` has put the database right.
    pub(crate) async fn check_failed_commit(db: &DatabaseConnection, heal: &str) {
        let user_id = crate::test_support::insert_user(db, "commit@example.com").await;
        let counter = device(db, user_id, DeviceKind::LifeCounter).await;
        let printer = device(db, user_id, DeviceKind::Printer).await;
        let id = proposal(db, counter, user_id).await;
        let before = PrintJob::find().count(db).await.unwrap();
        assert!(print_once(db, id, user_id, printer, job()).await.is_err());
        assert_eq!(PrintJob::find().count(db).await.unwrap(), before);
        db.execute_unprepared(heal).await.unwrap();
        assert!(matches!(
            print_once(db, id, user_id, printer, job()).await.unwrap(),
            PrintOnce::Enqueued(Enqueue::Queued(_))
        ));
    }

    pub(crate) async fn check(db: &DatabaseConnection) {
        let user_id = crate::test_support::insert_user(db, "once@example.com").await;
        let counter = device(db, user_id, DeviceKind::LifeCounter).await;
        let printers = [
            device(db, user_id, DeviceKind::Printer).await,
            device(db, user_id, DeviceKind::Printer).await,
        ];
        for round in 1..=5 {
            let id = proposal(db, counter, user_id).await;
            // Eight confirmations at once, over two printers.
            let tasks: Vec<_> = (0..8)
                .map(|n| {
                    let (db, printer) = (db.clone(), printers[n % 2]);
                    tokio::spawn(async move {
                        match print_once(&db, id, user_id, printer, job()).await.unwrap() {
                            PrintOnce::Enqueued(Enqueue::Queued(row)) => (true, row.id),
                            PrintOnce::Already(job_id) => (false, job_id),
                            _ => panic!("refused"),
                        }
                    })
                })
                .collect();
            let mut answers = Vec::new();
            for task in tasks {
                answers.push(task.await.unwrap());
            }
            assert_eq!(answers.iter().filter(|(queued, _)| *queued).count(), 1);
            assert!(answers.iter().all(|(_, job_id)| *job_id == answers[0].1));
            assert_eq!(PrintJob::find().count(db).await.unwrap(), round);
        }

        // A full queue and a printer that isn't theirs leave it to be tried again.
        let id = proposal(db, counter, user_id).await;
        let waiting = PrintJob::find()
            .filter(print_job::Column::PrinterId.eq(printers[0]))
            .count(db)
            .await
            .unwrap();
        for _ in waiting..MAX_QUEUED_JOBS_PER_PRINTER {
            jobs::enqueue(db, printers[0], user_id, job())
                .await
                .unwrap();
        }
        let attempt = |printer| print_once(db, id, user_id, printer, job());
        assert!(matches!(
            attempt(printers[0]).await.unwrap(),
            PrintOnce::Enqueued(Enqueue::QueueFull)
        ));
        assert!(matches!(
            attempt(counter).await.unwrap(),
            PrintOnce::Enqueued(Enqueue::NotFound)
        ));
        assert!(matches!(
            attempt(printers[1]).await.unwrap(),
            PrintOnce::Enqueued(Enqueue::Queued(_))
        ));

        settles(db, counter, user_id).await;

        // Unpaired in between: nothing to remember, and nothing left to print.
        let id = proposal(db, counter, user_id).await;
        assert!(
            store::unpair(db, DeviceKind::LifeCounter, counter, user_id)
                .await
                .unwrap()
        );
        let late = print_once(db, id, user_id, printers[1], job()).await;
        assert!(matches!(late.unwrap(), PrintOnce::Gone));
        let subject = Subject::Card("card-1".into());
        let late = remember(db, counter, user_id, vec![subject]).await;
        assert_eq!(late.unwrap(), None);
    }
}
