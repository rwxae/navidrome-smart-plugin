use anyhow::Error;
use nd_pdk::host::task::{self, QueueConfig};
use serde::{Deserialize, Serialize};

use crate::playlist::{generate_daily_mixes, generate_my_vibe};

const QUEUE_NAME: &str = "main";

pub fn create_queue() -> Result<(), Error> {
    task::create_queue(
        QUEUE_NAME,
        QueueConfig {
            concurrency: 1,
            max_retries: 0,
            backoff_ms: 1000,
            delay_ms: 0,
            retention_ms: 1000 * 60 * 10,
        },
    )
}

pub fn clear_queue() -> Result<i64, Error> {
    task::clear_queue(QUEUE_NAME)
}

pub fn match_queue(candidate: &str) -> bool {
    candidate == QUEUE_NAME
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Task {
    pub user: String,
    pub kind: TaskKind,
}

#[derive(Debug, Deserialize, Serialize)]
pub enum TaskKind {
    MyVibe,
    DailyMix,
}

impl Task {
    pub fn new(user: &str, kind: TaskKind) -> Self {
        Self {
            user: user.to_owned(),
            kind,
        }
    }

    pub fn enqueue(&self) -> Result<(), Error> {
        let payload = serde_json::to_vec(self)?;
        task::enqueue(QUEUE_NAME, payload)?;
        Ok(())
    }

    pub fn dispatch(&self) -> Result<(), Error> {
        match self.kind {
            TaskKind::MyVibe => generate_my_vibe(&self.user),
            TaskKind::DailyMix => generate_daily_mixes(&self.user),
        }
    }
}

impl TryFrom<&[u8]> for Task {
    type Error = serde_json::Error;

    fn try_from(value: &[u8]) -> Result<Self, Self::Error> {
        serde_json::from_slice::<Self>(value)
    }
}
