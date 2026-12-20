use sortera::domain::{
    Action, Config, Decision, Evidence, Facts, Field, Held, Mail, Model, Outcome, Rule, Seen,
    Sender, Signals, ToMe, What, Who, settle,
};

fn decide(config: &Config, mail: &Mail, facts: &Facts, seen: Seen) -> Decision {
    sortera::domain::decide(
        config,
        &Evidence {
            mail: mail.clone(),
            facts: facts.clone(),
            model: config.model,
            seen,
            answers: Default::default(),
        },
    )
}

fn mail(signals: Signals) -> Mail {
    Mail {
        id: "m".into(),
        thread_id: "t".into(),
        from_name: "Avsändare".into(),
        from_address: "avsandare@example.se".into(),
        to_me: ToMe::Direct,
        addresses: vec![],
        received: "2026-12-09T13:02:00Z".into(),
        recipients: 1,
        subject: "Ämne".into(),
        date: "Wed, 9 Dec 2026 14:02:00 +0100".into(),
        is_reply: false,
        in_inbox: true,
        starred: false,
        signals,
        category: None,
        snippet: String::new(),
    }
}

fn saw(who: Who, what: What) -> Seen {
    Seen {
        who,
        p_who: 0.95,
        what,
        p_what: 0.95,
        needs_me: 0.1,
        now: 0.02,
        money: 0.02,
        recruiting: 0.02,
        many: 0.9,
    }
}

fn stranger() -> Facts {
    Facts::default()
}

fn label(who: Who, what: What) -> Option<String> {
    decide(&Config::default(), &mail(Signals::default()), &stranger(), saw(who, what))
        .labels
        .first()
        .cloned()
}

fn outcome(
    signals: Signals,
    facts: &Facts,
    seen: Seen,
    reply: bool,
) -> (Option<Action>, Option<Held>) {
    let mail = Mail { is_reply: reply, ..mail(signals) };
    let decision = decide(&Config::archive_preview(), &mail, facts, seen);
    (
        decision
            .labels
            .first()
            .map(|_| if decision.skips_inbox { Action::SkipInbox } else { Action::Label }),
        decision.held,
    )
}

const BULK: Signals = Signals {
    list: true,
    automated: false,
    no_reply: false,
    calendar: false,
    from_own_domain: false,
};

#[test]
fn who_sent_a_mail_and_what_it_is_give_its_label() {
    for (who, what, expected) in [
        (Who::Customer, What::Conversation, Some("kunder")),
        (Who::Customer, What::Invoice, Some("ekonomi")),
        (Who::Colleague, What::Profile, Some("kandidater")),
        (Who::Stranger, What::Inquiry, Some("kunder")),
        (Who::Broker, What::Inquiry, Some("uppdrag")),
        (Who::Customer, What::Meeting, Some("moten")),
        (Who::Customer, What::Newsletter, Some("nyhetsbrev")),
        (Who::Vendor, What::Invoice, Some("ekonomi")),
        (Who::Candidate, What::Invoice, Some("ekonomi")),
        (Who::Candidate, What::Conversation, Some("kandidater")),
        (Who::Stranger, What::Profile, Some("kandidater")),
        (Who::Broker, What::Conversation, Some("uppdrag")),
        (Who::Service, What::Assignment, Some("uppdrag")),
        (Who::Service, What::Notification, Some("aviseringar")),
        (Who::Stranger, What::Pitch, Some("saljmail")),
        (Who::Stranger, What::Conversation, None),
        (Who::Vendor, What::Conversation, None),
        (Who::Colleague, What::Newsletter, None),
        (Who::Colleague, What::Notification, Some("aviseringar")),
        (Who::Colleague, What::Pitch, None),
        (Who::Colleague, What::Meeting, Some("moten")),
        (Who::Private, What::Newsletter, None),
        (Who::Private, What::Meeting, None),
    ] {
        assert_eq!(label(who, what).as_deref(), expected, "{who:?} {what:?}");
    }
}

#[test]
fn an_answer_the_model_is_unsure_of_is_not_used() {
    let config = Config { model: Model::ClefFlash, ..Config::default() };
    let plain = mail(Signals::default());
    let label =
        |config: &Config, seen| decide(config, &plain, &stranger(), seen).labels.first().cloned();
    let unsure_who = Seen { p_who: 0.69, ..saw(Who::Customer, What::Pitch) };
    assert_eq!(label(&config, unsure_who).as_deref(), Some("saljmail"));
    let unsure_what = Seen { p_what: 0.49, ..saw(Who::Stranger, What::Meeting) };
    assert_eq!(label(&config, unsure_what), None);
    let perhaps_recruiting = Seen { recruiting: 0.6, ..saw(Who::Stranger, What::Conversation) };
    assert_eq!(label(&config, perhaps_recruiting), None);
    let clef = Config { model: Model::Clef, ..Config::default() };
    assert_eq!(label(&clef, perhaps_recruiting).as_deref(), Some("kandidater"));
}

#[test]
fn headers_and_the_crm_settle_what_they_can() {
    let known = |sender| Facts { sender, company: None };
    let plain = mail(Signals::default());
    assert_eq!(settle(&plain, &known(Sender::Customer)).who, Some(Who::Customer));
    assert_eq!(settle(&plain, &known(Sender::Prospect)).who, Some(Who::Customer));
    assert_eq!(settle(&plain, &known(Sender::Contact)).who, None);
    assert_eq!(settle(&plain, &known(Sender::Candidate)).who, Some(Who::Candidate));
    assert_eq!(settle(&plain, &known(Sender::Colleague)).who, Some(Who::Colleague));
    assert_eq!(settle(&plain, &known(Sender::Partner)).who, None);
    assert_eq!(settle(&plain, &stranger()).who, None);
    let robot = mail(Signals { no_reply: true, ..Signals::default() });
    assert_eq!(settle(&robot, &stranger()).who, Some(Who::Service));
    assert_eq!(settle(&robot, &known(Sender::Customer)).who, Some(Who::Customer));
    let own = mail(Signals { from_own_domain: true, ..Signals::default() });
    assert_eq!(settle(&own, &stranger()).who, Some(Who::Colleague));
    let invite = mail(Signals { calendar: true, ..Signals::default() });
    assert_eq!(settle(&invite, &stranger()).what, Some(What::Meeting));
    assert_eq!(settle(&plain, &stranger()).what, None);
}

#[test]
fn bulk_mail_leaves_the_inbox_but_never_from_someone_the_crm_knows_or_in_a_reply() {
    let newsletter = saw(Who::Vendor, What::Newsletter);
    assert_eq!(outcome(BULK, &stranger(), newsletter, false), (Some(Action::SkipInbox), None));
    for sender in
        [Sender::Customer, Sender::Prospect, Sender::Candidate, Sender::Partner, Sender::Contact]
    {
        let facts = Facts { sender, company: None };
        let seen =
            Seen { who: settle(&mail(BULK), &facts).who.unwrap_or(Who::Vendor), ..newsletter };
        let expected = (Some(Action::Label), Some(Held::Known));
        assert_eq!(outcome(BULK, &facts, seen, false), expected, "{sender:?}");
    }
    let colleague = Facts { sender: Sender::Colleague, company: None };
    assert_eq!(
        outcome(BULK, &colleague, saw(Who::Colleague, What::Newsletter), false),
        (None, None)
    );
    assert_eq!(
        outcome(BULK, &colleague, saw(Who::Colleague, What::Notification), false),
        (Some(Action::Label), Some(Held::Known))
    );
    assert_eq!(
        outcome(BULK, &stranger(), newsletter, true),
        (Some(Action::Label), Some(Held::Reply))
    );
    assert_eq!(
        outcome(BULK, &stranger(), saw(Who::Stranger, What::Pitch), false),
        (Some(Action::Label), Some(Held::Unproven))
    );
}

#[test]
fn without_bulk_headers_a_mail_leaves_only_when_two_answers_agree() {
    let bare = Signals::default();
    let mailing = saw(Who::Vendor, What::Newsletter);
    assert_eq!(outcome(bare, &stranger(), mailing, false), (Some(Action::SkipInbox), None));
    let to_me_alone = Seen { many: 0.59, ..mailing };
    let stays = (Some(Action::Label), Some(Held::Unproven));
    assert_eq!(outcome(bare, &stranger(), to_me_alone, false), stays);
    let from_a_service = saw(Who::Service, What::Notification);
    assert_eq!(outcome(bare, &stranger(), from_a_service, false), (Some(Action::SkipInbox), None));
    let from_a_person = saw(Who::Stranger, What::Notification);
    assert_eq!(outcome(bare, &stranger(), from_a_person, false), stays);
    let hesitant = Seen { p_what: 0.4, ..mailing };
    assert_eq!(outcome(bare, &stranger(), hesitant, false), stays);
    let alone = Seen { p_what: 0.4, ..to_me_alone };
    assert_eq!(outcome(bare, &stranger(), alone, false), (None, None));
}

#[test]
fn a_service_cannot_archive_a_reply_or_a_tentative_notice() {
    let notification = saw(Who::Stranger, What::Notification);
    assert_eq!(
        outcome(BULK, &stranger(), notification, true),
        (Some(Action::Label), Some(Held::Reply))
    );
    let from_a_service = saw(Who::Service, What::Notification);
    assert_eq!(
        outcome(BULK, &stranger(), from_a_service, true),
        (Some(Action::Label), Some(Held::Reply))
    );
    for tentative in
        [Seen { p_who: 0.45, ..from_a_service }, Seen { p_what: 0.55, ..from_a_service }]
    {
        assert_eq!(
            outcome(BULK, &stranger(), tentative, false),
            (Some(Action::Label), Some(Held::Unproven))
        );
    }
}

#[test]
fn a_clear_assignment_outranks_a_known_customer() {
    let plain = mail(Signals::default());
    let label = |model, p_what| {
        let config = Config { model, ..Config::default() };
        let seen = Seen { p_who: 1.0, p_what, ..saw(Who::Customer, What::Assignment) };
        decide(&config, &plain, &stranger(), seen).labels.first().cloned()
    };
    assert_eq!(label(Model::ClefFlash, 0.87).as_deref(), Some("uppdrag"));
    assert_eq!(label(Model::ClefFlash, 0.86).as_deref(), Some("kunder"));
    assert_eq!(label(Model::Clef, 0.65).as_deref(), Some("uppdrag"));
    assert_eq!(label(Model::Clef, 0.64).as_deref(), Some("kunder"));
}

#[test]
fn money_mail_is_ekonomi_whoever_sent_it_and_never_leaves_the_inbox() {
    let config = Config::archive_preview();
    let automatic = mail(Signals { automated: true, ..BULK });
    for who in [Who::Customer, Who::Service, Who::Colleague, Who::Candidate] {
        let seen = Seen { money: 0.5, ..saw(who, What::Notification) };
        let decision = decide(&config, &automatic, &stranger(), seen);
        assert_eq!(decision.labels.first().map(String::as_str), Some("ekonomi"), "{who:?}");
        assert_eq!(decision.why.what, Some(What::Invoice), "the reason names what gave the label");
        assert!(!decision.skips_inbox);
    }
    let perhaps_money = Seen { money: 0.3, ..saw(Who::Service, What::Notification) };
    let decision = decide(&config, &automatic, &stranger(), perhaps_money);
    assert_eq!(decision.labels.first().map(String::as_str), Some("aviseringar"));
    assert_eq!((decision.skips_inbox, decision.held), (false, Some(Held::Money)));
    let not_money = Seen { money: 0.29, ..perhaps_money };
    assert!(decide(&config, &automatic, &stranger(), not_money).skips_inbox);
}

#[test]
fn a_label_switched_off_or_a_changed_rule_changes_the_outcome() {
    let mut config = Config::default();
    config
        .labels
        .iter_mut()
        .filter(|label| label.key == "kunder")
        .for_each(|label| label.on = false);
    let plain = mail(Signals::default());
    let customer = saw(Who::Customer, What::Conversation);
    assert_eq!(decide(&config, &plain, &stranger(), customer).labels.first().cloned(), None);
    let mut config = Config::default();
    config.labels[1].when.push(Rule { field: Field::Subject, contains: " ämNE ".into() });
    assert_eq!(
        decide(&config, &plain, &stranger(), customer).labels.first().map(String::as_str),
        Some("uppdrag")
    );
}

#[test]
fn mail_the_reader_must_see_now_stays_whatever_its_label() {
    let automatic = Signals { automated: true, ..BULK };
    for seen in [saw(Who::Service, What::Notification), saw(Who::Vendor, What::Newsletter)] {
        let now = Seen { now: 0.3, ..seen };
        let stays = (Some(Action::Label), Some(Held::Now));
        assert_eq!(outcome(automatic, &stranger(), now, false), stays, "{:?}", seen.what);
        let later = Seen { now: 0.29, ..seen };
        let moves = (Some(Action::SkipInbox), None);
        assert_eq!(outcome(automatic, &stranger(), later, false), moves, "{:?}", seen.what);
    }
}

#[test]
fn a_notice_that_asks_the_reader_personally_stays_and_one_about_activity_moves() {
    let automatic = Signals { automated: true, ..BULK };
    let notice = saw(Who::Service, What::Notification);
    let asked = Seen { needs_me: 0.75, ..notice };
    let stays = (Some(Action::Label), Some(Held::Asked));
    assert_eq!(outcome(automatic, &stranger(), asked, false), stays);
    let activity = Seen { needs_me: 0.74, ..notice };
    let moves = (Some(Action::SkipInbox), None);
    assert_eq!(outcome(automatic, &stranger(), activity, false), moves);
}

#[test]
fn mail_from_the_own_domain_gets_a_label_but_never_leaves_the_inbox_by_itself() {
    let colleague = mail(Signals { from_own_domain: true, ..BULK });
    let who = settle(&colleague, &stranger()).who.unwrap();
    assert_eq!(who, Who::Colleague);
    let internal_list =
        decide(&Config::archive_preview(), &colleague, &stranger(), saw(who, What::Newsletter));
    assert!(internal_list.labels.is_empty());
    assert!(!internal_list.skips_inbox);
    let colleague_notice =
        decide(&Config::archive_preview(), &colleague, &stranger(), saw(who, What::Notification));
    assert_eq!(colleague_notice.labels, ["aviseringar"]);
    assert_eq!(
        (colleague_notice.skips_inbox, colleague_notice.held),
        (false, Some(Held::Internal))
    );
    let automated = mail(Signals { automated: true, from_own_domain: true, ..BULK });
    let service = settle(&automated, &stranger()).who.unwrap();
    assert_eq!(service, Who::Service);
    for (what, label) in [(What::Newsletter, "nyhetsbrev"), (What::Notification, "aviseringar")] {
        let decision =
            decide(&Config::archive_preview(), &automated, &stranger(), saw(service, what));
        assert_eq!(
            decision.labels.first().map(String::as_str),
            Some(label),
            "{service:?} {what:?}"
        );
        assert_eq!((decision.skips_inbox, decision.held), (false, Some(Held::Internal)));
    }
}

#[test]
fn a_non_bulk_borderline_newsletter_from_a_known_customer_stays_kunder() {
    let config = Config::default();
    let direct = mail(Signals::default());
    let customer = Facts { sender: Sender::Customer, company: Some("Acuminor".into()) };
    let borderline =
        Seen { p_who: 1.0, p_what: 0.61, many: 0.72, ..saw(Who::Customer, What::Newsletter) };
    assert_eq!(decide(&config, &direct, &customer, borderline).labels, ["kunder"]);
    let bulk_newsletter = mail(BULK);
    assert_eq!(decide(&config, &bulk_newsletter, &customer, borderline).labels, ["nyhetsbrev"]);
    let bulk_low_many = Seen { many: 0.1, ..borderline };
    assert_eq!(decide(&config, &bulk_newsletter, &customer, bulk_low_many).labels, ["nyhetsbrev"]);
}

#[test]
fn a_mail_left_alone_on_purpose_is_told_apart_from_one_that_could_not_be_decided() {
    let plain = mail(Signals::default());
    let decided = |seen| decide(&Config::default(), &plain, &stranger(), seen).outcome;
    assert_eq!(decided(saw(Who::Stranger, What::Pitch)), Outcome::Labelled);
    for seen in [
        saw(Who::Stranger, What::Conversation),
        saw(Who::Vendor, What::Conversation),
        Seen { p_who: 0.4, ..saw(Who::Stranger, What::Conversation) },
        saw(Who::Private, What::Newsletter),
        saw(Who::Colleague, What::Pitch),
    ] {
        assert_eq!(decided(seen), Outcome::Alone, "{:?} {:?}", seen.who, seen.what);
    }
    for seen in [
        Seen { p_what: 0.4, ..saw(Who::Stranger, What::Pitch) },
        Seen { p_who: 0.4, p_what: 0.4, ..saw(Who::Colleague, What::Conversation) },
    ] {
        assert_eq!(decided(seen), Outcome::Undecided, "{:?} {:?}", seen.who, seen.what);
    }
}

#[test]
fn a_personal_rule_proves_a_match_but_never_overrides_an_always_stays_reason() {
    let config: Config = serde_json::from_value(serde_json::json!({"labels":[
        {"key":"project","name":"Project","on":true,"action":"skipInbox",
         "when":[{"field":"from","contains":" AVSÄNDARE "}]}
    ]}))
    .unwrap();
    let known = Facts { sender: Sender::Customer, company: None };
    let plain = mail(Signals { from_own_domain: true, ..Signals::default() });
    let seen = saw(Who::Colleague, What::Conversation);
    for (mail, answers, held) in [
        (plain.clone(), seen, None),
        (Mail { in_inbox: false, ..plain.clone() }, seen, Some(Held::Outside)),
        (Mail { starred: true, ..plain.clone() }, seen, Some(Held::Starred)),
        (Mail { is_reply: true, ..plain.clone() }, seen, Some(Held::Reply)),
        (plain.clone(), Seen { now: 0.3, ..seen }, Some(Held::Now)),
        (plain.clone(), Seen { needs_me: 0.75, ..seen }, Some(Held::Asked)),
        (plain, Seen { money: 0.3, ..seen }, Some(Held::Money)),
    ] {
        let d = decide(&config, &mail, &known, answers);
        assert_eq!(d.labels, ["project"]);
        assert_eq!((d.skips_inbox, d.held), (held.is_none(), held));
    }
}

#[test]
fn a_bad_key_is_refused_and_a_label_still_being_written_matches_nothing() {
    for key in ["", "UPPER", "two words", "a_b", &"x".repeat(41)] {
        let label = serde_json::json!({"key":key, "name":"Name","on":true,"action":"label","ask":"About a trip"});
        assert!(serde_json::from_value::<Config>(serde_json::json!({"labels":[label]})).is_err());
    }
    let label = serde_json::json!({"key":"trip","name":"Name","on":true,"action":"skipInbox","ask":"  ","when":[{"field":"subject","contains":" "}]});
    let config: Config = serde_json::from_value(serde_json::json!({"labels":[label]})).unwrap();
    let unfinished = config.labels.iter().find(|label| label.key == "trip").unwrap();
    assert!(!unfinished.can_skip_inbox());
    let decision =
        decide(&config, &mail(Signals::default()), &stranger(), saw(Who::Customer, What::Inquiry));
    assert_eq!(decision.labels, ["kunder"]);
}

#[test]
fn a_description_nobody_has_asked_about_keeps_mail_in_the_inbox_until_it_is_answered() {
    let mut config = Config::archive_preview();
    config.labels.push(
        serde_json::from_value(serde_json::json!(
            {"key":"project","name":"Project","on":true,"action":"label","ask":"About the project"}
        ))
        .unwrap(),
    );
    let evidence = |answer: Option<f64>| Evidence {
        mail: mail(BULK),
        facts: stranger(),
        model: config.model,
        seen: saw(Who::Stranger, What::Newsletter),
        answers: answer.map(|p| ("About the project".to_owned(), p)).into_iter().collect(),
    };
    let decided = |answer| sortera::domain::decide(&config, &evidence(answer));
    assert_eq!((decided(None).skips_inbox, decided(None).held), (false, Some(Held::Unproven)));
    assert_eq!(decided(None).labels, ["nyhetsbrev"]);
    assert_eq!(decided(Some(0.9)).labels, ["nyhetsbrev", "project"]);
    assert!(!decided(Some(0.9)).skips_inbox);
    assert!(decided(Some(0.1)).skips_inbox);
}

#[test]
fn a_rule_that_starts_with_an_at_sign_matches_that_domain_and_nothing_longer() {
    let config: Config = serde_json::from_value(serde_json::json!({"labels":[
        {"key":"project","name":"Project","on":true,"action":"label",
         "when":[{"field":"from","contains":"@Example.se"}]}
    ]}))
    .unwrap();
    let labels = |name: &str, address: &str| {
        let mail = Mail {
            from_name: name.into(),
            from_address: address.into(),
            ..mail(Signals::default())
        };
        decide(&config, &mail, &stranger(), saw(Who::Stranger, What::Conversation)).labels
    };
    assert_eq!(labels("Anna", "anna@example.se"), ["project"]);
    assert_eq!(labels("Anna", "anna@mail.example.se"), ["project"]);
    for other in ["anna@example.se.evil.test", "anna@notexample.se", "example.se@evil.test"] {
        assert!(labels("Anna", other).is_empty(), "{other}");
        assert!(labels(other, other).is_empty(), "a header with only the address {other}");
    }
    assert!(labels("anna@example.se", "anna@evil.test").is_empty(), "a name posing as an address");
}

#[test]
fn a_rule_that_is_a_whole_address_matches_that_address_and_no_other() {
    let config: Config = serde_json::from_value(serde_json::json!({"labels":[
        {"key":"project","name":"Project","on":true,"action":"label",
         "when":[{"field":"from","contains":" Anna@Example.se "}]}
    ]}))
    .unwrap();
    let labels = |name: &str, address: &str| {
        let mail = Mail {
            from_name: name.into(),
            from_address: address.into(),
            ..mail(Signals::default())
        };
        decide(&config, &mail, &stranger(), saw(Who::Stranger, What::Conversation)).labels
    };
    assert_eq!(labels("Anna", "anna@example.se"), ["project"]);
    for other in ["joanna@example.se", "anna@example.se.evil.test", "anna@mail.example.se"] {
        assert!(labels("Anna", other).is_empty(), "{other}");
    }
    assert!(labels("anna@example.se", "anna@evil.test").is_empty(), "a name posing as the address");
}
