use std::sync::Arc;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::clef::ClefError;
use crate::domain::Config;
use crate::ops::{Effect, Operations, Refusal, operation};
use crate::work::{Failure, Mailbox, Previewed, preview};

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

#[derive(Serialize, JsonSchema)]
pub struct PreviewOutput {
    pub mails: Vec<Previewed>,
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
        }
    }
}

pub fn operations(mailbox: Mailbox) -> Operations<Mailbox> {
    Operations {
        name: "sortera",
        instructions: "Sortera labels a person's Gmail. Read the labels and rules with config.get, then run preview to see where the latest mails would go.",
        context: Arc::new(mailbox),
        list: Arc::new(vec![
            operation(
                "config.get",
                "The labels, the rules that give a mail its label, and the model. A rule matches on who sent a mail and what it is; the first match wins.",
                Effect::Read,
                |_: Arc<Mailbox>, _: Nothing| async { Ok(Config::default()) },
            ),
            operation(
                "preview",
                "Decide the latest received mails with the saved configuration, or with `config` to try a change. Nothing in Gmail changes. `outcome` says whether a mail got a label, was left alone on purpose, or could not be decided. `held` says why a mail that would leave the inbox stays.",
                Effect::Read,
                |mailbox: Arc<Mailbox>, input: PreviewInput| async move {
                    let limit = input.limit.unwrap_or(50);
                    if !(1..=200).contains(&limit) {
                        return Err(Refusal::new("input.invalid", "limit must be 1 to 200."));
                    }
                    let config = input.config.unwrap_or_default();
                    let mails = preview(&mailbox, &config, limit).await?;
                    Ok(PreviewOutput { mails })
                },
            ),
        ]),
    }
}
