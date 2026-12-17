use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use futures_util::future::{BoxFuture, FutureExt, Shared};
use futures_util::stream::FuturesOrdered;
use futures_util::{Stream, StreamExt, TryStreamExt, stream};
use rmcp::schemars::{self, JsonSchema};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::time::{Instant, timeout_at};

use crate::clef::{Clef, ClefError};
use crate::domain::{
    Action, Config, Decision, Evidence, Facts, Label, Mail, Sender, decide, settle,
};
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    Gmail(GmailError),
    Clef(ClefError),
    Crm,
    Slow,
}

#[derive(Debug, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Previewed {
    pub id: String,
    thread_id: String,
    from_name: String,
    from_address: String,
    subject: String,
    snippet: String,
    date: String,
    pub in_inbox: bool,
    starred: bool,
    #[serde(flatten)]
    pub decision: Decision,
    pub evidence: Evidence,
    #[serde(skip)]
    pub tokens: u64,
}

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct Applied {
    key: String,
    name: String,
    description: String,
    on: bool,
    action: Action,
    own: bool,
    can_skip_inbox: bool,
}

#[derive(Serialize, JsonSchema)]
pub struct Review {
    labels: Vec<Applied>,
    unasked: Vec<String>,
    mails: Vec<Previewed>,
    unread: usize,
}

fn missing(label: &Label, evidence: &Evidence) -> bool {
    label.on
        && label.ask.as_ref().is_some_and(|ask| !evidence.answers.contains_key(ask))
        && !label.matches(&evidence.mail)
}

impl Review {
    pub fn new(config: Config, mails: Vec<Previewed>, unread: usize) -> Self {
        let mut unasked = vec![];
        let labels = config
            .labels
            .into_iter()
            .map(|l| {
                if mails.iter().any(|m| missing(&l, &m.evidence)) {
                    unasked.push(l.key.clone());
                }
                let default = l.built_in();
                Applied {
                    own: default.is_none(),
                    can_skip_inbox: l.can_skip_inbox(),
                    description: default.map(str::to_owned).or(l.ask).unwrap_or_default(),
                    key: l.key,
                    name: l.name,
                    on: l.on,
                    action: l.action,
                }
            })
            .collect();
        Self { labels, unasked, mails, unread }
    }
}

async fn apply(
    config: &Config,
    mut evidence: Evidence,
    clef: Option<&Clef>,
    tokens: u64,
) -> Result<Previewed, Failure> {
    if let Some(clef) = clef {
        let mut questions = Vec::new();
        for label in &config.labels {
            if missing(label, &evidence)
                && let Some(text) = label.ask.as_deref()
                && !questions.contains(&text)
            {
                questions.push(text);
            }
        }
        let scores = clef
            .descriptions(config.model, &evidence.mail, &questions)
            .await
            .map_err(Failure::Clef)?;
        evidence.answers.extend(questions.into_iter().map(str::to_owned).zip(scores));
    }
    let mail = &evidence.mail;
    Ok(Previewed {
        id: mail.id.clone(),
        thread_id: mail.thread_id.clone(),
        from_name: mail.from_name.clone(),
        from_address: mail.from_address.clone(),
        subject: mail.subject.clone(),
        snippet: mail.snippet.clone(),
        date: mail.received.clone(),
        in_inbox: mail.in_inbox,
        starred: mail.starred,
        decision: decide(config, &evidence),
        evidence,
        tokens,
    })
}

pub async fn replay(
    config: &Config,
    mails: Vec<Evidence>,
    clef: Option<&Clef>,
) -> Result<Vec<Previewed>, Failure> {
    stream::iter(mails)
        .map(|mail| apply(config, mail, clef, 0))
        .buffered(AT_ONCE)
        .try_collect()
        .await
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

const AT_ONCE: usize = 16;
const GIVE_UP_AFTER: usize = 5;

async fn gather<T>(
    tasks: impl Stream<Item = impl Future<Output = Result<T, Failure>>>,
    until: Option<Instant>,
) -> Result<Vec<T>, Failure> {
    let mut tasks = std::pin::pin!(tasks.fuse());
    let mut running = FuturesOrdered::new();
    let (mut done, mut first, mut in_a_row, mut stop) = (Vec::new(), None, 0, false);
    loop {
        while !stop && running.len() < AT_ONCE {
            stop = until.is_some_and(|until| Instant::now() > until);
            match tasks.next().await {
                Some(task) if !stop => running.push_back(task),
                _ => break,
            }
        }
        let next = match until {
            Some(until) => match timeout_at(until, running.next()).await {
                Ok(next) => next,
                Err(_) => break,
            },
            None => running.next().await,
        };
        match next {
            Some(Ok(value)) => {
                done.push(value);
                in_a_row = 0;
            }
            Some(Err(failure)) => {
                tracing::warn!(reason = failure.reason(), "mail left out");
                first.get_or_insert(failure);
                in_a_row += 1;
                if until.is_none() {
                    break;
                }
                stop |= in_a_row == GIVE_UP_AFTER;
            }
            None => break,
        }
    }
    match first {
        Some(first) if until.is_none() || done.is_empty() => Err(first),
        _ => Ok(done),
    }
}

pub async fn preview(
    mailbox: &Mailbox,
    config: &Config,
    limit: usize,
) -> Result<(Vec<Previewed>, usize), Failure> {
    let started = Instant::now();
    let me = mailbox.gmail.me().await.map_err(Failure::Gmail)?;
    let ids = mailbox.gmail.recent(limit).await.map_err(Failure::Gmail)?;
    let listed = ids.len();
    let mails = classify(mailbox, config, &me, ids, Some(started)).await?;
    if mails.is_empty() && listed > 0 {
        return Err(Failure::Slow);
    }
    let unread = listed - mails.len();
    Ok((mails, unread))
}

pub async fn arrivals(
    mailbox: &Mailbox,
    config: &Config,
    since: &str,
) -> Result<(Vec<Previewed>, String), Failure> {
    let me = mailbox.gmail.me().await.map_err(Failure::Gmail)?;
    let (ids, cursor) = mailbox.gmail.arrivals(since).await.map_err(Failure::Gmail)?;
    let mails = classify(mailbox, config, &me, ids, None).await?;
    Ok((mails, cursor))
}

async fn classify(
    mailbox: &Mailbox,
    config: &Config,
    me: &str,
    ids: Vec<String>,
    preview_from: Option<Instant>,
) -> Result<Vec<Previewed>, Failure> {
    let Mailbox { gmail, clef, crm } = mailbox;
    let inbox_only = preview_from.is_none();
    let until = preview_from.map(|started| started + gmail.pace.patience);
    let read = stream::iter(ids)
        .map(|id| async move { gmail.mail(&id, me, inbox_only).await.map_err(Failure::Gmail) });
    let halfway = preview_from.map(|started| started + gmail.pace.patience / 2);
    let mails: Vec<Mail> = gather(read, halfway).await?.into_iter().flatten().collect();
    if mails.is_empty() {
        return Ok(vec![]);
    }
    let senders: Vec<_> = mails.iter().map(|mail| mail.from_address.as_str()).collect();
    let known = &crm.facts(&senders).await?;
    let potential = &Config::archive_preview();
    type Lookup<'a> = Shared<BoxFuture<'a, Result<bool, GmailError>>>;
    let written = &Mutex::new(HashMap::<String, Lookup>::new());
    let decided = stream::iter(mails).map(|mail| async move {
        let facts = known.get(&mail.from_address).cloned().unwrap_or_default();
        let settled = settle(&mail, &facts);
        let (seen, tokens) = match settled.decided() {
            Some(seen) => (seen, 0),
            None => clef.ask(config.model, &mail, &facts, settled).await.map_err(Failure::Clef)?,
        };
        let mut evidence =
            Evidence { mail, facts, model: config.model, seen, answers: Default::default() };
        if !evidence.mail.signals.bulk() && decide(potential, &evidence).skips_inbox {
            let from = evidence.mail.from_address.clone();
            let lookup = written
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .entry(from.clone())
                .or_insert_with(|| async move { gmail.wrote_to(&from).await }.boxed().shared())
                .clone();
            if lookup.await.map_err(Failure::Gmail)? {
                evidence.facts.sender = Sender::Correspondent;
            }
        }
        apply(config, evidence, Some(clef), tokens).await
    });
    gather(decided, until).await
}
