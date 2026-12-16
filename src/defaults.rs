use crate::domain::{Action, Config, Field, Label, Mail, Model, What, Who};

pub fn kind(who: Option<Who>, what: Option<What>) -> Option<Option<&'static str>> {
    Some(match (who, what) {
        (Some(Who::Private), _) => None,
        (_, Some(What::Invoice)) => Some("ekonomi"),
        (_, Some(What::Meeting)) => Some("moten"),
        (Some(Who::Colleague), Some(What::Profile)) => Some("kandidater"),
        (_, Some(What::Newsletter)) => Some("nyhetsbrev"),
        (_, Some(What::Notification)) => Some("aviseringar"),
        (Some(Who::Colleague), _) => None,
        (Some(Who::Customer), Some(What::Assignment)) => Some("uppdrag"),
        (Some(Who::Customer), _) => Some("kunder"),
        (Some(Who::Candidate), _) | (_, Some(What::Profile)) => Some("kandidater"),
        (Some(Who::Broker), _) | (_, Some(What::Assignment)) => Some("uppdrag"),
        (_, Some(What::Inquiry)) => Some("kunder"),
        (_, Some(What::Pitch)) => Some("saljmail"),
        (_, Some(What::Conversation)) => None,
        _ => return None,
    })
}

const BUILT_INS: &[(&str, &str, &str)] = &[
    (
        "kunder",
        "Kunder",
        "Mail som en människa hos en kund eller möjlig kund har skrivit till mig, oavsett vad det handlar om.",
    ),
    (
        "uppdrag",
        "Uppdrag",
        "Förfrågningar om konsultuppdrag från konsultmäklare, portaler och upphandlingar, och besked om dem.",
    ),
    (
        "kandidater",
        "Kandidater",
        "Mail från eller om personer som söker jobb hos oss eller erbjuds som konsulter.",
    ),
    (
        "moten",
        "Möten",
        "Automatiska utskick från en kalender: inbjudningar, svar, ändringar och inställda möten.",
    ),
    (
        "ekonomi",
        "Ekonomi",
        "Fakturor, kvitton, betalningspåminnelser, utlägg, lön, moms och skatt, och besked från banken.",
    ),
    (
        "aviseringar",
        "Aviseringar",
        "Automatiska meddelanden från tjänster och verktyg som ingen människa har skrivit.",
    ),
    (
        "nyhetsbrev",
        "Nyhetsbrev",
        "Nyhetsbrev, reklam, erbjudanden och inbjudningar till event som skickas till många.",
    ),
    (
        "saljmail",
        "Säljmail",
        "Någon jag inte känner vill sälja något till mig eller boka ett möte.",
    ),
];

impl Label {
    pub fn built_in(&self) -> Option<&'static str> {
        BUILT_INS.iter().find(|(key, _, _)| *key == self.key).map(|(_, _, text)| *text)
    }

    pub fn can_skip_inbox(&self) -> bool {
        matches!(self.key.as_str(), "nyhetsbrev" | "aviseringar") || !self.when.is_empty()
    }

    pub fn matches(&self, mail: &Mail) -> bool {
        self.when.iter().any(|rule| {
            let text = rule.contains.trim().to_lowercase();
            !text.is_empty()
                && match rule.field {
                    Field::From => {
                        sent_by(&mail.from_address, &text)
                            || !text.contains('@') && mail.from_name.to_lowercase().contains(&text)
                    }
                    Field::To => mail.addresses.iter().any(|a| sent_by(a, &text)),
                    Field::Subject => mail.subject.to_lowercase().contains(&text),
                }
        })
    }
}

fn sent_by(address: &str, text: &str) -> bool {
    match (text.split_once('@'), address.rsplit_once('@')) {
        (Some(("", domain)), Some((_, host))) => {
            host == domain || host.strip_suffix(domain).is_some_and(|sub| sub.ends_with('.'))
        }
        (Some((_, domain)), _) if domain.contains('.') => address == text,
        _ => address.contains(text),
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            model: Model::default(),
            labels: BUILT_INS
                .iter()
                .map(|&(key, name, _)| Label {
                    key: key.to_owned(),
                    name: name.to_owned(),
                    action: Action::Label,
                    on: true,
                    when: vec![],
                    ask: None,
                })
                .collect(),
        }
    }
}

pub fn settings<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Vec<Label>, D::Error> {
    use serde::{Deserialize, de::Error};
    let mut labels = Vec::<Label>::deserialize(input)?;
    let mut keys = std::collections::HashSet::new();
    for label in &mut labels {
        let key = &label.key;
        if !(1..=40).contains(&key.len())
            || !key.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            || !keys.insert(key.clone())
        {
            return Err(D::Error::custom("Invalid or duplicate label key"));
        }
        label.when.retain(|rule| !rule.contains.trim().is_empty());
        label.ask = label.ask.take().filter(|s| !s.trim().is_empty() && label.built_in().is_none());
    }
    labels.extend(Config::default().labels.into_iter().filter(|l| !keys.contains(&l.key)));
    labels.sort_by_key(|l| l.built_in().is_none());
    Ok(labels)
}

impl Config {
    pub fn archive_preview() -> Self {
        let mut config = Self::default();
        for label in &mut config.labels {
            if matches!(label.key.as_str(), "nyhetsbrev" | "aviseringar") {
                label.action = Action::SkipInbox;
            }
        }
        config
    }
}
