use std::collections::HashMap;

use futures_util::{StreamExt, TryStreamExt, stream};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::clef::{Clef, ClefError};
use crate::domain::{Action, Config, Decision, Facts, Mail, Sender, decide, settle};
use crate::gmail::{Gmail, GmailError};

pub struct Crm {
    pub http: reqwest::Client,
    pub url: Option<String>,
}

pub struct Mailbox {
    pub gmail: Gmail,
    pub clef: Clef,
    pub crm: Crm,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Failure {
    Gmail(GmailError),
    Clef(ClefError),
    Crm,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Previewed {
    #[serde(rename = "inInbox")]
    pub in_inbox: bool,
    pub from: String,
    pub date: String,
    pub subject: String,
    pub decision: Decision,
    pub tokens: u64,
}

#[derive(Deserialize)]
struct Known {
    facts: HashMap<String, Facts>,
}

impl Crm {
    async fn facts(&self, addresses: &[&str]) -> Result<HashMap<String, Facts>, Failure> {
        let Some(url) = &self.url else {
            return Ok(HashMap::new());
        };
        let sent = self.http.post(url).json(&json!({ "addresses": addresses })).send().await;
        let response =
            sent.and_then(reqwest::Response::error_for_status).map_err(|_| Failure::Crm)?;
        Ok(response.json::<Known>().await.map_err(|_| Failure::Crm)?.facts)
    }
}

const AT_ONCE: usize = 5;

pub async fn preview(
    mailbox: &Mailbox,
    config: &Config,
    limit: usize,
) -> Result<Vec<Previewed>, Failure> {
    let me = mailbox.gmail.me().await.map_err(Failure::Gmail)?;
    let ids = mailbox.gmail.recent(limit).await.map_err(Failure::Gmail)?;
    classify(mailbox, config, &me, ids, false).await
}

pub async fn arrivals(mailbox: &Mailbox, since: &str) -> Result<(Vec<Previewed>, String), Failure> {
    let me = mailbox.gmail.me().await.map_err(Failure::Gmail)?;
    let (ids, cursor) = mailbox.gmail.arrivals(since).await.map_err(Failure::Gmail)?;
    let mails = classify(mailbox, &Config::default(), &me, ids, true).await?;
    Ok((mails, cursor))
}

async fn classify(
    mailbox: &Mailbox,
    config: &Config,
    me: &str,
    ids: Vec<String>,
    inbox_only: bool,
) -> Result<Vec<Previewed>, Failure> {
    let Mailbox { gmail, clef, crm } = mailbox;
    let mails: Vec<Mail> = stream::iter(ids)
        .map(|id| async move { gmail.mail(&id, me, inbox_only).await })
        .buffered(AT_ONCE)
        .try_filter_map(|mail| std::future::ready(Ok(mail)))
        .try_collect()
        .await
        .map_err(Failure::Gmail)?;
    if mails.is_empty() {
        return Ok(vec![]);
    }
    let senders: Vec<_> = mails.iter().map(|mail| mail.from_address.as_str()).collect();
    let known = &crm.facts(&senders).await?;
    stream::iter(mails)
        .map(|mail| async move {
            let mut facts = known.get(&mail.from_address).cloned().unwrap_or_default();
            let settled = settle(&mail, &facts);
            let (seen, tokens) = match settled.decided() {
                Some(seen) => (seen, 0),
                None => {
                    clef.ask(config.model, &mail, &facts, settled).await.map_err(Failure::Clef)?
                }
            };
            let mut decision = decide(config, &mail, &facts, seen);
            if decision.action.is_some_and(Action::moves)
                && !mail.signals.bulk()
                && gmail.wrote_to(&mail.from_address).await.map_err(Failure::Gmail)?
            {
                facts.sender = Sender::Correspondent;
                decision = decide(config, &mail, &facts, seen);
            }
            Ok(Previewed {
                in_inbox: mail.in_inbox,
                decision,
                from: mail.from_address,
                date: mail.date,
                subject: mail.subject,
                tokens,
            })
        })
        .buffered(AT_ONCE)
        .try_collect()
        .await
}
