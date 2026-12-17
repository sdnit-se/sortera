use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use serde::{Deserialize, de::DeserializeOwned};
use tokio::time::Instant;

use crate::domain::{Mail, Signals, ToMe};
use crate::pace::{self, Pace, Stopped};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GmailError {
    pub op: &'static str,
    pub status: Option<u16>,
}

pub struct Gmail {
    pub http: reqwest::Client,
    pub base: String,
    pub token: String,
    pub expected_account: Option<String>,
    pub pace: Pace,
    pub slot: Slot,
}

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

pub const GOOGLE: &str = "https://gmail.googleapis.com/gmail/v1/users/me";

const HEADERS: [&str; 13] = [
    "From",
    "To",
    "Cc",
    "Subject",
    "Date",
    "List-Id",
    "List-Unsubscribe",
    "Auto-Submitted",
    "Precedence",
    "In-Reply-To",
    "Content-Type",
    "Content-Class",
    "Sender",
];

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Profile {
    email_address: String,
}

#[derive(Deserialize)]
struct List {
    #[serde(default)]
    messages: Vec<Listed>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct History {
    history_id: String,
    next_page_token: Option<String>,
    #[serde(default)]
    history: Vec<Change>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Change {
    id: String,
    #[serde(default)]
    messages_added: Vec<Added>,
}

#[derive(Deserialize)]
struct Added {
    message: Listed,
}

#[derive(Deserialize)]
struct Listed {
    id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Message {
    id: String,
    thread_id: String,
    internal_date: Option<String>,
    #[serde(default)]
    label_ids: Vec<String>,
    #[serde(default)]
    snippet: String,
    #[serde(default)]
    payload: Payload,
}

#[derive(Deserialize, Default)]
struct Payload {
    #[serde(default)]
    headers: Vec<Header>,
}

#[derive(Deserialize)]
struct Header {
    name: String,
    value: String,
}

fn plain(text: &str) -> String {
    let text = [("&amp;", "&"), ("&lt;", "<"), ("&gt;", ">"), ("&quot;", "\""), ("&#39;", "'")]
        .iter()
        .fold(text.to_owned(), |text, (entity, char)| text.replace(entity, char));
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn mailboxes(value: &str) -> Vec<(String, String)> {
    let mut found = Vec::new();
    let (mut name, mut address, mut quoted, mut angle) = (String::new(), None, false, false);
    let mut comment = 0;
    let mut chars = value.chars();
    loop {
        let next = chars.next();
        match next {
            Some('\\') if quoted || comment > 0 => {
                name.extend(chars.next().filter(|_| quoted));
            }
            Some('(') if !quoted => comment += 1,
            Some(')') if comment > 0 => comment -= 1,
            Some(_) if comment > 0 => {}
            Some('"') if !angle => quoted = !quoted,
            Some('<') if !quoted => (address, angle) = (Some(String::new()), true),
            Some('>') if angle => angle = false,
            Some(c) if quoted || angle || c != ',' => {
                address.as_mut().filter(|_| angle).unwrap_or(&mut name).push(c);
            }
            _ => {
                let shown = name.trim();
                let at = address.as_deref().unwrap_or(shown).trim();
                let whole = at.find('@').is_some_and(|i| i > 0 && i < at.len() - 1)
                    && !at.contains(char::is_whitespace);
                let at = if whole { at.to_lowercase() } else { String::new() };
                found.push((shown.to_owned(), at));
                (name, address, quoted, angle) = (String::new(), None, false, false);
                comment = 0;
                if next.is_none() {
                    break found;
                }
            }
        }
    }
}

fn addresses(value: &str) -> Vec<String> {
    mailboxes(value).into_iter().map(|(_, at)| at).filter(|at| !at.is_empty()).collect()
}

fn no_reply(address: &str) -> bool {
    let local: String = address
        .split('@')
        .next()
        .unwrap_or_default()
        .chars()
        .filter(|char| char.is_alphanumeric())
        .collect();
    ["noreply", "donotreply", "notification", "mailerdaemon", "bounce"]
        .iter()
        .any(|mark| local.contains(mark))
}

fn to_mail(message: Message, me: &str) -> Result<Mail, GmailError> {
    let header = |name: &str| {
        message
            .payload
            .headers
            .iter()
            .find(|header| header.name.eq_ignore_ascii_case(name))
            .map_or("", |header| header.value.as_str())
    };
    let lower = |name: &str| header(name).to_lowercase();
    let (from_name, from_address) =
        mailboxes(header("from")).into_iter().next().unwrap_or_default();
    let to = addresses(header("to"));
    let cc = addresses(header("cc"));
    let own_domain =
        me.split('@').nth(1).is_some_and(|domain| from_address.split('@').nth(1) == Some(domain));
    let me = me.to_owned();
    let precedence = lower("precedence");
    let content = lower("content-type");
    let signals = Signals {
        list: !header("list-id").is_empty()
            || !header("list-unsubscribe").is_empty()
            || ["bulk", "list", "junk"].iter().any(|mark| precedence.contains(mark)),
        automated: !["", "no"].contains(&lower("auto-submitted").as_str()),
        no_reply: no_reply(&from_address),
        calendar: content.contains("text/calendar")
            || content.contains(".ics")
            || lower("content-class").contains("calendarmessage")
            || addresses(header("sender")).contains(&"calendar-notification@google.com".to_owned()),
        from_own_domain: own_domain,
    };
    let received = jiff::fmt::rfc2822::parse(header("date"))
        .ok()
        .map(|d| d.timestamp())
        .or_else(|| {
            jiff::Timestamp::from_millisecond(message.internal_date.as_ref()?.parse().ok()?).ok()
        })
        .ok_or(GmailError { op: "date", status: None })?;
    Ok(Mail {
        received: received.to_string(),
        addresses: message
            .payload
            .headers
            .iter()
            .filter(|h| h.name.eq_ignore_ascii_case("to") || h.name.eq_ignore_ascii_case("cc"))
            .flat_map(|h| addresses(&h.value))
            .collect(),
        from_name,
        to_me: if to.contains(&me) {
            ToMe::Direct
        } else if cc.contains(&me) {
            ToMe::Cc
        } else {
            ToMe::List
        },
        recipients: to.len() + cc.len(),
        subject: header("subject").to_owned(),
        date: header("date").to_owned(),
        in_inbox: message.label_ids.iter().any(|label| label == "INBOX"),
        starred: message.label_ids.iter().any(|label| label == "STARRED"),
        is_reply: !header("in-reply-to").is_empty()
            || (!signals.bulk()
                && ["re:", "sv:"].iter().any(|prefix| lower("subject").starts_with(prefix))),
        signals,
        category: message
            .label_ids
            .iter()
            .find_map(|label| label.strip_prefix("CATEGORY_"))
            .map(str::to_lowercase),
        snippet: plain(&message.snippet),
        from_address,
        id: message.id,
        thread_id: message.thread_id,
    })
}

impl Gmail {
    async fn read<T: DeserializeOwned>(
        &self,
        op: &'static str,
        path: &str,
        query: &[(&str, &str)],
    ) -> Result<T, GmailError> {
        let url = format!("{}{path}", self.base);
        let request = || self.http.get(&url).query(query).bearer_auth(&self.token);
        let retry = |status, body: &str| {
            pace::busy(status) || status == 403 && body.to_lowercase().contains("ratelimitexceeded")
        };
        self.slot.wait(self.pace.gap).await;
        let body = pace::send(self.pace, request, retry).await.map_err(|stopped| GmailError {
            op,
            status: match stopped {
                Stopped::Status(status, _) => Some(status),
                Stopped::Unreachable => None,
            },
        })?;
        serde_json::from_str(&body).map_err(|_| GmailError { op, status: None })
    }

    pub async fn me(&self) -> Result<String, GmailError> {
        let profile: Profile = self.read("profile", "/profile", &[]).await?;
        if let Some(expected) = &self.expected_account
            && !profile.email_address.eq_ignore_ascii_case(expected)
        {
            return Err(GmailError { op: "profile", status: Some(403) });
        }
        Ok(profile.email_address.to_lowercase())
    }

    pub async fn recent(&self, limit: usize) -> Result<Vec<String>, GmailError> {
        let query = [("maxResults", &*limit.to_string()), ("q", "-in:sent -in:draft -in:chats")];
        let list: List = self.read("list", "/messages", &query).await?;
        Ok(list.messages.into_iter().map(|message| message.id).collect())
    }

    pub async fn arrivals(&self, since: &str) -> Result<(Vec<String>, String), GmailError> {
        let query = [
            ("startHistoryId", since),
            ("historyTypes", "messageAdded"),
            ("labelId", "INBOX"),
            ("maxResults", "50"),
        ];
        let changes: History = self.read("history", "/history", &query).await?;
        let cursor = match changes.next_page_token {
            None => changes.history_id,
            Some(_) => changes
                .history
                .last()
                .map(|change| change.id.clone())
                .ok_or(GmailError { op: "history", status: None })?,
        };
        let mut ids: Vec<_> = changes
            .history
            .into_iter()
            .flat_map(|change| change.messages_added)
            .map(|added| added.message.id)
            .collect();
        ids.sort_unstable();
        ids.dedup();
        Ok((ids, cursor))
    }

    pub async fn wrote_to(&self, address: &str) -> Result<bool, GmailError> {
        let query = [("maxResults", "1"), ("q", &*format!("in:sent to:{address}"))];
        let list: List = self.read("sent", "/messages", &query).await?;
        Ok(!list.messages.is_empty())
    }

    pub async fn mail(
        &self,
        id: &str,
        me: &str,
        inbox_only: bool,
    ) -> Result<Option<Mail>, GmailError> {
        let mut query = vec![("format", "metadata")];
        query.extend(HEADERS.iter().map(|name| ("metadataHeaders", *name)));
        let message = match self.read::<Message>("get", &format!("/messages/{id}"), &query).await {
            Err(error) if inbox_only && error.status == Some(404) => return Ok(None),
            result => result?,
        };
        if inbox_only
            && (!message.label_ids.iter().any(|label| label == "INBOX")
                || message
                    .label_ids
                    .iter()
                    .any(|label| matches!(label.as_str(), "SENT" | "DRAFT" | "SPAM" | "TRASH")))
        {
            return Ok(None);
        }
        to_mail(message, me).map(Some)
    }
}
