use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum Action {
    Label,
    SkipInbox,
    SkipInboxRead,
    Star,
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
    pub description: String,
    pub action: Action,
    pub on: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Rule {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub who: Option<Who>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub what: Option<What>,
    pub label: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Config {
    #[serde(default)]
    pub model: Model,
    pub labels: Vec<Label>,
    #[serde(default = "crate::defaults::rules")]
    pub rules: Vec<Rule>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Sender {
    Customer,
    Prospect,
    Candidate,
    Partner,
    Colleague,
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Signals {
    pub list: bool,
    pub automated: bool,
    pub no_reply: bool,
    pub calendar: bool,
    pub from_own_domain: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ToMe {
    Direct,
    Cc,
    List,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Mail {
    pub id: String,
    pub thread_id: String,
    pub from_name: String,
    pub from_address: String,
    pub to_me: ToMe,
    pub recipients: usize,
    pub subject: String,
    pub date: String,
    pub is_reply: bool,
    pub in_inbox: bool,
    pub starred: bool,
    pub signals: Signals,
    pub category: Option<String>,
    pub snippet: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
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
    pub message_id: String,
    pub thread_id: String,
    pub who: Who,
    pub p_who: f64,
    pub what: What,
    pub p_what: f64,
    pub needs_me: f64,
    pub now: f64,
    pub money: f64,
    pub recruiting: f64,
    pub many: f64,
    pub outcome: Outcome,
    pub label: Option<String>,
    pub action: Option<Action>,
    pub held: Option<Held>,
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
    pub const fn moves(self) -> bool {
        matches!(self, Self::SkipInbox | Self::SkipInboxRead)
    }
}

pub fn settle(mail: &Mail, facts: &Facts) -> Settled {
    let who = match facts.sender {
        Sender::Customer | Sender::Prospect => Some(Who::Customer),
        Sender::Candidate => Some(Who::Candidate),
        Sender::Colleague => Some(Who::Colleague),
        Sender::Partner | Sender::Correspondent => None,
        Sender::Unknown if mail.signals.automated || mail.signals.no_reply => Some(Who::Service),
        Sender::Unknown => mail.signals.from_own_domain.then_some(Who::Colleague),
    };
    Settled { who, what: mail.signals.calendar.then_some(What::Meeting) }
}

pub fn decide(config: &Config, mail: &Mail, facts: &Facts, seen: Seen) -> Decision {
    let limits = config.model.limits();
    let who = (seen.p_who >= limits.confident).then_some(seen.who);
    let bulk = mail.signals.bulk();
    let backed = match seen.what {
        What::Notification => seen.who == Who::Service,
        What::Newsletter => seen.many >= limits.many,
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
            _ => limits.what,
        };
        (seen.p_what >= floor).then_some(seen.what)
    };
    let rule = config.rules.iter().find(|rule| {
        rule.who.is_none_or(|wanted| Some(wanted) == who)
            && rule.what.is_none_or(|wanted| Some(wanted) == what)
    });
    let label = rule
        .and_then(|rule| rule.label.as_deref())
        .and_then(|key| config.labels.iter().find(|label| label.on && label.key == key));
    let outcome = match (rule, label) {
        (_, Some(_)) => Outcome::Labelled,
        (Some(_), None) => Outcome::Alone,
        (None, None) => Outcome::Undecided,
    };
    let proven = match what {
        Some(What::Notification) => who == Some(Who::Service) && seen.p_what >= limits.confident,
        Some(What::Newsletter) => (bulk || backed) && seen.p_what >= limits.what,
        _ => false,
    };
    let held = match label {
        Some(label) if label.action.moves() => {
            if !mail.in_inbox {
                Some(Held::Outside)
            } else if mail.starred {
                Some(Held::Starred)
            } else if seen.now >= limits.now {
                Some(Held::Now)
            } else if seen.needs_me >= limits.asked {
                Some(Held::Asked)
            } else if seen.money >= limits.money_holds {
                Some(Held::Money)
            } else if facts.sender != Sender::Unknown {
                Some(Held::Known)
            } else if mail.signals.from_own_domain {
                Some(Held::Internal)
            } else if mail.is_reply {
                Some(Held::Reply)
            } else if !proven {
                Some(Held::Unproven)
            } else {
                None
            }
        }
        _ => None,
    };
    Decision {
        message_id: mail.id.clone(),
        thread_id: mail.thread_id.clone(),
        who: seen.who,
        p_who: seen.p_who,
        what: seen.what,
        p_what: seen.p_what,
        needs_me: seen.needs_me,
        now: seen.now,
        money: seen.money,
        recruiting: seen.recruiting,
        many: seen.many,
        outcome,
        label: label.map(|label| label.key.clone()),
        action: label.map(|label| if held.is_some() { Action::Label } else { label.action }),
        held,
    }
}
