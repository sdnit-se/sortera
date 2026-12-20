use crate::domain::{Action, Config, Field, Label, Mail, Model, What, Who};

pub fn kind(who: Option<Who>, what: Option<What>) -> Option<Option<&'static str>> {
    Some(match (who, what) {
        (Some(Who::Private), _) => None,
        (_, Some(What::Invoice)) => Some("ekonomi"),
        (_, Some(What::Meeting)) => Some("moten"),
        (Some(Who::Colleague), Some(What::Profile)) => Some("kandidater"),
        (Some(Who::Colleague), Some(What::Notification)) => Some("aviseringar"),
        (Some(Who::Colleague), _) => None,
        (_, Some(What::Newsletter)) => Some("nyhetsbrev"),
        (_, Some(What::Notification)) => Some("aviseringar"),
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

const PUBLIC_DOMAINS: &[&str] = &[
    "gmail.com",
    "googlemail.com",
    "icloud.com",
    "me.com",
    "mac.com",
    "proton.me",
    "protonmail.com",
    "pm.me",
    "aol.com",
    "myyahoo.com",
    "hey.com",
    "zoho.com",
    "yandex.com",
    "yandex.ru",
    "mail.com",
    "msn.com",
    "comcast.net",
    "tuta.com",
    "tutanota.com",
    "web.de",
    "telia.com",
    "telia.se",
    "bredband.net",
    "comhem.net",
    "bahnhof.se",
    "spray.se",
];

fn is_public_domain(domain: &str) -> bool {
    PUBLIC_DOMAINS.contains(&domain)
        || domain.split_once('.').is_some_and(|(host, tld)| {
            matches!(host, "hotmail" | "outlook" | "live" | "yahoo" | "gmx" | "fastmail")
                && matches!(
                    tld,
                    "com"
                        | "net"
                        | "org"
                        | "fm"
                        | "us"
                        | "uk"
                        | "se"
                        | "co.uk"
                        | "com.au"
                        | "de"
                        | "fr"
                        | "it"
                        | "es"
                        | "nl"
                        | "no"
                        | "dk"
                        | "fi"
                        | "at"
                        | "ch"
                        | "ca"
                        | "co.jp"
                        | "jp"
                        | "cn"
                        | "im"
                        | "in"
                        | "mx"
                        | "to"
                        | "tw"
                )
        })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identity {
    pub primary: String,
    pub addresses: Vec<String>,
    pub domains: Vec<String>,
}

impl Identity {
    pub fn from_addresses(primary: String, aliases: impl IntoIterator<Item = String>) -> Self {
        let primary = primary.trim().to_lowercase();
        let mut addresses = vec![primary.clone()];
        for alias in aliases.into_iter().map(|a| a.trim().to_lowercase()) {
            let ok = alias.split_once('@').is_some_and(|(local, domain)| {
                !local.is_empty()
                    && !domain.is_empty()
                    && !domain.contains('@')
                    && domain.contains('.')
            }) && !alias.contains(char::is_whitespace);
            if ok && !addresses.contains(&alias) {
                addresses.push(alias);
            }
        }
        let mut domains = Vec::new();
        for domain in addresses.iter().filter_map(|a| a.split('@').nth(1)) {
            if !domain.is_empty()
                && !is_public_domain(domain)
                && !domains.iter().any(|d| d == domain)
            {
                domains.push(domain.to_owned());
            }
        }
        Self { primary, addresses, domains }
    }

    pub fn owns(&self, address: &str) -> bool {
        self.addresses.iter().any(|owned| owned == address)
    }

    pub fn own_domain(&self, address: &str) -> bool {
        address.split('@').nth(1).is_some_and(|d| self.domains.iter().any(|own| own == d))
    }
}

pub fn list_matches(list_id: &str, address: &str) -> bool {
    let Some((local, domain)) = address.split_once('@') else {
        return false;
    };
    let Some(start) = list_id.rfind('<') else {
        return false;
    };
    let Some(end) = list_id[start + 1..].find('>') else {
        return false;
    };
    let id: String = list_id[start + 1..start + 1 + end]
        .chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect();
    id == format!("{local}.{domain}")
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
