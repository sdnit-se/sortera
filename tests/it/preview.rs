use serde_json::{Value, json};
use sortera::clef::ClefError;
use sortera::domain::{Config, Held, Model};
use sortera::gmail::GmailError;
use sortera::work::{Failure, Options, Previewed, preview, read};

use crate::fake::{Fake, answers, fixtures, mailbox, own};

async fn run(fake: &Fake, config: &Config) -> Result<Vec<Previewed>, Failure> {
    let url = fake.clone().serve().await;
    preview(&mailbox(&url), config, fake.fixtures.len()).await.map(|(mails, _)| mails)
}

fn only(id: &str) -> Fake {
    Fake::new(fixtures("first").into_iter().filter(|fixture| fixture.id == id).collect())
}

fn find<'a>(mails: &'a [Previewed], id: &str) -> &'a Previewed {
    mails.iter().find(|mail| mail.id == id).unwrap()
}

#[tokio::test]
async fn a_preview_decides_every_mail_reads_no_body_and_changes_nothing_in_gmail() {
    let all = ["first", "second", "fresh", "classes", "attention", "notices", "people"]
        .into_iter()
        .flat_map(fixtures)
        .collect();
    let fake = Fake::new(all);
    let mails = run(&fake, &Config::default()).await.unwrap();
    let labels: Vec<_> = mails.iter().map(|mail| mail.decision.labels.first().cloned()).collect();
    let expected: Vec<_> = fake.fixtures.iter().map(|fixture| fixture.expect.clone()).collect();
    assert_eq!(labels, expected);
    let calls = fake.calls.lock().unwrap();
    let sent = calls
        .iter()
        .filter(|call| call.search.as_deref().is_some_and(|q| q.starts_with("in:sent to:")))
        .count();
    assert!(sent > 0);
    assert!(mails.iter().all(|mail| !mail.decision.skips_inbox));
    assert_eq!(calls.len(), 2 + fake.fixtures.len() + sent);
    assert!(calls.iter().all(|call| call.method == "GET"));
    assert!(calls.iter().all(|call| matches!(call.format.as_deref(), None | Some("metadata"))));
}

#[tokio::test]
async fn a_newsletter_leaves_the_inbox_but_never_one_from_a_customer() {
    let mails = run(&Fake::new(fixtures("first")), &Config::archive_preview()).await.unwrap();
    assert!(find(&mails, "n1").decision.skips_inbox);
    let from_customer = &find(&mails, "n6").decision;
    assert_eq!(from_customer.labels, ["nyhetsbrev"]);
    assert!(!from_customer.skips_inbox);
    assert_eq!(from_customer.held, Some(Held::Known));
    assert_eq!(find(&mails, "a8").decision.held, Some(Held::Known));
}

#[tokio::test]
async fn mail_the_reader_must_see_now_or_from_the_own_domain_never_leaves_the_inbox() {
    let fake = Fake::new(fixtures("attention"));
    let mails = run(&fake, &Config::archive_preview()).await.unwrap();
    for (fixture, mail) in fake.fixtures.iter().zip(&mails) {
        let decision = &mail.decision;
        let moved = decision.skips_inbox;
        assert_eq!(moved, !fixture.stays && fixture.expect.is_some(), "{}", fixture.id);
        let held = match (fixture.stays, own(fixture)) {
            (_, _) if fixture.expect.is_none() => Some(Held::Asked),
            (true, true) => Some(Held::Internal),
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
    assert_eq!(mails[0].decision.labels.first().map(String::as_str), Some("moten"));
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
    assert_eq!(mails[0].decision.labels.first().map(String::as_str), Some("kunder"));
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
        assert_eq!(decision.labels.first().map(String::as_str), Some("ekonomi"), "{id}");
        assert!(!decision.skips_inbox, "{id}");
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
        assert!(!mails[index].decision.skips_inbox);
    }
    assert!(!mails[archived].in_inbox);
}

#[tokio::test]
async fn an_automatic_mail_with_a_reply_subject_is_not_a_reply() {
    let fake = Fake::new(fixtures("classes"));
    let mails = run(&fake, &Config::archive_preview()).await.unwrap();
    assert!(find(&mails, "r01").decision.skips_inbox);
    assert!(find(&mails, "r12").decision.skips_inbox);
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
        assert_eq!(mail.decision.labels.first(), fixture.expect.as_ref(), "{}", fixture.id);
        assert_eq!(mail.decision.held, Some(Held::Known), "{}", fixture.id);
    }
    let stranger = mails.iter().find(|mail| mail.id == "s03").unwrap();
    assert!(stranger.decision.skips_inbox);
}

#[test]
fn every_reason_a_log_may_hold_is_a_fixed_code_and_a_plain_sentence() {
    use ClefError::{AllowanceUsedUp, RateLimited, Refused, Unreachable, Unreadable};
    let gmail = |status| Failure::Gmail(GmailError { op: "get", status });
    let model = [AllowanceUsedUp, RateLimited, Refused(400), Unreachable, Unreadable];
    let failures = [gmail(Some(403)), gmail(None), Failure::Crm, Failure::Slow].into_iter();
    for failure in failures.chain(model.into_iter().map(Failure::Clef)) {
        let reason = failure.reason();
        let (code, sentence) = reason.split_once(": ").unwrap();
        assert!(code.chars().all(|c| c.is_ascii_lowercase() || "._".contains(c)), "{reason}");
        assert!(sentence.len() <= 120, "{reason}");
        assert!(
            sentence.chars().all(|c| c.is_ascii_alphanumeric() || " .,'".contains(c)),
            "{reason}"
        );
    }
}

#[tokio::test]
async fn gmail_asking_us_to_slow_down_is_waited_out_and_the_mail_is_still_read() {
    let fake = only("k5");
    fake.slow_down.store(2, std::sync::atomic::Ordering::SeqCst);
    let mails = run(&fake, &Config::default()).await.unwrap();
    assert_eq!(mails.len(), 1);
    let gets = fake.calls.lock().unwrap().iter().filter(|call| call.format.is_some()).count();
    assert_eq!(gets, 3);
}

fn copies(id: &str, count: usize) -> Vec<crate::fake::Fixture> {
    let one = fixtures("first").into_iter().find(|fixture| fixture.id == id).unwrap();
    (0..count)
        .map(|n| crate::fake::Fixture {
            id: format!("{id}-{n}"),
            subject: format!("{} {n}", one.subject),
            ..one.clone()
        })
        .collect()
}

#[tokio::test]
async fn gmail_requests_keep_their_distance_on_every_attempt() {
    let fake = Fake::new(copies("k2", 6));
    fake.slow_down.store(6, std::sync::atomic::Ordering::SeqCst);
    let url = fake.clone().serve().await;
    let mut mailbox = mailbox(&url);
    mailbox.gmail.pace.gap = std::time::Duration::from_millis(20);
    let started = std::time::Instant::now();
    let (mails, unread) = preview(&mailbox, &Config::default(), 6).await.unwrap();
    assert_eq!((mails.len(), unread), (6, 0));
    let calls = fake.calls.lock().unwrap().len() as u32;
    assert!(calls >= 14);
    assert!(started.elapsed() >= mailbox.gmail.pace.gap * (calls - 1));
}

#[tokio::test]
async fn one_sender_is_looked_up_in_sent_mail_once_however_many_mails_arrive_together() {
    let mut news = copies("n2", 16);
    news.iter_mut().for_each(|fixture| fixture.headers.clear());
    let fake = Fake::new(news);
    let mails = run(&fake, &Config::archive_preview()).await.unwrap();
    assert!(mails.iter().all(|mail| mail.decision.skips_inbox));
    let calls = fake.calls.lock().unwrap();
    let sent = |call: &&crate::fake::Call| {
        call.search.as_deref().is_some_and(|q| q.starts_with("in:sent to:"))
    };
    assert_eq!(calls.iter().filter(sent).count(), 1);
}

#[tokio::test]
async fn five_failures_in_a_row_stop_new_work_but_keep_every_mail_already_answered() {
    for failing in [0..5, 1..6] {
        let mut fake = Fake::new(copies("k2", 16));
        let usual = fake.script.clone();
        let refused: Vec<String> =
            fake.fixtures[failing].iter().map(|fixture| fixture.subject.clone()).collect();
        fake.script = std::sync::Arc::new(move |asked| {
            let subject = asked["state"]["subject"].as_str().unwrap_or_default();
            if refused.iter().any(|it| it == subject) {
                (400, json!({ "success": false }))
            } else {
                usual(asked)
            }
        });
        let url = fake.clone().serve().await;
        let (mails, unread) = preview(&mailbox(&url), &Config::default(), 16).await.unwrap();
        assert_eq!((mails.len(), unread), (11, 5));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_preview_that_runs_out_of_time_returns_what_it_has_and_never_an_empty_list() {
    let mut fake = Fake::new(copies("k2", 60));
    let usual = fake.script.clone();
    fake.script = std::sync::Arc::new(move |asked| {
        std::thread::sleep(std::time::Duration::from_millis(30));
        usual(asked)
    });
    let url = fake.clone().serve().await;
    let mut mailbox = mailbox(&url);
    mailbox.gmail.pace.patience = std::time::Duration::from_millis(250);
    let started = std::time::Instant::now();
    match preview(&mailbox, &Config::default(), 60).await {
        Ok((mails, unread)) => {
            assert!(!mails.is_empty() && unread > 0, "{} read, {unread} left", mails.len());
            assert_eq!(mails.len() + unread, 60);
        }
        Err(failure) => assert_eq!(failure, Failure::Slow),
    }
    assert!(started.elapsed() < std::time::Duration::from_millis(1500));
}

#[tokio::test]
async fn a_wait_longer_than_we_can_afford_is_not_started() {
    use axum::http::{StatusCode, header::RETRY_AFTER};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let later = || async { (StatusCode::TOO_MANY_REQUESTS, [(RETRY_AFTER, "120")]) };
    let router = axum::Router::new().route("/", axum::routing::get(later));
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let http = reqwest::Client::new();
    let started = std::time::Instant::now();
    let pace = sortera::pace::Pace::default();
    let answer =
        sortera::pace::send(pace, None, || http.get(&url), |status, _| status == 429).await;
    assert_eq!(answer, Err(sortera::pace::Stopped::Status(429, String::new())));
    assert!(started.elapsed() < std::time::Duration::from_secs(1));
}

#[tokio::test]
async fn a_preview_that_decides_nothing_in_time_fails_instead_of_showing_an_empty_list() {
    let fake = Fake::new(copies("k2", 3));
    let url = fake.clone().serve().await;
    let mut mailbox = mailbox(&url);
    mailbox.gmail.pace.patience = std::time::Duration::ZERO;
    let failure = preview(&mailbox, &Config::default(), 3).await.unwrap_err();
    assert_eq!(failure, Failure::Slow);
}

#[tokio::test]
async fn a_rate_limit_gmail_never_lifts_is_reported_as_too_many_requests_not_as_a_refusal() {
    let fake = only("k5");
    fake.slow_down.store(100, std::sync::atomic::Ordering::SeqCst);
    let failure = run(&fake, &Config::default()).await.unwrap_err();
    assert_eq!(failure, Failure::Gmail(GmailError { op: "get", status: Some(429) }));
}

fn streaming() -> Options {
    serde_json::from_value(json!({"stream":true})).unwrap()
}

#[tokio::test]
async fn the_stream_keeps_later_answers_when_a_get_or_a_decision_hangs() {
    use std::time::Duration;
    for delayed_get in [true, false] {
        let mut mail = copies("k2", 3);
        if !delayed_get {
            mail[1].subject = "Wait for the deadline".into();
        }
        let mut fake = Fake::new(mail);
        if delayed_get {
            fake.delay = Some("k2-1".into());
        }
        let mut mailbox = mailbox(&fake.serve().await);
        mailbox.gmail.pace.patience = Duration::from_millis(400);
        let config = Config::default();
        let options = streaming();
        let task = read(&mailbox, &config, 3, &options);
        let bound = if delayed_get { 350 } else { 800 };
        let (mails, unread) =
            tokio::time::timeout(Duration::from_millis(bound), task).await.unwrap().unwrap();
        assert_eq!(unread, 1);
        assert_eq!(mails.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["k2-0", "k2-2"]);
    }
}

#[tokio::test]
async fn a_stream_with_no_answer_by_the_deadline_fails_even_after_listing_mail() {
    let mut mail = copies("k2", 1);
    mail[0].subject = "Wait for the deadline".into();
    let mut mailbox = mailbox(&Fake::new(mail).serve().await);
    mailbox.gmail.pace.patience = std::time::Duration::from_millis(250);
    let error = read(&mailbox, &Config::default(), 1, &streaming()).await.unwrap_err();
    assert_eq!(error, Failure::Slow);
}

#[tokio::test]
async fn the_stream_paces_retries_and_reports_a_persistent_quota_limit_as_429() {
    let fake = only("k5");
    fake.slow_down.store(10, std::sync::atomic::Ordering::SeqCst);
    let mut mailbox = mailbox(&fake.clone().serve().await);
    mailbox.gmail.pace.gap = std::time::Duration::from_millis(25);
    let started = std::time::Instant::now();
    let error = read(&mailbox, &Config::default(), 1, &streaming()).await.unwrap_err();
    assert_eq!(error, Failure::Gmail(GmailError { op: "get", status: Some(429) }));
    assert_eq!(fake.calls.lock().unwrap().len(), 5);
    assert!(started.elapsed() >= mailbox.gmail.pace.gap * 4);
}

#[tokio::test]
async fn the_stream_shares_one_sent_search_and_keeps_finished_mail_after_five_failures() {
    let mut news = copies("n2", 16);
    for mail in &mut news {
        mail.headers.clear();
    }
    let refused: Vec<_> = news[1..6].iter().map(|mail| mail.subject.clone()).collect();
    let fake = Fake::new(news).script(move |asked| {
        if refused.iter().any(|subject| asked["state"]["subject"] == *subject) {
            (400, json!({}))
        } else {
            (200, answers(asked, "vendor", "newsletter", [0.02; 3]))
        }
    });
    let mailbox = mailbox(&fake.clone().serve().await);
    let config = Config::archive_preview();
    let (mails, unread) = read(&mailbox, &config, 16, &streaming()).await.unwrap();
    assert_eq!((mails.len(), unread), (11, 5));
    assert_eq!(mails[0].id, "n2-0");
    assert_eq!(mails[1].id, "n2-6");
    assert_eq!(mails[10].id, "n2-15");
    let calls = fake.calls.lock().unwrap();
    let searches = calls.iter().filter(|call| {
        call.search.as_deref().is_some_and(|query| query.starts_with("in:sent to:"))
    });
    assert_eq!(searches.count(), 1);
}
