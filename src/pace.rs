use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use reqwest::{RequestBuilder, StatusCode, header::RETRY_AFTER};
use tokio::time::Instant;

#[derive(Clone, Copy, Debug)]
pub struct Pace {
    pub tries: u32,
    pub base: Duration,
    pub gap: Duration,
    pub patience: Duration,
}

const LONGEST_WAIT: Duration = Duration::from_secs(10);

#[derive(Default)]
pub struct Slot(Mutex<Option<Instant>>);

impl Slot {
    async fn wait(&self, gap: Duration) {
        let now = Instant::now();
        let at = {
            let mut next = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            let at = next.map_or(now, |at| at.max(now));
            *next = Some(at + gap);
            at
        };
        tokio::time::sleep_until(at).await;
    }
}

impl Default for Pace {
    fn default() -> Self {
        Self {
            tries: 6,
            base: Duration::from_secs(1),
            gap: Duration::from_millis(25),
            patience: Duration::from_secs(60),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Stopped {
    Unreachable,
    Status(u16, String),
}

pub fn busy(status: u16) -> bool {
    status == StatusCode::TOO_MANY_REQUESTS.as_u16() || status >= 500
}

pub async fn send(
    pace: Pace,
    slot: Option<&Slot>,
    request: impl Fn() -> RequestBuilder,
    retry: impl Fn(u16, &str) -> bool,
) -> Result<String, Stopped> {
    let mut attempt = 0;
    loop {
        attempt += 1;
        let mut wait = pace.base * 2u32.pow(attempt - 1);
        if let Some(slot) = slot {
            slot.wait(pace.gap).await;
        }
        let stopped = match request().send().await {
            Err(_) => Stopped::Unreachable,
            Ok(response) => {
                let status = response.status();
                if let Some(seconds) = response
                    .headers()
                    .get(RETRY_AFTER)
                    .and_then(|value| value.to_str().ok()?.parse().ok())
                {
                    wait = wait.max(Duration::from_secs(seconds));
                }
                let body = response.text().await.unwrap_or_default();
                if status.is_success() {
                    return Ok(body);
                }
                if !retry(status.as_u16(), &body) {
                    return Err(Stopped::Status(status.as_u16(), body));
                }
                Stopped::Status(status.as_u16(), body)
            }
        };
        if attempt >= pace.tries || wait > LONGEST_WAIT.max(pace.base * 16) {
            return Err(stopped);
        }
        let status = match &stopped {
            Stopped::Status(status, _) => *status,
            Stopped::Unreachable => 0,
        };
        tracing::warn!(status, attempt, "asked to wait");
        tokio::time::sleep(wait.min(LONGEST_WAIT)).await;
    }
}
