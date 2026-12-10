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
    #[serde(default = "default_rules")]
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
    pub money: f64,
    pub recruiting: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Settled {
    pub who: Option<Who>,
    pub what: Option<What>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Held {
    Money,
    Known,
    Reply,
    Unproven,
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
    pub money: f64,
    pub recruiting: f64,
    pub label: Option<String>,
    pub action: Option<Action>,
    pub held: Option<Held>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limits {
    pub who: f64,
    pub what: f64,
    pub clear: f64,
    pub backed: f64,
    pub needs_me: f64,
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
        let (recruiting, clear) = match self {
            Self::ClefFlash => (0.7, 0.87),
            Self::Clef => (0.5, 0.65),
        };
        Limits {
            who: 0.7,
            what: 0.5,
            clear,
            backed: 0.35,
            needs_me: 0.3,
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
            money: 0.0,
            recruiting: 0.0,
        })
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
        Sender::Partner => None,
        Sender::Unknown if mail.signals.automated || mail.signals.no_reply => Some(Who::Service),
        Sender::Unknown => mail.signals.from_own_domain.then_some(Who::Colleague),
    };
    Settled { who, what: mail.signals.calendar.then_some(What::Meeting) }
}

pub fn decide(config: &Config, mail: &Mail, facts: &Facts, seen: Seen) -> Decision {
    let limits = config.model.limits();
    let who = (seen.p_who >= limits.who).then_some(seen.who);
    let bulk = mail.signals.list || mail.signals.automated || mail.signals.no_reply;
    let backed = match seen.what {
        What::Notification => seen.who == Who::Service,
        What::Newsletter => seen.needs_me <= limits.needs_me,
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
    let label = config
        .rules
        .iter()
        .find(|rule| {
            rule.who.is_none_or(|wanted| Some(wanted) == who)
                && rule.what.is_none_or(|wanted| Some(wanted) == what)
        })
        .and_then(|rule| rule.label.as_deref())
        .and_then(|key| config.labels.iter().find(|label| label.on && label.key == key));
    let held = match label {
        Some(label) if label.action.moves() => {
            if seen.money >= limits.money_holds {
                Some(Held::Money)
            } else if facts.sender != Sender::Unknown {
                Some(Held::Known)
            } else if mail.is_reply && who != Some(Who::Service) {
                Some(Held::Reply)
            } else if seen.p_what < limits.what || !(bulk || backed) {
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
        money: seen.money,
        recruiting: seen.recruiting,
        label: label.map(|label| label.key.clone()),
        action: label.map(|label| if held.is_some() { Action::Label } else { label.action }),
        held,
    }
}

pub fn default_rules() -> Vec<Rule> {
    let rule = |who, what, label: Option<&str>| Rule { who, what, label: label.map(str::to_owned) };
    vec![
        rule(Some(Who::Private), None, None),
        rule(None, Some(What::Invoice), Some("ekonomi")),
        rule(None, Some(What::Meeting), Some("moten")),
        rule(Some(Who::Colleague), Some(What::Profile), Some("kandidater")),
        rule(Some(Who::Colleague), None, None),
        rule(None, Some(What::Newsletter), Some("nyhetsbrev")),
        rule(None, Some(What::Notification), Some("aviseringar")),
        rule(Some(Who::Customer), Some(What::Assignment), Some("uppdrag")),
        rule(Some(Who::Customer), None, Some("kunder")),
        rule(Some(Who::Candidate), None, Some("kandidater")),
        rule(None, Some(What::Profile), Some("kandidater")),
        rule(Some(Who::Broker), None, Some("uppdrag")),
        rule(None, Some(What::Assignment), Some("uppdrag")),
        rule(None, Some(What::Inquiry), Some("kunder")),
        rule(None, Some(What::Pitch), Some("saljmail")),
    ]
}

impl Default for Config {
    fn default() -> Self {
        let label = |key: &str, name: &str, action, description: &str| Label {
            key: key.to_owned(),
            name: name.to_owned(),
            description: description.to_owned(),
            action,
            on: true,
        };
        Self {
            model: Model::default(),
            labels: vec![
                label(
                    "kunder",
                    "Kunder",
                    Action::Label,
                    "Mail som en människa hos en kund eller möjlig kund har skrivit till mig, oavsett vad det handlar om.",
                ),
                label(
                    "uppdrag",
                    "Uppdrag",
                    Action::Label,
                    "Förfrågningar om konsultuppdrag från konsultmäklare, portaler och upphandlingar, och besked om dem.",
                ),
                label(
                    "kandidater",
                    "Kandidater",
                    Action::Label,
                    "Mail från eller om personer som söker jobb hos oss eller erbjuds som konsulter.",
                ),
                label(
                    "moten",
                    "Möten",
                    Action::Label,
                    "Automatiska utskick från en kalender: inbjudningar, svar, ändringar och inställda möten.",
                ),
                label(
                    "ekonomi",
                    "Ekonomi",
                    Action::Label,
                    "Fakturor, kvitton, betalningspåminnelser, utlägg, lön, moms och skatt, och besked från banken.",
                ),
                label(
                    "aviseringar",
                    "Aviseringar",
                    Action::SkipInbox,
                    "Automatiska meddelanden från tjänster och verktyg som ingen människa har skrivit.",
                ),
                label(
                    "nyhetsbrev",
                    "Nyhetsbrev",
                    Action::SkipInbox,
                    "Nyhetsbrev, reklam, erbjudanden och inbjudningar till event som skickas till många.",
                ),
                label(
                    "saljmail",
                    "Säljmail",
                    Action::Label,
                    "Någon jag inte känner vill sälja något till mig eller boka ett möte.",
                ),
            ],
            rules: default_rules(),
        }
    }
}
