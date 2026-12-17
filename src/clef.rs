use std::collections::HashMap;

use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::domain::{Facts, Mail, Model, Seen, Sender, Settled, What, Who};
use crate::pace::{self, Pace, Stopped};

pub const CLOUDFLARE: &str = "https://api.cloudflare.com/client/v4";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClefError {
    AllowanceUsedUp,
    RateLimited,
    Refused(u16),
    Unreachable,
    Unreadable,
}

pub struct Clef {
    pub http: reqwest::Client,
    pub base: String,
    pub account: String,
    pub token: String,
    pub pace: Pace,
}

const WHO: [(&str, &str); 7] = [
    (
        "customer",
        "Someone at a company that buys, or may want to buy, our consultants or services directly.",
    ),
    ("candidate", "A job applicant, a consultant, or a firm offering its own consultants to us."),
    (
        "broker",
        "A consultant broker, a portal or a procurement office that publishes assignments for suppliers like us.",
    ),
    ("vendor", "A company we buy from, or one that wants to sell something to us."),
    ("service", "An automated system: a tool, app or platform sending mail that no person wrote."),
    ("private", "The recipient's private life: family, friends, school, housing, health."),
    ("stranger", "A person who is none of the others."),
];

const WHAT: [(&str, &str); 7] = [
    (
        "meeting",
        "An automatic message from a calendar system: an invitation, or its acceptance, decline, change, cancellation or proposed new time. A person writing about when to meet is a conversation.",
    ),
    (
        "inquiry",
        "A company asking us for help for its own needs: consultants, a project, a quote, or a first talk about buying.",
    ),
    (
        "assignment",
        "An assignment for suppliers to answer, from a broker, a portal or a procurement office, or news about one: descriptions, call-offs, deadlines, that it was filled, and digests of open assignments.",
    ),
    (
        "newsletter",
        "A newsletter, product update, advertisement, offer or event invitation written for many recipients.",
    ),
    (
        "notification",
        "An automatic message about something that happened in a tool or account: activity, mentions, comments, codes, alerts, reminders, deliveries.",
    ),
    (
        "pitch",
        "Someone the recipient does not know trying to sell something or book a sales meeting, follow-ups included.",
    ),
    ("conversation", "A person writing to the recipient about anything else."),
];

#[derive(Deserialize)]
struct Envelope<T> {
    result: Option<Answered<T>>,
}

#[derive(Deserialize)]
struct Answered<T> {
    answers: T,
    usage: Usage,
}

#[derive(Deserialize)]
struct Answers {
    who: Option<Choice<Who>>,
    what: Option<Choice<What>>,
    needs_me: Noul,
    now: Noul,
    money: Noul,
    recruiting: Noul,
    many: Noul,
}

#[derive(Deserialize)]
struct Choice<T> {
    choice: T,
    probabilities: HashMap<String, f64>,
}

#[derive(Deserialize)]
struct Noul {
    noul: f64,
}

#[derive(Deserialize)]
struct Usage {
    input_tokens: u64,
}

impl<T: Copy> Choice<T> {
    fn top(&self) -> (T, f64) {
        (self.choice, self.probabilities.values().copied().fold(0.0, f64::max))
    }
}

fn choice(instructions: &str, criteria: &[(&str, &str)]) -> Value {
    let criteria: Map<String, Value> =
        criteria.iter().map(|(key, text)| ((*key).to_owned(), json!(text))).collect();
    json!({ "type": "choice", "instructions": instructions, "criteria": criteria })
}

pub fn request(model: Model, mail: &Mail, facts: &Facts, settled: Settled) -> Value {
    let written_reply = mail.is_reply && !mail.signals.bulk();
    let mut questions = Map::new();
    if settled.who.is_none() {
        let partner = facts.sender == Sender::Partner;
        let offered: Vec<_> = WHO
            .iter()
            .filter(|(key, _)| !partner || ["candidate", "broker"].contains(key))
            .copied()
            .collect();
        questions.insert("who".into(), choice("Who sent this mail?", &offered));
    }
    if settled.what.is_none() {
        let customer = settled.who == Some(Who::Customer);
        let offered: Vec<_> = WHAT
            .iter()
            .filter(|(key, _)| !(written_reply && *key == "meeting"))
            .filter(|(key, _)| !(customer && *key == "inquiry"))
            .copied()
            .collect();
        questions.insert("what".into(), choice("What kind of mail is this?", &offered));
    }
    questions.insert(
        "money".into(),
        json!({
            "type": "noul",
            "instructions": "Is this mail itself money paperwork: an invoice, receipt, payment notice or reminder, expense claim, salary, tax or bank message?",
            "criteria": {
                "true": "The mail is or carries such a document or notice, or asks for bookkeeping papers. It counts also when an automatic system or a customer sent it.",
                "false": "Anything else, also a person discussing prices, offers, contracts or a disputed invoice.",
            },
        }),
    );
    questions.insert(
        "needs_me".into(),
        json!({
            "type": "noul",
            "instructions": "Is the recipient asked personally to do something?",
            "criteria": {
                "true": "A person writes to the recipient, or a tool's notice says a named person mentioned the recipient, gave them a task, asked for their review or invited them to join a workspace, team, shared space or document, or a system asks the recipient to approve something.",
                "false": "Mail to many, offers and newsletters, also when they ask the reader to act, and notices about activity: summaries, digests, reminders, completed tasks, unread counts, an invitation someone else accepted, and comments that ask the recipient nothing.",
            },
        }),
    );
    questions.insert(
        "many".into(),
        json!({
            "type": "noul",
            "instructions": "Was this mail written for many recipients?",
            "criteria": {
                "true": "The same text goes to many people: a newsletter, a mailing, an advertisement or an automatic notice, also when it greets the reader by name or is signed by one person.",
                "false": "A person wrote it to the recipient alone, also about their own company or product.",
            },
        }),
    );
    questions.insert(
        "now".into(),
        json!({
            "type": "noul",
            "instructions": "Must the recipient see this mail at once, before it is filed away?",
            "criteria": {
                "true": "It carries a one-time code or a link to sign in or verify an address; it warns that a password, a login, an admin or a security setting changed on an account; it says an action is required to keep a service, domain or account working; it warns that spending passed a budget or a cost limit; it says a new document or message waits from an insurer, a bank or an authority; or it gives the recipient new access to edit or comment on a shared document or folder. It counts also inside an advertisement.",
                "false": "Anything else, also offers and newsletters with urgent words or a deadline, product news, a welcome, an account that is ready or active, a recommendation, an accepted invitation, summaries, digests and reports, also about security or e-mail delivery, comments and mentions, deliveries, voicemail, closed support tickets, and a link or access that will expire.",
            },
        }),
    );
    questions.insert(
        "recruiting".into(),
        json!({
            "type": "noul",
            "instructions": "Is this mail about recruiting for our own company or about a consultant offered to us: a job application, a CV or profile, a candidate's own message, or a recruitment system's notice?",
            "criteria": {
                "true": "It is from or about an applicant, a candidate or an offered consultant, also when a recruitment system sends it or a colleague forwards it.",
                "false": "Anything else, also a customer or a broker asking us for consultants.",
            },
        }),
    );
    json!({
        "model": model.name(),
        "state": {
            "from": { "name": mail.from_name, "address": mail.from_address },
            "to_me": mail.to_me,
            "recipients": mail.recipients,
            "subject": mail.subject,
            "date": mail.date,
            "is_reply": written_reply,
            "headers_say": mail.signals,
            "gmail_category": mail.category,
            "crm": facts,
            "text": mail.snippet,
        },
        "questions": questions,
    })
}

impl Clef {
    async fn send<T: serde::de::DeserializeOwned>(
        &self,
        model: Model,
        body: Value,
    ) -> Result<Answered<T>, ClefError> {
        let url = format!(
            "{}/accounts/{}/ai/run/@cf/cloudflare/{}",
            self.base,
            self.account,
            model.name()
        );
        let post = || self.http.post(&url).bearer_auth(&self.token).json(&body);
        let used_up = |status: u16, body: &str| status == 429 && body.contains("\"code\":4006");
        let retry = |status, body: &str| pace::busy(status) && !used_up(status, body);
        let text =
            pace::send(self.pace, None, post, retry).await.map_err(|stopped| match stopped {
                Stopped::Unreachable => ClefError::Unreachable,
                Stopped::Status(429, body) if used_up(429, &body) => ClefError::AllowanceUsedUp,
                Stopped::Status(429, _) => ClefError::RateLimited,
                Stopped::Status(status, _) => ClefError::Refused(status),
            })?;
        serde_json::from_str::<Envelope<T>>(&text)
            .ok()
            .and_then(|envelope| envelope.result)
            .ok_or(ClefError::Unreadable)
    }

    pub async fn descriptions(
        &self,
        model: Model,
        mail: &Mail,
        descriptions: &[&str],
    ) -> Result<Vec<f64>, ClefError> {
        let mut scores = Vec::new();
        for group in descriptions.chunks(7) {
            let questions: Map<_, _> = group.iter().enumerate().map(|(i, text)| {
                (format!("label{i}"), json!({
                    "type": "noul",
                    "instructions": "Does this mail match the reader's description?",
                    "criteria": {
                        "true": text,
                        "false": "The mail is about something else. Similar words or a passing mention alone are not enough."
                    }
                }))
            }).collect();
            let body = json!({
                "model": model.name(),
                "state": {
                    "from": {"name": mail.from_name, "address": mail.from_address},
                    "subject": mail.subject, "date": mail.date, "text": mail.snippet
                },
                "questions": questions
            });
            let result = self.send::<HashMap<String, Noul>>(model, body).await?;
            for i in 0..group.len() {
                scores.push(
                    result.answers.get(&format!("label{i}")).ok_or(ClefError::Unreadable)?.noul,
                );
            }
        }
        Ok(scores)
    }

    pub async fn ask(
        &self,
        model: Model,
        mail: &Mail,
        facts: &Facts,
        settled: Settled,
    ) -> Result<(Seen, u64), ClefError> {
        let body = request(model, mail, facts, settled);
        let Answered { answers, usage } = self.send::<Answers>(model, body).await?;
        let (who, p_who) = match (settled.who, answers.who) {
            (Some(who), _) => (who, 1.0),
            (None, Some(answer)) => answer.top(),
            (None, None) => return Err(ClefError::Unreadable),
        };
        let (what, p_what) = match (settled.what, answers.what) {
            (Some(what), _) => (what, 1.0),
            (None, Some(answer)) => answer.top(),
            (None, None) => return Err(ClefError::Unreadable),
        };
        Ok((
            Seen {
                who,
                p_who,
                what,
                p_what,
                needs_me: answers.needs_me.noul,
                now: answers.now.noul,
                money: answers.money.noul,
                recruiting: answers.recruiting.noul,
                many: answers.many.noul,
            },
            usage.input_tokens,
        ))
    }
}
