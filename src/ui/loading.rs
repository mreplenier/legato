//! What the project's background readings have got to, for the indicator
//! beside the zoom.
//!
//! Opening a project starts readings nobody is waiting on yet — every
//! dataset's metrics, every object's history — and they decide whether the
//! first click answers at once or after a second. Without a word about them, a
//! panel that opens half-filled reads as a bug; with one, it reads as "not
//! there yet". The readings count themselves as they go, and this answers from
//! those counters alone: asking costs no request to DSS, so the window can
//! ask often.

use crate::i18n::tr;
use std::sync::Mutex;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::{Duration, Instant};

use serde::Serialize;

use super::{Server, project_key};
use crate::dss::Client;

/// One background reading's counters. `total` is zero while what there is to
/// read is not known yet.
pub(crate) struct Progress {
    total: AtomicI64,
    done: AtomicI64,
    failed: AtomicI64,
    clock: Mutex<Clock>,
}

struct Clock {
    started: Instant,
    /// `None` while running.
    finished: Option<Instant>,
    /// Why part of it could not be read, said where it stopped.
    note: String,
    /// The readings share one lane and some take turns in it, so a reading's
    /// clock counts only its own turn: started together, the history would
    /// otherwise show four minutes of which most were the metrics'.
    /// `waiting_for` names what it is queued behind, so the wait is said
    /// rather than hidden.
    waiting_for: String,
    wait_from: Instant,
    waited: Duration,
}

impl Progress {
    pub fn new() -> Progress {
        let now = Instant::now();
        Progress {
            total: AtomicI64::new(0),
            done: AtomicI64::new(0),
            failed: AtomicI64::new(0),
            clock: Mutex::new(Clock {
                started: now,
                finished: None,
                note: String::new(),
                waiting_for: String::new(),
                wait_from: now,
                waited: Duration::ZERO,
            }),
        }
    }

    pub fn add_total(&self, n: i64) {
        self.total.fetch_add(n, Ordering::Relaxed);
    }

    pub fn step(&self, ok: bool) {
        self.done.fetch_add(1, Ordering::Relaxed);
        if !ok {
            self.failed.fetch_add(1, Ordering::Relaxed);
        }
    }

    pub fn set_note(&self, note: String) {
        let mut c = self.clock.lock().unwrap();
        if c.note.is_empty() {
            c.note = note;
        }
    }

    /// Stops the clock until `resume`, while the reading is queued behind the
    /// one named.
    pub fn wait(&self, behind: &str) {
        let mut c = self.clock.lock().unwrap();
        if c.waiting_for.is_empty() {
            c.waiting_for = behind.to_string();
            c.wait_from = Instant::now();
        }
    }

    pub fn resume(&self) {
        let mut c = self.clock.lock().unwrap();
        if !c.waiting_for.is_empty() {
            let waited = c.wait_from.elapsed();
            c.waited += waited;
            c.waiting_for.clear();
        }
    }

    pub fn finish(&self) {
        self.clock.lock().unwrap().finished = Some(Instant::now());
    }

    pub fn task(&self, id: &str, label: &str) -> LoadTask {
        let c = self.clock.lock().unwrap();
        let end = c.finished.unwrap_or_else(Instant::now);
        let mut idle = c.waited;
        if !c.waiting_for.is_empty() {
            idle += end.saturating_duration_since(c.wait_from);
        }
        LoadTask {
            id: id.to_string(),
            label: label.to_string(),
            done: self.done.load(Ordering::Relaxed),
            total: self.total.load(Ordering::Relaxed),
            failed: self.failed.load(Ordering::Relaxed),
            running: c.finished.is_none(),
            note: c.note.clone(),
            waiting: c.waiting_for.clone(),
            elapsed_ms: end.saturating_duration_since(c.started).saturating_sub(idle).as_millis() as i64,
        }
    }
}

/// One reading as the indicator shows it.
#[derive(Serialize, Debug)]
pub(crate) struct LoadTask {
    pub id: String,
    pub label: String,
    pub done: i64,
    /// Zero while the reading does not know yet how much there is.
    pub total: i64,
    #[serde(skip_serializing_if = "is_zero")]
    pub failed: i64,
    pub running: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// The reading this one is queued behind; its clock is stopped meanwhile.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub waiting: String,
    /// The time spent reading, waits excluded.
    #[serde(rename = "elapsedMs")]
    pub elapsed_ms: i64,
}

fn is_zero(n: &i64) -> bool {
    *n == 0
}

/// Also what the history says it waits behind.
pub(crate) fn details_label() -> &'static str {
    tr("Metrics and durations", "Métriques et durées")
}

impl Server {
    /// The background readings of `project`, as they stand: in memory, no
    /// request to DSS. A reading that was never started is left out rather
    /// than shown as waiting: nothing is going to fill it.
    pub(crate) fn flow_loading(&self, client: &Client, project: &str) -> Vec<LoadTask> {
        let key = project_key(client, project);
        let mut tasks = vec![];
        if let Some(job) = self.details_job(&key) {
            tasks.push(job.prog.task("details", details_label()));
        }
        if let Some(prog) = self.history_progress(&key) {
            tasks.push(prog.task("history", tr("Git history", "Historique Git")));
        }
        tasks
    }
}
