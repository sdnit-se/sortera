use sortera::domain::{
    Action, Config, Facts, Held, Mail, Model, Outcome, Rule, Seen, Sender, Signals, ToMe, What,
    Who, decide, settle,
};

fn mail(signals: Signals) -> Mail {
    Mail {
        id: "m".into(),
        thread_id: "t".into(),
        from_name: "Avsändare".into(),
        from_address: "avsandare@example.se".into(),
        to_me: ToMe::Direct,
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
    decide(&Config::default(), &mail(Signals::default()), &stranger(), saw(who, what)).label
}

fn outcome(
    signals: Signals,
    facts: &Facts,
    seen: Seen,
    reply: bool,
) -> (Option<Action>, Option<Held>) {
    let mail = Mail { is_reply: reply, ..mail(signals) };
    let decision = decide(&Config::archive_preview(), &mail, facts, seen);
    (decision.action, decision.held)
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
        (Who::Colleague, What::Newsletter, Some("nyhetsbrev")),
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
    let label = |config: &Config, seen| decide(config, &plain, &stranger(), seen).label;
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
        [Sender::Customer, Sender::Prospect, Sender::Candidate, Sender::Partner, Sender::Colleague]
    {
        let facts = Facts { sender, company: None };
        let seen =
            Seen { who: settle(&mail(BULK), &facts).who.unwrap_or(Who::Vendor), ..newsletter };
        let expected = (Some(Action::Label), Some(Held::Known));
        assert_eq!(outcome(BULK, &facts, seen, false), expected, "{sender:?}");
    }
    assert_eq!(
        outcome(BULK, &stranger(), newsletter, true),
        (Some(Action::Label), Some(Held::Reply))
    );
    assert_eq!(
        outcome(BULK, &stranger(), saw(Who::Stranger, What::Pitch), false),
        (Some(Action::Label), None)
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
        decide(&config, &plain, &stranger(), seen).label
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
        assert_eq!(decision.label.as_deref(), Some("ekonomi"), "{who:?}");
        assert_eq!(decision.action, Some(Action::Label));
    }
    let perhaps_money = Seen { money: 0.3, ..saw(Who::Service, What::Notification) };
    let decision = decide(&config, &automatic, &stranger(), perhaps_money);
    assert_eq!(decision.label.as_deref(), Some("aviseringar"));
    assert_eq!((decision.action, decision.held), (Some(Action::Label), Some(Held::Money)));
    let not_money = Seen { money: 0.29, ..perhaps_money };
    assert_eq!(decide(&config, &automatic, &stranger(), not_money).action, Some(Action::SkipInbox));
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
    assert_eq!(decide(&config, &plain, &stranger(), customer).label, None);
    let mut config = Config::default();
    config
        .rules
        .insert(0, Rule { who: Some(Who::Customer), what: None, label: Some("uppdrag".into()) });
    assert_eq!(decide(&config, &plain, &stranger(), customer).label.as_deref(), Some("uppdrag"));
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
    for signals in [
        Signals { from_own_domain: true, ..BULK },
        Signals { automated: true, from_own_domain: true, ..BULK },
    ] {
        let own = mail(signals);
        let who = settle(&own, &stranger()).who.unwrap();
        for (what, label) in [(What::Newsletter, "nyhetsbrev"), (What::Notification, "aviseringar")]
        {
            let decision = decide(&Config::archive_preview(), &own, &stranger(), saw(who, what));
            assert_eq!(decision.label.as_deref(), Some(label), "{who:?} {what:?}");
            assert_eq!(
                (decision.action, decision.held),
                (Some(Action::Label), Some(Held::Internal))
            );
        }
    }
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
