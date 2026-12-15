use serde_json::{Value, json};
use sortera::clef::ClefError;
use sortera::domain::{Action, Config, Held, Model};
use sortera::work::{Failure, Previewed, preview};

use crate::fake::{Fake, answers, fixtures, mailbox, own};

async fn run(fake: &Fake, config: &Config) -> Result<Vec<Previewed>, Failure> {
    let url = fake.clone().serve().await;
    preview(&mailbox(&url), config, fake.fixtures.len()).await
}

fn only(id: &str) -> Fake {
    Fake::new(fixtures("first").into_iter().filter(|fixture| fixture.id == id).collect())
}

fn find<'a>(mails: &'a [Previewed], id: &str) -> &'a Previewed {
    mails.iter().find(|mail| mail.decision.message_id == id).unwrap()
}

#[tokio::test]
async fn a_preview_decides_every_mail_reads_no_body_and_changes_nothing_in_gmail() {
    let all = ["first", "second", "fresh", "classes", "attention", "notices", "people"]
        .into_iter()
        .flat_map(fixtures)
        .collect();
    let fake = Fake::new(all);
    let mails = run(&fake, &Config::default()).await.unwrap();
    let labels: Vec<_> = mails.iter().map(|mail| mail.decision.label.clone()).collect();
    let expected: Vec<_> = fake.fixtures.iter().map(|fixture| fixture.expect.clone()).collect();
    assert_eq!(labels, expected);
    let calls = fake.calls.lock().unwrap();
    let sent = calls
        .iter()
        .filter(|call| call.search.as_deref().is_some_and(|q| q.starts_with("in:sent to:")))
        .count();
    assert_eq!(sent, 0);
    assert!(mails.iter().all(|mail| !mail.decision.action.is_some_and(Action::moves)));
    assert_eq!(calls.len(), 2 + fake.fixtures.len() + sent);
    assert!(calls.iter().all(|call| call.method == "GET"));
    assert!(calls.iter().all(|call| matches!(call.format.as_deref(), None | Some("metadata"))));
}

#[tokio::test]
async fn a_newsletter_leaves_the_inbox_but_never_one_from_a_customer() {
    let mails = run(&Fake::new(fixtures("first")), &Config::archive_preview()).await.unwrap();
    assert_eq!(find(&mails, "n1").decision.action, Some(Action::SkipInbox));
    let from_customer = &find(&mails, "n6").decision;
    assert_eq!(from_customer.label.as_deref(), Some("nyhetsbrev"));
    assert_eq!(from_customer.action, Some(Action::Label));
    assert_eq!(from_customer.held, Some(Held::Known));
    assert_eq!(find(&mails, "a8").decision.held, Some(Held::Known));
}

#[tokio::test]
async fn mail_the_reader_must_see_now_or_from_the_own_domain_never_leaves_the_inbox() {
    let fake = Fake::new(fixtures("attention"));
    let mails = run(&fake, &Config::archive_preview()).await.unwrap();
    for (fixture, mail) in fake.fixtures.iter().zip(&mails) {
        let decision = &mail.decision;
        let moved = decision.action.is_some_and(Action::moves);
        assert_eq!(moved, !fixture.stays && fixture.expect.is_some(), "{}", fixture.id);
        let held = match (fixture.stays, own(fixture)) {
            (true, true) if decision.label.is_some() => Some(Held::Internal),
            (true, false) => Some(Held::Now),
            _ => None,
        };
        assert_eq!(decision.held, held, "{}", fixture.id);
    }
}

#[tokio::test]
async fn the_model_gets_headers_facts_and_the_snippet_and_is_not_asked_what_they_settle() {
    let fake = Fake::new(fixtures("first"));
    run(&fake, &Config::default()).await.unwrap();
    let asked = fake.asked.lock().unwrap();
    let about = |subject: &str| -> Value {
        asked
            .iter()
            .find(|body| body["state"]["subject"].as_str().unwrap().starts_with(subject))
            .unwrap()
            .clone()
    };
    for body in asked.iter() {
        let keys: Vec<&String> = body["state"].as_object().unwrap().keys().collect();
        assert_eq!(
            keys,
            [
                "from",
                "to_me",
                "recipients",
                "subject",
                "date",
                "is_reply",
                "headers_say",
                "gmail_category",
                "crm",
                "text"
            ]
        );
        assert!(body["state"]["text"].as_str().unwrap().chars().count() <= 200);
        assert_eq!(body["model"], "clef");
    }
    let customer = about("Fråga om tidrapporten");
    assert_eq!(customer["state"]["recipients"], 2);
    assert_eq!(
        customer["state"]["crm"],
        json!({ "sender": "customer", "company": "Nordkraft AB" })
    );
    assert!(customer["questions"].get("who").is_none());
    assert!(customer["questions"].get("what").is_some());
    let newsletter = about("Decembernytt");
    assert_eq!(newsletter["state"]["headers_say"]["list"], true);
    assert_eq!(newsletter["state"]["gmail_category"], "promotions");
    assert!(newsletter["questions"].get("who").is_some());
    let robot = about("Du har 3 nya aviseringar");
    assert!(robot["questions"].get("who").is_none());
    assert_eq!(about("Nytt uppdrag")["state"]["to_me"], "list");
    let partner = about("Tillgänglig från januari");
    let offered: Vec<&String> =
        partner["questions"]["who"]["criteria"].as_object().unwrap().keys().collect();
    assert_eq!(offered, ["candidate", "broker"]);
}

#[tokio::test]
async fn a_mailbox_can_choose_the_smaller_model() {
    let fake = only("k5");
    let config = Config { model: Model::ClefFlash, ..Config::default() };
    run(&fake, &config).await.unwrap();
    assert_eq!(fake.asked.lock().unwrap()[0]["model"], "clef-flash");
}

#[tokio::test]
async fn a_calendar_invite_is_a_meeting_without_asking_the_model() {
    let mut invite = fixtures("first").into_iter().find(|fixture| fixture.id == "m1").unwrap();
    invite.headers.insert("Content-Type".into(), "text/calendar; method=REQUEST".into());
    let fake = Fake::new(vec![invite]);
    let mails = run(&fake, &Config::default()).await.unwrap();
    assert_eq!(mails[0].decision.label.as_deref(), Some("moten"));
    assert_eq!(mails[0].tokens, 0);
    assert!(fake.asked.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_decision_holds_no_mail_content() {
    let fake = Fake::new(fixtures("first"));
    let mails = run(&fake, &Config::default()).await.unwrap();
    let stored =
        serde_json::to_string(&mails.iter().map(|mail| &mail.decision).collect::<Vec<_>>())
            .unwrap();
    for fixture in fake.fixtures.iter() {
        let opening: String = fixture.text.chars().take(40).collect();
        for content in [&fixture.subject, &fixture.from, &opening] {
            assert!(!stored.contains(content.as_str()), "{} leaks {content}", fixture.id);
        }
    }
}

#[tokio::test]
async fn a_gmail_answer_that_cannot_be_read_fails_without_quoting_the_mail() {
    let marker = "HEMLIGT-INNEHALL";
    let mut fake = only("k1");
    fake.broken = Some(json!({ "id": 7, "snippet": marker, "subject": marker }));
    let failure = run(&fake, &Config::default()).await.unwrap_err();
    assert!(matches!(failure, Failure::Gmail(_)));
    assert!(!format!("{failure:?}").contains(marker));
}

#[tokio::test]
async fn a_rate_limit_is_waited_out_and_the_mail_still_gets_its_answer() {
    let fake = only("k5").script({
        let calls = std::sync::atomic::AtomicUsize::new(0);
        move |asked| {
            if calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
                (429, json!({ "success": false, "errors": [{ "code": 3040, "message": "slow down" }] }))
            } else {
                (200, answers(asked, "customer", "conversation", [0.9, 0.02, 0.02]))
            }
        }
    });
    let mails = run(&fake, &Config::default()).await.unwrap();
    assert_eq!(mails[0].decision.label.as_deref(), Some("kunder"));
    assert_eq!(fake.asked.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn a_used_up_daily_allowance_stops_at_once_and_is_not_retried() {
    let fake = only("k5").script(|_| {
        (429, json!({ "success": false, "result": {}, "errors": [{ "code": 4006, "message": "used up" }] }))
    });
    let failure = run(&fake, &Config::default()).await.unwrap_err();
    assert_eq!(failure, Failure::Clef(ClefError::AllowanceUsedUp));
    assert_eq!(fake.asked.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn money_mail_from_a_customer_is_ekonomi_and_stays_in_the_inbox() {
    let fake = Fake::new(fixtures("classes"));
    let mails = run(&fake, &Config::default()).await.unwrap();
    for id in ["g01", "g02", "g07"] {
        let decision = &find(&mails, id).decision;
        assert_eq!(decision.label.as_deref(), Some("ekonomi"), "{id}");
        assert_eq!(decision.action, Some(Action::Label), "{id}");
    }
}

#[tokio::test]
async fn a_written_reply_is_never_offered_as_a_calendar_message() {
    let fake = Fake::new(fixtures("classes"));
    run(&fake, &Config::default()).await.unwrap();
    let asked = fake.asked.lock().unwrap();
    let offered = |subject: &str| -> Vec<String> {
        let body = asked.iter().find(|body| body["state"]["subject"] == subject).unwrap();
        body["questions"]["what"]["criteria"].as_object().unwrap().keys().cloned().collect()
    };
    assert!(!offered("Re: Tid för intervju").contains(&"meeting".to_owned()));
    assert!(!offered("Sv: Samtal nästa vecka").contains(&"meeting".to_owned()));
    assert!(offered("Din export är klar").contains(&"meeting".to_owned()));
}

#[tokio::test]
async fn gmail_thread_and_inbox_facts_outweigh_an_automated_sender() {
    let mut examples = fixtures("classes");
    let edit = |id: &str| examples.iter().position(|mail| mail.id == id).unwrap();
    let (reply, starred, archived) = (edit("r12"), edit("r01"), edit("r03"));
    examples[reply].headers.insert("In-Reply-To".into(), "<thread@example.test>".into());
    examples[starred].labels = Some(vec!["INBOX".into(), "STARRED".into()]);
    examples[archived].labels = Some(vec!["UNREAD".into()]);
    let mails = run(&Fake::new(examples), &Config::archive_preview()).await.unwrap();
    for (index, reason) in
        [(reply, Held::Reply), (starred, Held::Starred), (archived, Held::Outside)]
    {
        assert_eq!(mails[index].decision.held, Some(reason));
        assert_eq!(mails[index].decision.action, Some(Action::Label));
    }
    assert!(!mails[archived].in_inbox);
}

#[tokio::test]
async fn an_automatic_mail_with_a_reply_subject_is_not_a_reply() {
    let fake = Fake::new(fixtures("classes"));
    let mails = run(&fake, &Config::archive_preview()).await.unwrap();
    assert_eq!(find(&mails, "r01").decision.action, Some(Action::SkipInbox));
    assert_eq!(find(&mails, "r12").decision.action, Some(Action::SkipInbox));
    let asked = fake.asked.lock().unwrap();
    let state = |subject: &str| -> Value {
        asked.iter().find(|body| body["state"]["subject"] == subject).unwrap()["state"].clone()
    };
    assert_eq!(state("Re: [shebang/crm] Fix pipeline export (#482)")["is_reply"], false);
    assert_eq!(state("Re: Tid för intervju")["is_reply"], true);
}

#[tokio::test]
async fn a_known_customer_is_not_offered_inquiry_since_both_mean_kunder() {
    let fake = Fake::new(fixtures("classes"));
    run(&fake, &Config::default()).await.unwrap();
    let asked = fake.asked.lock().unwrap();
    let offered = |subject: &str| -> Vec<String> {
        let body = asked.iter().find(|body| body["state"]["subject"] == subject).unwrap();
        body["questions"]["what"]["criteria"].as_object().unwrap().keys().cloned().collect()
    };
    assert!(
        !offered("Avrop: två systemutvecklare enligt ramavtal 2025-14")
            .contains(&"inquiry".to_owned())
    );
    assert!(offered("Behöver förstärka med två testare").contains(&"inquiry".to_owned()));
}

#[tokio::test]
async fn mail_from_an_address_the_reader_wrote_to_never_leaves_the_inbox() {
    let fake = Fake::new(fixtures("people"));
    let mails = run(&fake, &Config::archive_preview()).await.unwrap();
    for (fixture, mail) in fake.fixtures.iter().zip(&mails).filter(|(it, _)| it.written) {
        assert_eq!(mail.decision.label, fixture.expect, "{}", fixture.id);
        assert_eq!(mail.decision.held, Some(Held::Known), "{}", fixture.id);
    }
    let stranger = mails.iter().find(|mail| mail.decision.message_id == "s03").unwrap();
    assert_eq!(stranger.decision.action, Some(Action::SkipInbox));
}

#[tokio::test]
async fn the_scope_review_is_bound_to_the_selected_account_before_reading_any_mail() {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let mut news = only("n1").fixtures.to_vec();
    let mut archived = news[0].clone();
    archived.id = "archived".to_owned();
    archived.labels = Some(vec![]);
    news.push(archived);
    let fake = Fake::new(news);
    let url = fake.clone().serve().await;
    let review = |account: &'static str, since: Option<&'static str>| {
        let url = url.clone();
        tokio::task::spawn_blocking(move || {
            let mut child = Command::new(env!("CARGO_BIN_EXE_sortera"))
                .env_clear()
                .arg("review")
                .env("GMAIL_API_URL", format!("{url}/gmail"))
                .env("CLOUDFLARE_API_URL", format!("{url}/clef"))
                .env("CLOUDFLARE_ACCOUNT_ID", "account")
                .env("CLOUDFLARE_API_TOKEN", "fake")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            let input = json!({ "account": account, "accessToken": "fake", "since": since });
            write!(child.stdin.take().unwrap(), "{input}").unwrap();
            child.wait_with_output().unwrap()
        })
    };
    let other = review("another@example.test", None).await.unwrap();
    assert!(!other.status.success());
    assert!(other.stdout.is_empty());
    assert_eq!(fake.calls.lock().unwrap().len(), 1);
    let own = review(crate::fake::ME, None).await.unwrap();
    assert!(own.status.success());
    let data: Value = serde_json::from_slice(&own.stdout).unwrap();
    assert_eq!(data["mails"][0]["label"], "nyhetsbrev");
    assert_eq!(data["mails"][0]["canArchive"], true);
    assert_eq!(
        data["labels"].as_array().unwrap().iter().filter(|l| l["canArchive"] == true).count(),
        2
    );
    let updates = review(crate::fake::ME, Some("10")).await.unwrap();
    assert!(updates.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&updates.stdout).unwrap(),
        json!({"historyId": "20", "mails": [{"id":"n1","label":"nyhetsbrev"}]}),
    );
    let expired = review(crate::fake::ME, Some("2")).await.unwrap();
    assert!(!expired.status.success());
    assert!(expired.stdout.is_empty());
}
