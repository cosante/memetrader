//! The engine kill switch. One alert while it is tripped, keyed on the
//! trip time so re-reading the same trip yields the same id.

use std::path::PathBuf;

use chrono::{DateTime, Utc};
use kill::{FileKillSwitch, KillFilePath, KillReason, KillSwitch};

use crate::{
    stable_id, Alert, AlertSource, AlertsError, AlertsResult, Audience, Category, Severity,
};

pub struct KillFileSource {
    path: PathBuf,
}

impl KillFileSource {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }
}

fn describe(reason: &KillReason) -> String {
    match reason {
        KillReason::OwnerManual { note: Some(n) } => format!("Tripped by the owner: {n}"),
        KillReason::OwnerManual { note: None } => "Tripped by the owner.".to_string(),
        KillReason::PolicyBreach { detail } => format!("Policy breach: {detail}"),
        KillReason::Automated { source, detail } => format!("Automated stop by {source}: {detail}"),
    }
}

impl AlertSource for KillFileSource {
    fn name(&self) -> &'static str {
        "kill"
    }

    fn collect(&self, since: DateTime<Utc>) -> AlertsResult<Vec<Alert>> {
        let switch = FileKillSwitch::new(KillFilePath::new(self.path.clone()));
        let state = switch.state().map_err(|e| AlertsError::Source {
            source_name: "kill",
            message: e.to_string(),
        })?;
        let Some(trip) = state.trip else {
            return Ok(Vec::new());
        };
        if trip.tripped_at < since {
            // Still tripped, but older than the window: the owner asked
            // for recent alerts only. Keep it out; `memetrader-kill
            // status` is the place to read the standing state.
            return Ok(Vec::new());
        }
        let at = trip.tripped_at.to_rfc3339();
        Ok(vec![Alert {
            id: stable_id(&["kill", &at, trip.reason.label()]),
            occurred_at: trip.tripped_at,
            severity: Severity::Critical,
            category: Category::KillSwitch,
            audience: Audience::Owner,
            title: format!("Kill switch tripped ({})", trip.reason.label()),
            summary: format!(
                "{} Every send is refused until the owner clears it with `memetrader-kill untrip`.",
                crate::sources::clip(&describe(&trip.reason), 400)
            ),
            subject: None,
            links: Vec::new(),
            source: "kill".to_string(),
        }])
    }
}
