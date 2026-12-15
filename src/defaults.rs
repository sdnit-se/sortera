use crate::domain::{Action, Config, Label, Model, Rule, What, Who};

pub fn rules() -> Vec<Rule> {
    let rule = |who, what, label: Option<&str>| Rule { who, what, label: label.map(str::to_owned) };
    vec![
        rule(Some(Who::Private), None, None),
        rule(None, Some(What::Invoice), Some("ekonomi")),
        rule(None, Some(What::Meeting), Some("moten")),
        rule(Some(Who::Colleague), Some(What::Profile), Some("kandidater")),
        rule(None, Some(What::Newsletter), Some("nyhetsbrev")),
        rule(None, Some(What::Notification), Some("aviseringar")),
        rule(Some(Who::Colleague), None, None),
        rule(Some(Who::Customer), Some(What::Assignment), Some("uppdrag")),
        rule(Some(Who::Customer), None, Some("kunder")),
        rule(Some(Who::Candidate), None, Some("kandidater")),
        rule(None, Some(What::Profile), Some("kandidater")),
        rule(Some(Who::Broker), None, Some("uppdrag")),
        rule(None, Some(What::Assignment), Some("uppdrag")),
        rule(None, Some(What::Inquiry), Some("kunder")),
        rule(None, Some(What::Pitch), Some("saljmail")),
        rule(None, Some(What::Conversation), None),
    ]
}

impl Default for Config {
    fn default() -> Self {
        let label = |key: &str, name: &str, description: &str| Label {
            key: key.to_owned(),
            name: name.to_owned(),
            description: description.to_owned(),
            action: Action::Label,
            on: true,
        };
        Self {
            model: Model::default(),
            labels: vec![
                label(
                    "kunder",
                    "Kunder",
                    "Mail som en människa hos en kund eller möjlig kund har skrivit till mig, oavsett vad det handlar om.",
                ),
                label(
                    "uppdrag",
                    "Uppdrag",
                    "Förfrågningar om konsultuppdrag från konsultmäklare, portaler och upphandlingar, och besked om dem.",
                ),
                label(
                    "kandidater",
                    "Kandidater",
                    "Mail från eller om personer som söker jobb hos oss eller erbjuds som konsulter.",
                ),
                label(
                    "moten",
                    "Möten",
                    "Automatiska utskick från en kalender: inbjudningar, svar, ändringar och inställda möten.",
                ),
                label(
                    "ekonomi",
                    "Ekonomi",
                    "Fakturor, kvitton, betalningspåminnelser, utlägg, lön, moms och skatt, och besked från banken.",
                ),
                label(
                    "aviseringar",
                    "Aviseringar",
                    "Automatiska meddelanden från tjänster och verktyg som ingen människa har skrivit.",
                ),
                label(
                    "nyhetsbrev",
                    "Nyhetsbrev",
                    "Nyhetsbrev, reklam, erbjudanden och inbjudningar till event som skickas till många.",
                ),
                label(
                    "saljmail",
                    "Säljmail",
                    "Någon jag inte känner vill sälja något till mig eller boka ett möte.",
                ),
            ],
            rules: rules(),
        }
    }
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
