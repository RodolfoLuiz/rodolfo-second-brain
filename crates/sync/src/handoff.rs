use cards::{Generation, Ticket};
use kernel::{Sha256, SourceRef};
use serde::Deserialize;

use crate::CardTask;

pub const TASK_VARIABLE: &str = "RSB_TASK";
pub const RECEIPT_VARIABLE: &str = "RSB_RECEIPT";

// Travels in the server's environment, which the model cannot write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskEnvelope {
    pub ticket: Ticket,
    pub source: SourceRef,
    pub hash: Sha256,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Wire {
    run: String,
    item: String,
    attempt: u32,
    source: String,
    hash: String,
}

impl TaskEnvelope {
    pub fn of(task: &CardTask) -> Self {
        Self {
            ticket: Ticket {
                run: task.run,
                item: task.item,
                attempt: task.attempt,
            },
            source: task.excerpt.source.clone(),
            hash: task.excerpt.hash,
        }
    }

    pub fn encode(&self) -> String {
        serde_json::json!({
            "run": self.ticket.run.to_string(),
            "item": self.ticket.item.to_string(),
            "attempt": self.ticket.attempt,
            "source": self.source.to_string(),
            "hash": self.hash.to_string(),
        })
        .to_string()
    }

    pub fn decode(text: &str) -> Option<Self> {
        let wire: Wire = serde_json::from_str(text).ok()?;
        Some(Self {
            ticket: Ticket {
                run: wire.run.parse().ok()?,
                item: wire.item.parse().ok()?,
                attempt: (wire.attempt > 0).then_some(wire.attempt)?,
            },
            source: wire.source.parse().ok()?,
            hash: wire.hash.parse().ok()?,
        })
    }

    pub fn generation(&self) -> Generation {
        Generation::Excerpt {
            ticket: self.ticket,
            source: self.source.clone(),
            hash: self.hash,
        }
    }
}
