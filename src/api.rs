use std::sync::Arc;

use rmcp::schemars::{self, JsonSchema};
use serde::Deserialize;

use crate::clef::ClefError;
use crate::domain::Config;
use crate::ops::{Effect, Operations, Refusal, operation};
use crate::work::{Failure, Mailbox, Review, preview};

#[derive(Deserialize, JsonSchema)]
pub struct Nothing {}

#[derive(Deserialize, JsonSchema)]
pub struct PreviewInput {
    #[serde(default)]
    #[schemars(range(min = 1, max = 200))]
    pub limit: Option<usize>,
    #[serde(default)]
    pub config: Option<Config>,
}

impl From<Failure> for Refusal {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::Gmail(error) => match error.status {
                Some(status) => Refusal::new(
                    "gmail.refused",
                    format!("Gmail answered {status} to {}.", error.op),
                ),
                None => Refusal::new(
                    "gmail.unreadable",
                    format!("Gmail gave no readable answer to {}.", error.op),
                ),
            },
            Failure::Clef(ClefError::AllowanceUsedUp) => Refusal::new(
                "model.allowance_used_up",
                "The Cloudflare account has used up today's allowance.",
            ),
            Failure::Clef(ClefError::RateLimited) => {
                Refusal::new("model.rate_limited", "The model is rate limited. Try again shortly.")
            }
            Failure::Clef(ClefError::Refused(status)) => {
                Refusal::new("model.refused", format!("The model answered {status}."))
            }
            Failure::Clef(ClefError::Unreachable | ClefError::Unreadable) => {
                Refusal::new("model.unreadable", "The model gave no readable answer.")
            }
            Failure::Crm => Refusal::new("crm.unreadable", "The CRM gave no readable answer."),
            Failure::Slow => Refusal::new("read.slow", "The read ran out of time."),
        }
    }
}

impl Failure {
    pub fn reason(&self) -> String {
        let Refusal { code, sentence } = Refusal::from(self.clone());
        format!("{code}: {sentence}")
    }
}

pub fn operations(mailbox: Mailbox) -> Operations<Mailbox> {
    Operations {
        name: "sortera",
        instructions: "Sortera labels a person's Gmail. Read the default settings with config.get, then run preview to see where the latest mails would go.",
        context: Arc::new(mailbox),
        list: Arc::new(vec![
            operation(
                "config.get",
                "Default model and eight built-in labels. Omitted built-ins keep their defaults. Add personal labels with a unique key, name, on, action, and a when rule or an ask description.",
                Effect::Read,
                |_: Arc<Mailbox>, _: Nothing| async { Ok(Config::default()) },
            ),
            operation(
                "preview",
                "Try config or use the defaults without changing Gmail. Any matching when rule wins over the model. Each mail gets at most one built-in and all matching personal labels. An ask description alone can never move mail. held explains protection even if every label opts into skipInbox.",
                Effect::Read,
                |mailbox: Arc<Mailbox>, input: PreviewInput| async move {
                    let limit = input.limit.unwrap_or(50);
                    if !(1..=200).contains(&limit) {
                        return Err(Refusal::new("input.invalid", "limit must be 1 to 200."));
                    }
                    let config = input.config.unwrap_or_default();
                    let (mails, unread) = preview(&mailbox, &config, limit).await?;
                    Ok(Review::new(config, mails, unread))
                },
            ),
        ]),
    }
}
