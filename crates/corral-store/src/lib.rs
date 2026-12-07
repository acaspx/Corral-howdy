//! The append-only, hash-chained SQLite event store (ADR-002, system design §6, security model
//! T11).
//!
//! - One `events` table in WAL mode, one row per event. Triggers refuse `UPDATE` and `DELETE`.
//! - Each run is a hash chain: an event's `hash` is SHA-256 over the previous event's hash and the
//!   event's canonical JSON ([`Event::to_json`]). The first event of a run chains from
//!   [`GENESIS`].
//! - [`Store::open`] verifies every chain in one ordered query. If anything was edited, removed or
//!   forged, the store reopens **read-only** and [`Store::integrity`] says where, so the app can
//!   show a banner. History stays readable.
//! - Reads load a run's events in one ordered query (AGENTS.md: no N+1).
//! - [`Store::fail_orphaned_runs`] is the launch-time crash recovery: runs left unfinished by a
//!   crash or force-quit end with `run.failed { app_restarted }` (system design §8).
//! - [`Store`] is the supervisor's [`EventLog`].
//!
//! Not here yet: projections (TP-STORE-02), blob offload over 64 KB (TP-STORE-03) and the
//! Keychain-MACed head hash that catches a rewrite of a whole run or a truncated tail
//! (TP-STORE-06).

use corral_core::event::{Event, EventBody, EventError, EventKind, FailureReason, RunFailed};
use corral_core::ids::{AgentId, RunId, SpanId};
use corral_core::supervisor::{EventLog, LogError};
use corral_core::usage_rank::{Deploy, deploys};
use rusqlite::{
    Connection, OpenFlags, OptionalExtension, Transaction, TransactionBehavior, params,
};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

/// The `prev_hash` of a run's first event.
pub const GENESIS: &str = "0000000000000000000000000000000000000000000000000000000000000000";

/// How long a writer waits for another writer's transaction before giving up.
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS events (
    id             INTEGER PRIMARY KEY,
    run_id         TEXT    NOT NULL,
    seq            INTEGER NOT NULL,
    ts             INTEGER NOT NULL,
    kind           TEXT    NOT NULL,
    span_id        TEXT    NOT NULL,
    parent_span_id TEXT,
    payload_json   TEXT    NOT NULL,
    prev_hash      TEXT    NOT NULL,
    hash           TEXT    NOT NULL,
    UNIQUE (run_id, seq)
);
-- Finding events by kind and time: the newest runs (recent_runs) and this month's spend.
CREATE INDEX IF NOT EXISTS events_kind_ts ON events (kind, ts);
CREATE TRIGGER IF NOT EXISTS events_no_update BEFORE UPDATE ON events
    BEGIN SELECT RAISE(ABORT, 'events are append-only'); END;
CREATE TRIGGER IF NOT EXISTS events_no_delete BEFORE DELETE ON events
    BEGIN SELECT RAISE(ABORT, 'events are append-only'); END;
";

const COLUMNS: &str =
    "run_id, seq, ts, kind, span_id, parent_span_id, payload_json, prev_hash, hash";

/// The most runs [`Store::recent_runs`] returns.
pub const MAX_RECENT_RUNS: usize = 200;

/// How a run ended, or that it hasn't.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunOutcome {
    /// No `run.completed`, `run.failed` or `run.cancelled` yet.
    Running,
    /// `run.completed`.
    Completed,
    /// `run.failed`.
    Failed,
    /// `run.cancelled`.
    Cancelled,
}

/// One run as the trace viewer lists it (TP-TV-10).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunSummary {
    /// The run.
    pub run_id: RunId,
    /// Its agent, from its `run.queued`.
    pub agent_id: AgentId,
    /// The prompt, as given (agent text for a surface to clean).
    pub prompt: String,
    /// When it was queued.
    pub queued_ms: u64,
    /// When it ended, if it has.
    pub ended_ms: Option<u64>,
    /// How it ended.
    pub outcome: RunOutcome,
    /// What it cost: the sum of its `usage.reported`.
    pub cost_micro_usd: u64,
}

/// One `usage.reported`, with whose run it was: what seeds the budget's monthly caps at launch
/// (TP-BUD-07).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spend {
    /// The run's agent, from its `run.queued`.
    pub agent: AgentId,
    /// When the usage was reported.
    pub ts_ms: u64,
    /// What the provider billed.
    pub cost_micro_usd: u64,
}

/// What went wrong in the store.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    /// SQLite reported an error.
    #[error("database error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    /// An event couldn't be serialized or read back.
    #[error(transparent)]
    Event(#[from] EventError),
    /// The event's `seq` isn't the next one for its run.
    #[error("run {run_id}: expected seq {expected}, got {got}")]
    OutOfOrder {
        /// The run.
        run_id: RunId,
        /// The next seq the run accepts.
        expected: u64,
        /// The seq that was offered.
        got: u64,
    },
    /// The store failed verification and accepts no writes.
    #[error("the event store is read-only because its history failed verification")]
    ReadOnly,
    /// A stored value is out of range (for example a negative `seq`).
    #[error("corrupt row: {0}")]
    Corrupt(String),
    /// Another thread panicked while holding the store.
    #[error("the store's lock is poisoned")]
    Poisoned,
}

/// Whether the history on disk is the history Corral wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Integrity {
    /// Every run's hash chain checks out.
    Verified,
    /// The first place verification failed.
    Tampered {
        /// The run whose chain broke.
        run_id: RunId,
        /// The event where it broke (for a removed event, the one that's missing).
        seq: u64,
        /// What didn't match.
        reason: String,
    },
}

impl Integrity {
    /// The banner text the app shows when the history was changed, or `None` when it's intact.
    pub fn banner(&self) -> Option<String> {
        match self {
            Integrity::Verified => None,
            Integrity::Tampered { run_id, seq, .. } => Some(format!(
                "Corral's history was changed outside the app (run {run_id}, event {seq}). \
                 History is read-only until you review it."
            )),
        }
    }
}

/// The event store. It's `Send + Sync`, and several stores (or processes) can share one
/// database file.
#[derive(Debug)]
pub struct Store {
    conn: Mutex<Connection>,
    integrity: Integrity,
    path: PathBuf,
}

impl Store {
    /// Opens (or creates) the store at `path` and verifies every run's chain. A store whose
    /// history fails verification still opens, read-only, with [`Store::integrity`] saying where.
    pub fn open(path: &Path) -> Result<Self, StoreError> {
        let conn = Connection::open(path)?;
        configure(&conn)?;
        conn.execute_batch(SCHEMA)?;

        let integrity = verify(&conn)?;
        let conn = match integrity {
            Integrity::Verified => conn,
            Integrity::Tampered { .. } => {
                drop(conn);
                let ro = Connection::open_with_flags(
                    path,
                    OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
                )?;
                ro.busy_timeout(BUSY_TIMEOUT)?;
                ro
            }
        };
        Ok(Self {
            conn: Mutex::new(conn),
            integrity,
            path: path.to_owned(),
        })
    }

    /// The result of the verification done when the store opened.
    pub fn integrity(&self) -> &Integrity {
        &self.integrity
    }

    /// True when the history failed verification: reads work, appends are refused.
    pub fn is_read_only(&self) -> bool {
        self.integrity != Integrity::Verified
    }

    /// Where the database lives.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Appends `event` as the next event of its run and returns its hash. `event.seq` must be
    /// exactly one more than the run's last seq (1 for a new run).
    pub fn append(&self, event: &Event) -> Result<String, StoreError> {
        if self.is_read_only() {
            return Err(StoreError::ReadOnly);
        }
        let mut conn = self.lock()?;
        // IMMEDIATE takes the write lock up front, so two writers can't both read the same tail.
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

        let tail: Option<(i64, String)> = tx
            .query_row(
                "SELECT seq, hash FROM events WHERE run_id = ?1 ORDER BY seq DESC LIMIT 1",
                params![event.run_id.as_str()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let (expected, prev_hash) = match tail {
            Some((seq, hash)) => (from_db(seq, "seq")? + 1, hash),
            None => (1, GENESIS.to_owned()),
        };
        if event.seq != expected {
            return Err(StoreError::OutOfOrder {
                run_id: event.run_id.clone(),
                expected,
                got: event.seq,
            });
        }

        let hash = insert(&tx, event, &prev_hash)?;
        tx.commit()?;
        Ok(hash)
    }

    /// Launch-time crash recovery. Every run whose last event isn't an ending (`run.completed`,
    /// `run.failed`, `run.cancelled`, `session.closed`) was cut off by a crash or force-quit: it
    /// gets `run.failed { app_restarted }` at time `now_ms`. Returns those runs, sorted.
    /// Idempotent. One query finds the runs; the new events go in one transaction.
    pub fn fail_orphaned_runs(&self, now_ms: u64) -> Result<Vec<RunId>, StoreError> {
        if self.is_read_only() {
            return Err(StoreError::ReadOnly);
        }
        let mut conn = self.lock()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let tails: Vec<(String, i64, String, String, String)> = {
            let mut stmt = tx.prepare(
                "SELECT e.run_id, e.seq, e.kind, e.span_id, e.hash FROM events e
                 JOIN (SELECT run_id, MAX(seq) AS last FROM events GROUP BY run_id) t
                   ON e.run_id = t.run_id AND e.seq = t.last
                 ORDER BY e.run_id",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })?;
            rows.collect::<Result<_, _>>()?
        };

        let mut failed = Vec::new();
        for (run_id, seq, kind, span_id, hash) in tails {
            if is_ending(kind.parse::<EventKind>()?) {
                continue;
            }
            let event = Event {
                run_id: RunId::from(run_id.as_str()),
                seq: from_db(seq, "seq")? + 1,
                ts: now_ms,
                span_id: SpanId::from(span_id.as_str()),
                parent_span_id: None,
                body: EventBody::RunFailed(RunFailed {
                    reason: FailureReason::AppRestarted,
                    message: "Corral quit before this run finished.".into(),
                }),
            };
            insert(&tx, &event, &hash)?;
            failed.push(event.run_id);
        }
        tx.commit()?;
        Ok(failed)
    }

    /// Every event of `run_id`, in `seq` order, in one query. Empty if the run doesn't exist.
    pub fn read_run(&self, run_id: &RunId) -> Result<Vec<Event>, StoreError> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare_cached(&format!(
            "SELECT {COLUMNS} FROM events WHERE run_id = ?1 ORDER BY seq"
        ))?;
        let rows = stmt.query_map(params![run_id.as_str()], Row::read)?;
        rows.map(|row| row?.event()).collect()
    }

    /// The newest runs, newest first, at most `limit` (and at most [`MAX_RECENT_RUNS`]): one
    /// query for the runs' `run.queued`, `usage.reported` and ending events, projected in memory.
    pub fn recent_runs(&self, limit: usize) -> Result<Vec<RunSummary>, StoreError> {
        let limit = i64::try_from(limit.min(MAX_RECENT_RUNS))
            .map_err(|_| StoreError::Corrupt("the run limit doesn't fit".into()))?;
        let conn = self.lock()?;
        let mut stmt = conn.prepare_cached(&format!(
            "SELECT {COLUMNS} FROM events \
             WHERE kind IN ('run.queued', 'usage.reported', 'run.completed', 'run.failed', \
                            'run.cancelled') \
               AND run_id IN (SELECT run_id FROM events WHERE kind = 'run.queued' \
                              ORDER BY ts DESC, id DESC LIMIT ?1) \
             ORDER BY id"
        ))?;
        let rows = stmt.query_map(params![limit], Row::read)?;
        let mut runs: Vec<RunSummary> = Vec::new();
        let mut index: HashMap<RunId, usize> = HashMap::new();
        for row in rows {
            let event = row?.event()?;
            let run_id = event.run_id.clone();
            let ended = |outcome: RunOutcome| (Some(event.ts), outcome);
            let (ended_ms, outcome) = match event.body {
                EventBody::RunQueued(queued) => {
                    index.insert(run_id.clone(), runs.len());
                    runs.push(RunSummary {
                        run_id,
                        agent_id: queued.agent_id,
                        prompt: queued.prompt,
                        queued_ms: event.ts,
                        ended_ms: None,
                        outcome: RunOutcome::Running,
                        cost_micro_usd: 0,
                    });
                    continue;
                }
                EventBody::UsageReported(usage) => {
                    let run = summary(&mut runs, &index, &run_id)?;
                    run.cost_micro_usd = run.cost_micro_usd.saturating_add(usage.cost_micro_usd);
                    continue;
                }
                EventBody::RunCompleted(_) => ended(RunOutcome::Completed),
                EventBody::RunFailed(_) => ended(RunOutcome::Failed),
                EventBody::RunCancelled(_) => ended(RunOutcome::Cancelled),
                EventBody::RunStarted(_)
                | EventBody::PlanUpdated(_)
                | EventBody::ModelRequest(_)
                | EventBody::ModelDelta(_)
                | EventBody::ModelResponse(_)
                | EventBody::ToolRequested(_)
                | EventBody::PolicyDecided(_)
                | EventBody::CheckpointOpened(_)
                | EventBody::CheckpointResolved(_)
                | EventBody::ToolStarted(_)
                | EventBody::ToolResult(_)
                | EventBody::BudgetWarned(_)
                | EventBody::RunPaused(_)
                | EventBody::RunResumed(_)
                | EventBody::SessionClosed(_) => {
                    return Err(StoreError::Corrupt(format!(
                        "the run list query returned {}",
                        event.kind().as_str()
                    )));
                }
            };
            let run = summary(&mut runs, &index, &run_id)?;
            run.ended_ms = ended_ms;
            run.outcome = outcome;
        }
        // Newest first; runs queued in the same millisecond, the later-logged first.
        runs.reverse();
        runs.sort_by_key(|run| std::cmp::Reverse(run.queued_ms));
        Ok(runs)
    }

    /// Every deploy (`run.queued`) at or after `since_ms`, in log order: what seeds the corral's
    /// usage order at launch (TP-USAGE-06). One query.
    pub fn deploys_since(&self, since_ms: u64) -> Result<Vec<Deploy>, StoreError> {
        let since = to_db(since_ms, "since")?;
        let conn = self.lock()?;
        let mut stmt = conn.prepare_cached(&format!(
            "SELECT {COLUMNS} FROM events WHERE kind = 'run.queued' AND ts >= ?1 ORDER BY id"
        ))?;
        let rows = stmt.query_map(params![since], Row::read)?;
        let mut events = Vec::new();
        for row in rows {
            events.push(row?.event()?);
        }
        Ok(deploys(&events))
    }

    /// Every `usage.reported` at or after `since_ms`, with its run's agent, in log order: one query
    /// for those events and their runs' `run.queued`, projected in memory.
    pub fn spend_since(&self, since_ms: u64) -> Result<Vec<Spend>, StoreError> {
        let since = to_db(since_ms, "since")?;
        let conn = self.lock()?;
        let mut stmt = conn.prepare_cached(&format!(
            "SELECT {COLUMNS} FROM events \
             WHERE (kind = 'usage.reported' AND ts >= ?1) \
                OR (kind = 'run.queued' AND run_id IN \
                    (SELECT run_id FROM events WHERE kind = 'usage.reported' AND ts >= ?1)) \
             ORDER BY id"
        ))?;
        let rows = stmt.query_map(params![since], Row::read)?;
        let mut agents: HashMap<RunId, AgentId> = HashMap::new();
        let mut spends = Vec::new();
        for row in rows {
            let event = row?.event()?;
            match event.body {
                EventBody::RunQueued(queued) => {
                    agents.insert(event.run_id, queued.agent_id);
                }
                EventBody::UsageReported(usage) => {
                    // A run's `run.queued` is its first event, so it came first.
                    let agent = agents.get(&event.run_id).cloned().ok_or_else(|| {
                        StoreError::Corrupt(format!(
                            "{} reported usage before it was queued",
                            event.run_id
                        ))
                    })?;
                    spends.push(Spend {
                        agent,
                        ts_ms: event.ts,
                        cost_micro_usd: usage.cost_micro_usd,
                    });
                }
                EventBody::RunStarted(_)
                | EventBody::PlanUpdated(_)
                | EventBody::ModelRequest(_)
                | EventBody::ModelDelta(_)
                | EventBody::ModelResponse(_)
                | EventBody::ToolRequested(_)
                | EventBody::PolicyDecided(_)
                | EventBody::CheckpointOpened(_)
                | EventBody::CheckpointResolved(_)
                | EventBody::ToolStarted(_)
                | EventBody::ToolResult(_)
                | EventBody::BudgetWarned(_)
                | EventBody::RunPaused(_)
                | EventBody::RunResumed(_)
                | EventBody::RunCompleted(_)
                | EventBody::RunFailed(_)
                | EventBody::RunCancelled(_)
                | EventBody::SessionClosed(_) => {
                    return Err(StoreError::Corrupt(format!(
                        "the spend query returned {}",
                        event.kind().as_str()
                    )));
                }
            }
        }
        Ok(spends)
    }

    fn lock(&self) -> Result<MutexGuard<'_, Connection>, StoreError> {
        self.conn.lock().map_err(|_| StoreError::Poisoned)
    }
}

fn configure(conn: &Connection) -> Result<(), StoreError> {
    conn.busy_timeout(BUSY_TIMEOUT)?;
    let mode: String = conn.query_row("PRAGMA journal_mode = WAL", [], |r| r.get(0))?;
    if !mode.eq_ignore_ascii_case("wal") {
        return Err(StoreError::Corrupt(format!(
            "couldn't switch to WAL mode (got {mode})"
        )));
    }
    // An audit log: durable on every commit, even across a power cut.
    conn.pragma_update(None, "synchronous", "FULL")?;
    Ok(())
}

/// Inserts `event` chained from `prev_hash` and returns its hash. Caller checked `seq`.
fn insert(tx: &Transaction<'_>, event: &Event, prev_hash: &str) -> Result<String, StoreError> {
    // Nothing key-shaped is written down (T6, TP-SEC-01): the hash chains the redacted event, so
    // what's stored is what verifies.
    let event = &redacted(event)?;
    let hash = chain_hash(prev_hash, &event.to_json()?);
    tx.execute(
        &format!("INSERT INTO events ({COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)"),
        params![
            event.run_id.as_str(),
            to_db(event.seq, "seq")?,
            to_db(event.ts, "ts")?,
            event.kind().as_str(),
            event.span_id.as_str(),
            event.parent_span_id.as_ref().map(|s| s.as_str()),
            payload_json(event)?,
            prev_hash,
            hash,
        ],
    )?;
    Ok(hash)
}

/// `event` with every key-shaped string in it redacted ([`corral_core::redact`]); the event
/// itself when there's nothing to redact.
fn redacted(event: &Event) -> Result<std::borrow::Cow<'_, Event>, StoreError> {
    let json = event.to_json()?;
    match corral_core::redact::redact(&json) {
        std::borrow::Cow::Borrowed(_) => Ok(std::borrow::Cow::Borrowed(event)),
        std::borrow::Cow::Owned(clean) => Ok(std::borrow::Cow::Owned(Event::from_json(&clean)?)),
    }
}

/// Whether a run whose last event is `kind` has ended (nothing left to recover).
fn is_ending(kind: EventKind) -> bool {
    match kind {
        EventKind::RunCompleted
        | EventKind::RunFailed
        | EventKind::RunCancelled
        | EventKind::SessionClosed => true,
        EventKind::RunQueued
        | EventKind::RunStarted
        | EventKind::PlanUpdated
        | EventKind::ModelRequest
        | EventKind::ModelDelta
        | EventKind::ModelResponse
        | EventKind::ToolRequested
        | EventKind::PolicyDecided
        | EventKind::CheckpointOpened
        | EventKind::CheckpointResolved
        | EventKind::ToolStarted
        | EventKind::ToolResult
        | EventKind::UsageReported
        | EventKind::BudgetWarned
        | EventKind::RunPaused
        | EventKind::RunResumed => false,
    }
}

impl EventLog for Store {
    fn append(&self, event: &Event) -> Result<(), LogError> {
        Store::append(self, event)
            .map(|_hash| ())
            .map_err(|e| LogError(e.to_string()))
    }
}

/// Checks every run's chain in one ordered pass. Returns the first break, if any.
fn verify(conn: &Connection) -> Result<Integrity, StoreError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {COLUMNS} FROM events ORDER BY run_id, seq"
    ))?;
    let rows = stmt.query_map([], Row::read)?;

    let mut current: Option<(String, u64, String)> = None; // (run, next seq, prev hash)
    for row in rows {
        let row = row?;
        let (expected_seq, expected_prev) = match &current {
            Some((run, next_seq, prev)) if *run == row.run_id => (*next_seq, prev.clone()),
            Some(_) | None => (1, GENESIS.to_owned()),
        };
        let tampered = |seq: u64, reason: String| Integrity::Tampered {
            run_id: RunId::from(row.run_id.as_str()),
            seq,
            reason,
        };

        let seq = from_db(row.seq, "seq")?;
        if seq != expected_seq {
            return Ok(tampered(
                expected_seq,
                format!("event {expected_seq} is missing (found {seq})"),
            ));
        }
        if row.prev_hash != expected_prev {
            return Ok(tampered(
                seq,
                "prev_hash doesn't match the event before it".into(),
            ));
        }
        let canonical = match row.event().and_then(|e| Ok(e.to_json()?)) {
            Ok(json) => json,
            Err(e) => return Ok(tampered(seq, format!("unreadable: {e}"))),
        };
        if chain_hash(&row.prev_hash, &canonical) != row.hash {
            return Ok(tampered(seq, "hash doesn't match the event".into()));
        }
        current = Some((row.run_id.clone(), seq + 1, row.hash.clone()));
    }
    Ok(Integrity::Verified)
}

/// SHA-256 over the previous hash, a newline, and the event's canonical JSON, as lowercase hex.
fn chain_hash(prev_hash: &str, canonical_json: &str) -> String {
    let mut h = Sha256::new();
    h.update(prev_hash.as_bytes());
    h.update(b"\n");
    h.update(canonical_json.as_bytes());
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// The event's `payload` object, as stored in `payload_json`.
fn payload_json(event: &Event) -> Result<String, StoreError> {
    let value = serde_json::to_value(event).map_err(|e| EventError::Malformed(e.to_string()))?;
    let payload = value
        .get("payload")
        .ok_or_else(|| EventError::Malformed("event has no payload".into()))?;
    Ok(payload.to_string())
}

fn to_db(n: u64, what: &str) -> Result<i64, StoreError> {
    i64::try_from(n).map_err(|_| StoreError::Corrupt(format!("{what} {n} is too large to store")))
}

fn from_db(n: i64, what: &str) -> Result<u64, StoreError> {
    u64::try_from(n).map_err(|_| StoreError::Corrupt(format!("{what} {n} is negative")))
}

/// One `events` row, as stored.
struct Row {
    run_id: String,
    seq: i64,
    ts: i64,
    kind: String,
    span_id: String,
    parent_span_id: Option<String>,
    payload_json: String,
    prev_hash: String,
    hash: String,
}

impl Row {
    fn read(r: &rusqlite::Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            run_id: r.get(0)?,
            seq: r.get(1)?,
            ts: r.get(2)?,
            kind: r.get(3)?,
            span_id: r.get(4)?,
            parent_span_id: r.get(5)?,
            payload_json: r.get(6)?,
            prev_hash: r.get(7)?,
            hash: r.get(8)?,
        })
    }

    /// Rebuilds the event through [`Event::from_json`], so an unknown kind or a bad payload is
    /// an error here too.
    fn event(&self) -> Result<Event, StoreError> {
        let payload: serde_json::Value = serde_json::from_str(&self.payload_json)
            .map_err(|e| EventError::Malformed(format!("payload_json: {e}")))?;
        let mut obj = serde_json::Map::new();
        obj.insert("run_id".into(), self.run_id.clone().into());
        obj.insert("seq".into(), from_db(self.seq, "seq")?.into());
        obj.insert("ts".into(), from_db(self.ts, "ts")?.into());
        obj.insert("span_id".into(), self.span_id.clone().into());
        if let Some(parent) = &self.parent_span_id {
            obj.insert("parent_span_id".into(), parent.clone().into());
        }
        obj.insert("kind".into(), self.kind.clone().into());
        obj.insert("payload".into(), payload);
        Ok(Event::from_json(
            &serde_json::Value::Object(obj).to_string(),
        )?)
    }
}

/// The listed run `run_id`, whose `run.queued` is its first event and so came first.
fn summary<'a>(
    runs: &'a mut [RunSummary],
    index: &HashMap<RunId, usize>,
    run_id: &RunId,
) -> Result<&'a mut RunSummary, StoreError> {
    index
        .get(run_id)
        .and_then(|i| runs.get_mut(*i))
        .ok_or_else(|| StoreError::Corrupt(format!("{run_id} has events before it was queued")))
}
