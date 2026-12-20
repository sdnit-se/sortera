use serde::{Deserialize, de::DeserializeOwned};

pub use crate::defaults::Identity;
use crate::domain::{Mail, Signals, ToMe};
use crate::pace::{self, Pace, Slot, Stopped};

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

pub const GOOGLE: &str = "https://gmail.googleapis.com/gmail/v1/users/me";

const HEADERS: [&str; 14] = [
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
    "X-Original-Sender",
];

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Profile {
    email_address: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SendAsList {
    #[serde(default)]
    send_as: Vec<SendAs>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SendAs {
    send_as_email: String,
    #[serde(default)]
    is_primary: bool,
    #[serde(default)]
    is_default: bool,
    verification_status: Option<String>,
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

fn list_matches(list_id: &str, address: &str) -> bool {
    address.split_once('@').is_some_and(|(local, domain)| {
        let expected = format!("{local}.{domain}");
        list_id.to_lowercase().split(['<', '>', ' ', '\t', ',', ';']).any(|part| part == expected)
    })
}

fn to_mail(message: Message, me: &Identity) -> Result<Mail, GmailError> {
    let header = |name: &str| {
        message
            .payload
            .headers
            .iter()
            .find(|h| h.name.eq_ignore_ascii_case(name))
            .map_or("", |h| h.value.as_str())
    };
    let lower = |name: &str| header(name).to_lowercase();
    let (from_name, from_address) =
        mailboxes(header("from")).into_iter().next().unwrap_or_default();
    let (to, cc, list_id) = (addresses(header("to")), addresses(header("cc")), header("list-id"));
    let (precedence, content) = (lower("precedence"), lower("content-type"));
    let list = !list_id.is_empty()
        || !header("list-unsubscribe").is_empty()
        || ["bulk", "list", "junk"].iter().any(|mark| precedence.contains(mark));
    let relayed = !from_address.is_empty()
        && (addresses(header("x-original-sender")).iter().any(|a| a != &from_address)
            || (list
                && (from_name.to_lowercase().contains(" via ")
                    || list_matches(list_id, &from_address)
                    || to.contains(&from_address)
                    || cc.contains(&from_address))));
    let signals = Signals {
        list,
        automated: !["", "no"].contains(&lower("auto-submitted").as_str()),
        no_reply: no_reply(&from_address),
        calendar: content.contains("text/calendar")
            || content.contains(".ics")
            || lower("content-class").contains("calendarmessage")
            || addresses(header("sender")).contains(&"calendar-notification@google.com".to_owned()),
        from_own_domain: !relayed && me.own_domain(&from_address),
    };
    let mine = |addr: &String| me.owns(addr) && !(list && list_matches(list_id, addr));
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
        to_me: if to.iter().any(mine) {
            ToMe::Direct
        } else if cc.iter().any(mine) {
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
        let limited =
            |status, body: &str| status == 403 && body.to_lowercase().contains("ratelimitexceeded");
        let retry = |status, body: &str| pace::busy(status) || limited(status, body);
        let sent = pace::send(self.pace, Some(&self.slot), request, retry).await;
        let body = sent.map_err(|stopped| GmailError {
            op,
            status: match stopped {
                Stopped::Status(status, body) if limited(status, &body) => Some(429),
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

    pub async fn identity(&self) -> Result<Identity, GmailError> {
        let primary = self.me().await?;
        let url = format!("{}/settings/sendAs", self.base);
        let once = Pace { tries: 1, ..self.pace };
        let req = || self.http.get(&url).bearer_auth(&self.token);
        let aliases: Vec<_> = pace::send(once, Some(&self.slot), req, |_, _| false)
            .await
            .ok()
            .and_then(|body| serde_json::from_str::<SendAsList>(&body).ok())
            .map(|list| {
                list.send_as
                    .into_iter()
                    .filter(|e| {
                        e.is_primary
                            || e.is_default
                            || matches!(e.verification_status.as_deref(), None | Some("accepted"))
                    })
                    .map(|e| e.send_as_email)
                    .collect()
            })
            .unwrap_or_default();
        Ok(Identity::from_addresses(primary, aliases))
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
        me: &Identity,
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
