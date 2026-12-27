use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;
use tokio::sync::watch;
use tracing::{error, warn};

use super::TunerStatus;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum IssueSeverity {
    Warning,
    Error,
}

#[derive(Clone, Debug, Serialize)]
pub struct ReceiverIssue {
    pub severity: IssueSeverity,
    pub source: String,
    pub message: String,
    pub timestamp: f64,
}

#[derive(Clone, Debug, Serialize)]
pub struct ReceiverSnapshot {
    pub status: TunerStatus,
    pub issue: Option<ReceiverIssue>,
    pub revision: u64,
}

#[derive(Clone)]
pub struct ReceiverEvents {
    snapshot: watch::Sender<ReceiverSnapshot>,
}

impl ReceiverEvents {
    pub fn new(status: TunerStatus) -> Self {
        let (snapshot, _) = watch::channel(ReceiverSnapshot {
            status,
            issue: None,
            revision: 0,
        });
        Self { snapshot }
    }

    pub fn snapshot(&self) -> ReceiverSnapshot {
        self.snapshot.borrow().clone()
    }

    pub fn subscribe(&self) -> watch::Receiver<ReceiverSnapshot> {
        self.snapshot.subscribe()
    }

    pub fn publish_success(&self, status: TunerStatus) {
        self.snapshot.send_modify(|snapshot| {
            snapshot.status = status;
            snapshot.issue = None;
            snapshot.revision += 1;
        });
    }

    fn report(&self, severity: IssueSeverity, source: &str, message: String) {
        self.snapshot.send_modify(|snapshot| {
            snapshot.issue = Some(ReceiverIssue {
                severity,
                source: source.to_owned(),
                message,
                timestamp: unix_seconds(),
            });
            snapshot.revision += 1;
        });
    }

    pub fn reporter(&self) -> ReceiverIssueReporter {
        ReceiverIssueReporter {
            events: self.clone(),
        }
    }
}

#[derive(Clone)]
pub struct ReceiverIssueReporter {
    events: ReceiverEvents,
}

impl ReceiverIssueReporter {
    pub fn error(&self, source: &str, message: impl Into<String>) {
        let message = message.into();
        error!(target: "rtl_adsb::receiver", source, error = %message, "receiver issue");
        self.events.report(IssueSeverity::Error, source, message);
    }

    #[allow(dead_code)]
    pub fn warning(&self, source: &str, message: impl Into<String>) {
        let message = message.into();
        warn!(target: "rtl_adsb::receiver", source, warning = %message, "receiver warning");
        self.events.report(IssueSeverity::Warning, source, message);
    }
}

fn unix_seconds() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
}
