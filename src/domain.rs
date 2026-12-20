use rmcp::schemars::{self, JsonSchema};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum Action {
    Label,
    SkipInbox,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Model {
    ClefFlash,
    #[default]
    Clef,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Who {
    Customer,
    Candidate,
    Broker,
    Vendor,
    Colleague,
    Service,
    Private,
    Stranger,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum What {
    Invoice,
    Meeting,
    Inquiry,
    Assignment,
    Profile,
    Newsletter,
    Notification,
    Pitch,
    Conversation,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Label {
    pub key: String,
    pub name: String,
    pub action: Action,
    pub on: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub when: Vec<Rule>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Rule {
    pub field: Field,
    pub contains: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Field {
    From,
    To,
    Subject,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Config {
    #[serde(default)]
    pub model: Model,
    #[serde(deserialize_with = "crate::defaults::settings")]
    pub labels: Vec<Label>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Sender {
    Customer,
    Prospect,
    Candidate,
    Partner,
    Colleague,
    Contact,
    Correspondent,
    #[default]
    Unknown,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Facts {
    pub sender: Sender,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub company: Option<String>,
}

impl Facts {
    pub fn from_the_caller(&self) -> bool {
        !matches!(self.sender, Sender::Unknown | Sender::Correspondent)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Signals {
    pub list: bool,
    pub automated: bool,
    pub no_reply: bool,
    pub calendar: bool,
    pub from_own_domain: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ToMe {
    Direct,
    Cc,
    List,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Mail {
    pub id: String,
    pub thread_id: String,
    pub from_name: String,
    pub from_address: String,
    pub to_me: ToMe,
    pub addresses: Vec<String>,
    pub recipients: usize,
    pub received: String,
    pub subject: String,
    pub date: String,
    pub is_reply: bool,
    pub in_inbox: bool,
    pub starred: bool,
    pub signals: Signals,
    pub category: Option<String>,
    pub snippet: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Seen {
    pub who: Who,
    pub p_who: f64,
    pub what: What,
    pub p_what: f64,
    pub needs_me: f64,
    pub now: f64,
    pub money: f64,
    pub recruiting: f64,
    pub many: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Settled {
    pub who: Option<Who>,
    pub what: Option<What>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Held {
    Outside,
    Starred,
    Now,
    Asked,
    Money,
    Known,
    Internal,
    Reply,
    Unproven,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    Labelled,
    Alone,
    Undecided,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Decision {
    pub labels: Vec<String>,
    pub outcome: Outcome,
    pub skips_inbox: bool,
    pub held: Option<Held>,
    pub why: Why,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Why {
    pub who: Option<Who>,
    pub what: Option<What>,
    pub by: std::collections::BTreeMap<String, By>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum By {
    Kind,
    Rule,
    Ask,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Evidence {
    pub mail: Mail,
    pub facts: Facts,
    pub model: Model,
    pub seen: Seen,
    pub answers: std::collections::BTreeMap<String, f64>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limits {
    pub confident: f64,
    pub what: f64,
    pub clear: f64,
    pub backed: f64,
    pub asked: f64,
    pub many: f64,
    pub now: f64,
    pub money: f64,
    pub money_holds: f64,
    pub recruiting: f64,
}

impl Model {
    pub const fn name(self) -> &'static str {
        match self {
            Self::ClefFlash => "clef-flash",
            Self::Clef => "clef",
        }
    }

    pub const fn limits(self) -> Limits {
        let (recruiting, clear, many) = match self {
            Self::ClefFlash => (0.65, 0.87, 0.8),
            Self::Clef => (0.5, 0.65, 0.6),
        };
        Limits {
            confident: 0.7,
            what: 0.5,
            clear,
            backed: 0.35,
            asked: 0.75,
            many,
            now: 0.3,
            money: 0.5,
            money_holds: 0.3,
            recruiting,
        }
    }
}

impl Settled {
    pub fn decided(self) -> Option<Seen> {
        (self.what == Some(What::Meeting)).then_some(Seen {
            who: self.who.unwrap_or(Who::Stranger),
            p_who: if self.who.is_some() { 1.0 } else { 0.0 },
            what: What::Meeting,
            p_what: 1.0,
            needs_me: 1.0,
            now: 0.0,
            money: 0.0,
            recruiting: 0.0,
            many: 0.0,
        })
    }
}

impl Signals {
    pub const fn bulk(self) -> bool {
        self.list || self.automated || self.no_reply
    }
}

impl Action {
    pub fn moves(self) -> bool {
        self == Self::SkipInbox
    }
}

pub fn settle(mail: &Mail, facts: &Facts) -> Settled {
    let who = match facts.sender {
        Sender::Customer | Sender::Prospect => Some(Who::Customer),
        Sender::Candidate => Some(Who::Candidate),
        Sender::Colleague => Some(Who::Colleague),
        Sender::Partner | Sender::Contact | Sender::Correspondent => None,
        Sender::Unknown if mail.signals.automated || mail.signals.no_reply => Some(Who::Service),
        Sender::Unknown => mail.signals.from_own_domain.then_some(Who::Colleague),
    };
    Settled { who, what: mail.signals.calendar.then_some(What::Meeting) }
}

pub fn decide(config: &Config, evidence: &Evidence) -> Decision {
    let Evidence { mail, facts, model, seen, answers } = evidence;
    let limits = model.limits();
    let who = (seen.p_who >= limits.confident).then_some(seen.who);
    let bulk = mail.signals.bulk();
    let backed = match seen.what {
        What::Notification => seen.who == Who::Service,
        What::Newsletter => seen.many >= limits.many && (bulk || who != Some(Who::Customer)),
        _ => false,
    };
    let what = if seen.money >= limits.money {
        Some(What::Invoice)
    } else if seen.recruiting >= limits.recruiting {
        Some(What::Profile)
    } else {
        let floor = match seen.what {
            _ if backed => limits.backed,
            What::Assignment if who == Some(Who::Customer) => limits.clear,
            What::Newsletter if !bulk && who == Some(Who::Customer) => limits.clear,
            _ => limits.what,
        };
        (seen.p_what >= floor).then_some(seen.what)
    };
    let kind = crate::defaults::kind(who, what);
    let proven = match what {
        Some(What::Notification) => who == Some(Who::Service) && seen.p_what >= limits.confident,
        Some(What::Newsletter) => (bulk || backed) && seen.p_what >= limits.what,
        _ => false,
    };
    let mut held = if !mail.in_inbox {
        Some(Held::Outside)
    } else if mail.starred {
        Some(Held::Starred)
    } else if seen.now >= limits.now {
        Some(Held::Now)
    } else if seen.needs_me >= limits.asked {
        Some(Held::Asked)
    } else if seen.money >= limits.money_holds || seen.what == What::Invoice {
        Some(Held::Money)
    } else if mail.is_reply {
        Some(Held::Reply)
    } else {
        mail.from_address.is_empty().then_some(Held::Unproven)
    };
    let mut labels = Vec::new();
    let mut why = Why { who, what, by: Default::default() };
    let mut unanimous = true;
    let enabled = || config.labels.iter().filter(|l| l.on);
    let winner = enabled().find(|l| l.built_in().is_some() && l.matches(mail));
    for label in enabled() {
        let by = if label.built_in().is_some() {
            if let Some(first) = winner {
                if first.key != label.key {
                    continue;
                }
                By::Rule
            } else {
                if kind.flatten() != Some(&label.key) {
                    continue;
                }
                held = held.or(if facts.sender != Sender::Unknown {
                    Some(Held::Known)
                } else if mail.signals.from_own_domain {
                    Some(Held::Internal)
                } else {
                    (!proven).then_some(Held::Unproven)
                });
                By::Kind
            }
        } else if label.matches(mail) {
            By::Rule
        } else if let Some(answer) = label.ask.as_ref().map(|ask| answers.get(ask)) {
            if answer.is_none_or(|p| *p >= 0.5) {
                held = held.or(Some(Held::Unproven));
            }
            if answer.is_none_or(|p| *p < 0.5) {
                continue;
            }
            By::Ask
        } else {
            continue;
        };
        labels.push(label.key.clone());
        why.by.insert(label.key.clone(), by);
        unanimous &= label.action.moves();
    }
    let outcome = if !labels.is_empty() {
        Outcome::Labelled
    } else if kind.is_some() {
        Outcome::Alone
    } else {
        Outcome::Undecided
    };
    let skips_inbox = !labels.is_empty() && unanimous && held.is_none();
    Decision { labels, outcome, skips_inbox, held, why }
}
