use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Output, Stdio};
use std::sync::Arc;

use serde_json::{Value, json};

use crate::fake::{Fake, ME, answers, fixtures};

fn start(url: &str, command: &str, input: Value) -> std::process::Child {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_sortera"));
    cmd.env_clear().arg(command);
    if command == "review" || input.get("accessToken").is_some() {
        cmd.env("GMAIL_API_URL", format!("{url}/gmail"));
    }
    if command == "review" || input["ask"] == true {
        cmd.env("CLOUDFLARE_API_URL", format!("{url}/clef"))
            .env("CLOUDFLARE_ACCOUNT_ID", "account")
            .env("CLOUDFLARE_API_TOKEN", "fake");
    }
    let mut child =
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    write!(child.stdin.take().unwrap(), "{input}").unwrap();
    child
}

async fn invoke(url: &str, command: &'static str, input: Value) -> Output {
    let url = url.to_owned();
    tokio::task::spawn_blocking(move || start(&url, command, input).wait_with_output().unwrap())
        .await
        .unwrap()
}

async fn run(url: &str, command: &'static str, input: Value) -> Value {
    let result = invoke(url, command, input).await;
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    serde_json::from_slice(&result.stdout).unwrap()
}

fn news() -> crate::fake::Fixture {
    fixtures("first").into_iter().find(|f| f.id == "n1").unwrap()
}

#[tokio::test]
async fn review_checks_the_account_and_only_decides_new_inbox_arrivals_with_the_readers_settings() {
    let mut archived = news();
    archived.id = "archived".to_owned();
    archived.labels = Some(vec![]);
    let fake = Fake::new(vec![news(), archived]);
    let url = fake.clone().serve().await;
    let mut input = json!({"account":"another@example.test","accessToken":"fake"});
    let other = invoke(&url, "review", input.clone()).await;
    assert!(!other.status.success());
    assert!(other.stdout.is_empty());
    assert_eq!(fake.calls.lock().unwrap().len(), 1);
    input["account"] = json!(ME);
    let data = run(&url, "review", input.clone()).await;
    let row = &data["mails"][0];
    assert_eq!(row["labels"], json!(["nyhetsbrev"]));
    assert_eq!(row["why"]["by"], json!({"nyhetsbrev":"kind"}));
    assert_eq!(row["date"], "2026-12-09T13:02:00Z");
    assert_eq!(row["skipsInbox"], false);
    assert_eq!(row["held"], Value::Null);
    assert_eq!(
        data["labels"].as_array().unwrap().iter().filter(|l| l["canSkipInbox"] == true).count(),
        2
    );
    input["since"] = json!("10");
    input["config"] = json!({"labels":[
        {"key":"project","name":"Project","on":true,"action":"skipInbox","when":[{"field":"from","contains":"@ITKANALEN.SE"}]},
        {"key":"moten","name":"Meetings","on":true,"action":"skipInbox","when":[{"field":"subject","contains":"december"}]},
        {"key":"kunder","name":"Customers","on":true,"action":"skipInbox","when":[{"field":"subject","contains":"december"}]}
    ]});
    let arrived = run(&url, "review", input.clone()).await;
    assert_eq!(arrived["historyId"], "20");
    assert_eq!(
        arrived["mails"],
        json!([{
            "id": "n1",
            "labels": ["moten", "project"],
            "skipsInbox": true,
            "held": null,
            "why": { "who": "vendor", "what": "newsletter", "by": { "moten": "rule", "project": "rule" } },
            "facts": { "sender": "unknown" }
        }])
    );
    input["since"] = json!("2");
    let expired = invoke(&url, "review", input).await;
    assert!(!expired.status.success());
    assert!(expired.stdout.is_empty());
}

#[tokio::test]
async fn replay_uses_rules_and_only_asks_about_missing_descriptions() {
    let mut mail = news();
    mail.to = Some(format!("{ME}, Team <group@example.test>"));
    mail.cc = Some("Desk <desk@example.test>, Reports <reports@example.test>".into());
    let fake = Fake::new(vec![mail]).script(|body| {
        if body["questions"].get("what").is_some() {
            return (200, answers(body, "vendor", "newsletter", [0.02; 3]));
        }
        (200, json!({"result":{"answers":{"label0":{"noul":0.5}},"usage":{"input_tokens":10}}}))
    });
    let url = fake.clone().serve().await;
    let mut config = json!({"labels":[
        {"key":"news-1","name":"Reports","on":true,"action":"skipInbox","ask":"Reporting",
         "when":[{"field":"subject","contains":"  "},{"field":"to","contains":" REPORTS@ "}]},
        {"key":"nyhetsbrev","name":"News","on":true,"action":"skipInbox"},
        {"key":"group","name":"Group","on":true,"action":"skipInbox","when":[{"field":"to","contains":"group@"}]},
        {"key":"trip","name":"Trip","on":false,"action":"label","ask":"Travel"}
    ]});
    let review =
        run(&url, "review", json!({"account":ME,"accessToken":"fake","config":config})).await;
    let row = &review["mails"][0];
    assert_eq!(row["labels"], json!(["nyhetsbrev", "news-1", "group"]));
    assert_eq!(row["why"]["by"], json!({"nyhetsbrev":"kind","news-1":"rule","group":"rule"}));
    assert_eq!(row["skipsInbox"], true);
    assert_eq!(
        review["labels"][8],
        json!({"key":"news-1","name":"Reports","on":true,"action":"skipInbox","own":true,"description":"Reporting","canSkipInbox":true})
    );
    assert_eq!(review["unasked"], json!([]));
    let mails = json!([row["evidence"]]);
    let offline = run(&url, "decide", json!({"config":config,"mails":mails})).await;
    assert_eq!(review, offline);
    config["labels"][2]["action"] = json!("label");
    let stay = run(&url, "decide", json!({"config":config,"mails":mails})).await;
    assert_eq!(stay["mails"][0]["skipsInbox"], false);
    assert_eq!(stay["mails"][0]["held"], Value::Null);
    config["labels"][2]["action"] = json!("skipInbox");
    config["labels"][0]["when"] = json!([]);
    let pending = run(&url, "decide", json!({"config":config,"mails":mails})).await;
    assert_eq!(pending["unasked"], json!(["news-1"]));
    assert_eq!(pending["mails"][0]["labels"], json!(["nyhetsbrev", "group"]));
    assert_eq!(fake.asked.lock().unwrap().len(), 1);
    let answered = run(&url, "decide", json!({"config":config,"mails":mails,"ask":true})).await;
    assert_eq!(answered["labels"][8]["canSkipInbox"], false);
    assert_eq!(answered["unasked"], json!([]));
    assert_eq!(answered["mails"][0]["why"]["by"]["news-1"], "ask");
    assert_eq!(answered["mails"][0]["held"], "unproven");
    assert_eq!(answered["mails"][0]["skipsInbox"], false);
    let updated = json!([answered["mails"][0]["evidence"]]);
    assert_eq!(
        run(&url, "decide", json!({"config":config,"mails":updated,"ask":true})).await,
        answered
    );
    config["labels"][0]["ask"] = json!("A different question");
    let changed = run(&url, "decide", json!({"config":config,"mails":updated})).await;
    assert_eq!(changed["unasked"], json!(["news-1"]));
    let asked = fake.asked.lock().unwrap();
    assert_eq!(asked.len(), 2);
    assert_eq!(asked[1]["questions"].as_object().unwrap().len(), 1);
    assert_eq!(asked[1]["questions"]["label0"]["criteria"]["true"], "Reporting");
}

#[tokio::test]
async fn review_preserves_both_positive_and_negative_answers_and_the_sent_mail_hold() {
    let written = fixtures("people").into_iter().find(|f| f.written).unwrap();
    let fake = Fake::new(vec![written]).script(|body| {
        if body["questions"].get("what").is_some() {
            return (200, answers(body, "vendor", "newsletter", [0.02; 3]));
        }
        (200, json!({"result":{"answers":{"label0":{"noul":0.8},"label1":{"noul":0.49}},"usage":{"input_tokens":10}}}))
    });
    let url = fake.clone().serve().await;
    let mut config = json!({"labels":[
        {"key":"nyhetsbrev","name":"News","on":false,"action":"skipInbox"},
        {"key":"project","name":"Project","on":true,"action":"skipInbox","ask":"Launch news"},
        {"key":"party","name":"Party","on":true,"action":"skipInbox","ask":"Launch party"}
    ]});
    let review =
        run(&url, "review", json!({"account":ME,"accessToken":"fake","config":config})).await;
    assert_eq!(review["mails"][0]["labels"], json!(["project"]));
    assert_eq!(review["mails"][0]["skipsInbox"], false);
    assert_eq!(review["mails"][0]["held"], "unproven");
    assert_eq!(review["unasked"], json!([]));
    let mails = json!([review["mails"][0]["evidence"]]);
    assert_eq!(run(&url, "decide", json!({"config":config,"mails":mails})).await, review);
    config["labels"][0]["on"] = json!(true);
    config["labels"][1]["on"] = json!(false);
    let replay = run(&url, "decide", json!({"config":config,"mails":mails,"ask":true})).await;
    assert_eq!(replay["mails"][0]["labels"], json!(["nyhetsbrev"]));
    assert_eq!(replay["mails"][0]["skipsInbox"], false);
    assert_eq!(replay["mails"][0]["held"], "known");
    assert_eq!(fake.asked.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn review_can_show_a_small_first_batch() {
    let fake = Fake::new(fixtures("first"));
    let url = fake.serve().await;
    let mut input = json!({"account":ME,"accessToken":"fake"});
    for limit in [0, 201] {
        input["limit"] = json!(limit);
        assert!(!invoke(&url, "review", input.clone()).await.status.success());
    }
    input["limit"] = json!(1);
    let first = run(&url, "review", input).await;
    assert_eq!(first["mails"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn a_display_name_written_as_an_address_is_never_taken_for_the_address() {
    let mail = crate::fake::Fixture {
        from: r#""pilot@project.example" <other@project.example>"#.into(),
        to: Some(format!(
            r#""Last, First" <first@team.example>, list@old.example (Team \(West), late@after.example, {ME}"#
        )),
        cc: Some(r#""cc@posing.example" <real@copy.example>"#.into()),
        ..news()
    };
    let from =
        |id: &str, from: &str| crate::fake::Fixture { id: id.into(), from: from.into(), ..news() };
    let others = [
        from("empty-angle", r#""pilot@project.example" <>"#),
        from("old-style", "sender@old.example (Name, pilot@project.example)"),
        from("angle-comment", "Person <sender@old.example (pilot@project.example)>"),
    ];
    let url = Fake::new([vec![mail], others.to_vec()].concat()).serve().await;
    let rule = |key: &str, field: &str, text: &str| json!({"key":key,"name":key,"on":true,"action":"label","when":[{"field":field,"contains":text}]});
    let config = json!({"labels":[
        rule("pilot", "from", "pilot@project.example"),
        rule("other", "from", "other@project.example"),
        rule("posing", "to", "@posing.example"),
        rule("copy", "to", "@copy.example"),
        rule("team", "to", "first@team.example"),
        rule("late", "to", "late@after.example"),
    ]});
    let input = json!({"account":ME,"accessToken":"fake","config":config});
    let review = run(&url, "review", input).await;
    let mails = review["mails"].as_array().unwrap();
    let row = |id: &str| mails.iter().find(|mail| mail["id"] == id).unwrap();
    let own = |id: &str| -> Vec<&str> {
        let labels = row(id)["labels"].as_array().unwrap().iter().filter_map(|key| key.as_str());
        let own = ["pilot", "other", "posing", "copy", "team", "late"];
        labels.filter(|key| own.contains(key)).collect()
    };
    assert_eq!(row("n1")["fromAddress"], "other@project.example");
    assert_eq!(row("n1")["fromName"], "pilot@project.example");
    assert_eq!(own("n1"), ["other", "copy", "team", "late"]);
    assert_eq!(row("empty-angle")["fromAddress"], "");
    assert_eq!(row("empty-angle")["fromName"], "pilot@project.example");
    assert!(own("empty-angle").is_empty());
    for id in ["old-style", "angle-comment"] {
        assert_eq!(row(id)["fromAddress"], "sender@old.example", "{id}");
        assert!(own(id).is_empty(), "{id}");
    }
}

#[tokio::test]
async fn a_mail_without_a_readable_sender_gets_its_labels_and_stays_in_the_inbox() {
    let base = fixtures("people").into_iter().find(|f| f.written).unwrap();
    let subject = base.subject.clone();
    let senders = [r#""pilot@project.example" <>"#, r#"Pilot <"first last"@example.com>"#];
    let mails = senders.iter().enumerate().map(|(index, from)| crate::fake::Fixture {
        id: format!("unknown-{index}"),
        from: (*from).into(),
        written: false,
        ..base.clone()
    });
    let fake = Fake::new(mails.collect())
        .script(|body| (200, answers(body, "vendor", "newsletter", [0.02; 3])));
    let url = fake.clone().serve().await;
    let config = json!({"labels":[
        {"key":"nyhetsbrev","name":"News","on":true,"action":"skipInbox"},
        {"key":"rule","name":"Rule","on":true,"action":"skipInbox",
         "when":[{"field":"subject","contains":subject}]}
    ]});
    let input = json!({"account":ME,"accessToken":"fake","config":config});
    let review = run(&url, "review", input).await;
    for mail in review["mails"].as_array().unwrap() {
        assert_eq!(mail["fromAddress"], "");
        assert_eq!(mail["labels"], json!(["nyhetsbrev", "rule"]));
        assert_eq!((&mail["skipsInbox"], &mail["held"]), (&json!(false), &json!("unproven")));
    }
    assert_eq!(review["mails"].as_array().unwrap().len(), 2);
    let looked_up = |call: &crate::fake::Call| {
        call.search.as_deref().is_some_and(|query| query.starts_with("in:sent to:"))
    };
    assert!(
        !fake.calls.lock().unwrap().iter().any(looked_up),
        "no sent-mail lookup without a sender"
    );
}

fn refuse(_: &Value) -> (u16, Value) {
    (400, json!({ "success": false }))
}

#[tokio::test]
async fn a_preview_leaves_out_a_mail_it_cannot_read_or_get_answered_and_says_how_many() {
    let mut fake = Fake::new(fixtures("first"));
    fake.gone = vec!["vanished".to_owned()];
    let (usual, unanswered) = (fake.script.clone(), fake.fixtures[1].clone());
    let subject = unanswered.subject.clone();
    fake.script = Arc::new(move |asked| {
        if asked["state"]["subject"] == subject.as_str() { refuse(asked) } else { usual(asked) }
    });
    let url = fake.clone().serve().await;
    let input = json!({"account": ME, "accessToken": "fake", "limit": 200});
    let result = invoke(&url, "review", input).await;
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    let data: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(data["unread"], 2);
    let ids: Vec<_> = data["mails"].as_array().unwrap().iter().map(|mail| &mail["id"]).collect();
    assert_eq!(ids.len(), fake.fixtures.len() - 1);
    assert!(!ids.contains(&&json!("vanished")) && !ids.contains(&&json!(unanswered.id)));
    let log = String::from_utf8_lossy(&result.stderr);
    assert!(log.contains("gmail.refused: Gmail answered 404 to get."), "{log}");
    assert!(log.contains("model.refused: The model answered 400."), "{log}");
    assert!(!log.contains(&unanswered.subject));
}

#[tokio::test]
async fn a_preview_where_nothing_can_be_answered_stops_after_five_mails_and_names_the_cause() {
    let customer = fixtures("first").into_iter().find(|f| f.id == "k2").unwrap();
    let customers =
        (0..60).map(|n| crate::fake::Fixture { id: format!("k{n}"), ..customer.clone() }).collect();
    let fake = Fake::new(customers).script(refuse);
    let url = fake.clone().serve().await;
    let result = invoke(&url, "review", json!({"account": ME, "accessToken": "fake"})).await;
    assert!(!result.status.success());
    assert!(result.stdout.is_empty());
    let log = String::from_utf8_lossy(&result.stderr);
    let last: Value = serde_json::from_str(log.lines().last().unwrap()).unwrap();
    assert_eq!(last["fields"]["reason"], "model.refused: The model answered 400.");
    assert!(fake.asked.lock().unwrap().len() < 30);
}

#[tokio::test]
async fn new_arrivals_are_all_decided_or_the_run_fails_and_nothing_is_passed_over() {
    let customer = fixtures("first").into_iter().find(|f| f.id == "k2").unwrap();
    let unanswered = crate::fake::Fixture { id: "archived".to_owned(), ..customer };
    let subject = unanswered.subject.clone();
    let mut fake = Fake::new(vec![news(), unanswered]);
    let usual = fake.script.clone();
    fake.script = Arc::new(move |asked| {
        if asked["state"]["subject"] == subject.as_str() { refuse(asked) } else { usual(asked) }
    });
    let url = fake.clone().serve().await;
    let input = json!({"account": ME, "accessToken": "fake", "since": "10"});
    let result = invoke(&url, "review", input).await;
    assert!(!result.status.success());
    assert!(result.stdout.is_empty());
}

#[tokio::test]
async fn stream_shows_the_first_decision_before_the_slow_last_mail_and_counts_missing_mail() {
    let mut fake = Fake::new(vec![news(), crate::fake::Fixture { id: "slow".into(), ..news() }]);
    fake.delay = Some("slow".into());
    fake.gone = vec!["gone".into()];
    let url = fake.clone().serve().await;
    tokio::task::spawn_blocking(move || {
        let mut child =
            start(&url, "review", json!({"account":ME,"accessToken":"fake","stream":true}));
        let mut lines = BufReader::new(child.stdout.take().unwrap())
            .lines()
            .map(|line| serde_json::from_str::<Value>(&line.unwrap()).unwrap());
        assert!(lines.next().unwrap()["labels"].is_array());
        assert_eq!(lines.next().unwrap(), json!({"ids":["n1","slow","gone"]}));
        assert_eq!(lines.next().unwrap()["mail"]["id"], "n1");
        assert_eq!(fake.asked.lock().unwrap().len(), 1);
        assert_eq!(lines.next().unwrap()["mail"]["id"], "slow");
        assert_eq!(lines.next().unwrap(), json!({"unasked":[],"unread":1}));
        assert!(lines.next().is_none());
        assert!(child.wait().unwrap().success());
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn known_mail_reuses_only_complete_answers_for_this_model_and_asks_new_descriptions() {
    let written = fixtures("people").into_iter().find(|f| f.written).unwrap();
    let id = written.id.clone();
    let fake = Fake::new(vec![written]).script(|body| {
        if body["questions"].get("what").is_some() {
            return (200, answers(body, "vendor", "newsletter", [0.02; 3]));
        }
        (200, json!({"result":{"answers":{"label0":{"noul":0.8}},"usage":{"input_tokens":10}}}))
    });
    let url = fake.clone().serve().await;
    let mut input = json!({"account":ME,"accessToken":"fake"});
    let first = run(&url, "review", input.clone()).await;
    let e = &first["mails"][0]["evidence"];
    assert_eq!(e["facts"]["sender"], "correspondent");
    let known = json!({"model":e["model"],"answers":e["answers"],"seen":e["seen"],"wrote":e["facts"]["sender"]=="correspondent"});
    input["known"] = json!({id.clone():known});
    fake.asked.lock().unwrap().clear();
    fake.calls.lock().unwrap().clear();
    assert_eq!(run(&url, "review", input.clone()).await, first);
    assert!(fake.asked.lock().unwrap().is_empty());
    assert_eq!(fake.calls.lock().unwrap().len(), 4);
    for invalid in [json!({"model":"clef-flash"}), json!({"wrote":null})] {
        let mut changed = input.clone();
        changed["known"][&id].as_object_mut().unwrap().extend(invalid.as_object().unwrap().clone());
        assert_eq!(run(&url, "review", changed).await, first);
        assert_eq!(fake.asked.lock().unwrap().pop().unwrap()["model"], "clef");
    }
    input["config"] = json!({"labels":[{"key":"project","name":"Project","on":true,"action":"label","ask":"Launch"}]});
    let changed = run(&url, "review", input).await;
    assert_eq!(changed["mails"][0]["evidence"]["answers"]["Launch"], 0.8);
    let asked = fake.asked.lock().unwrap();
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0]["questions"]["label0"]["criteria"]["true"], "Launch");
}

#[tokio::test]
async fn five_failures_end_the_stream_and_the_count_includes_unattempted_mail() {
    let mut fake = Fake::new(vec![news()]);
    fake.gone = (0..23).map(|i| i.to_string()).collect();
    let url = fake.serve().await;
    let result =
        invoke(&url, "review", json!({"account":ME,"accessToken":"fake","stream":true})).await;
    assert!(result.status.success());
    let lines = String::from_utf8(result.stdout).unwrap();
    assert_eq!(lines.lines().count(), 4);
    assert_eq!(
        serde_json::from_str::<Value>(lines.lines().last().unwrap()).unwrap(),
        json!({"unasked":[],"unread":23})
    );
}

#[tokio::test]
async fn a_fresh_star_and_header_fact_win_over_known_answers() {
    let url = Fake::new(vec![news()]).serve().await;
    let mut input = json!({"account":ME,"accessToken":"fake"});
    let review = run(&url, "review", input.clone()).await;
    let e = &review["mails"][0]["evidence"];
    input["known"] =
        json!({"n1":{"model":e["model"],"answers":e["answers"],"seen":e["seen"],"wrote":false}});
    let mut mail = news();
    mail.labels = Some(vec!["INBOX".into(), "STARRED".into()]);
    mail.headers.insert("Auto-Submitted".into(), "auto-generated".into());
    let fake = Fake::new(vec![mail]);
    let url = fake.clone().serve().await;
    let result = run(&url, "review", input).await;
    assert_eq!(result["mails"][0]["held"], "starred");
    assert_eq!(result["mails"][0]["why"]["who"], "service");
    assert!(fake.asked.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_remembered_yes_keeps_its_own_mail_and_the_senders_other_mail_is_looked_up_once() {
    let source = fixtures("people").into_iter().find(|f| f.written).unwrap();
    let mail = |id: &str| crate::fake::Fixture { id: id.into(), written: false, ..source.clone() };
    let fake = Fake::new(vec![mail("yes"), mail("no"), mail("new")])
        .script(|body| (200, answers(body, "vendor", "newsletter", [0.02; 3])));
    let url = fake.clone().serve().await;
    let input = json!({"account":ME,"accessToken":"fake","limit":1});
    let review = run(&url, "review", input).await;
    let seen = &review["mails"][0]["evidence"]["seen"];
    let answer = |wrote: bool| json!({"model":"clef","seen":seen,"answers":{},"wrote":wrote});
    let input = json!({"account":ME,"accessToken":"fake","stream":true,"known":{"yes":answer(true),"no":answer(false)}});
    fake.calls.lock().unwrap().clear();
    let output = invoke(&url, "review", input).await;
    assert!(output.status.success());
    let lines = String::from_utf8(output.stdout).unwrap();
    let rows: Vec<Value> =
        lines.lines().skip(2).take(3).map(|line| serde_json::from_str(line).unwrap()).collect();
    let held: Vec<_> = rows.iter().map(|row| &row["mail"]["held"]).collect();
    assert_eq!(held, [&json!("known"), &Value::Null, &Value::Null]);
    assert_eq!(fake.calls.lock().unwrap().len(), 7);
}

#[tokio::test]
async fn a_failed_stream_prints_no_success_summary() {
    let fake = Fake::new(vec![news()]).script(refuse);
    let url = fake.serve().await;
    let input = json!({"account":ME,"accessToken":"fake","stream":true});
    let result = invoke(&url, "review", input).await;
    assert_eq!(result.status.code(), Some(1));
    let out = String::from_utf8(result.stdout).unwrap();
    assert_eq!(out.lines().count(), 2);
    assert!(!out.contains("unread"));
    assert!(String::from_utf8_lossy(&result.stderr).contains("model.refused"));
}

#[tokio::test]
#[ignore = "exercises the full minute and real request timeouts of the command"]
async fn the_stream_retries_a_stalled_request_every_twenty_seconds_and_finishes_at_one_minute() {
    use std::time::{Duration, Instant};
    let stalled = crate::fake::Fixture {
        id: "waiting".into(),
        subject: "Wait for the deadline".into(),
        ..news()
    };
    let later = crate::fake::Fixture { id: "later".into(), ..news() };
    let partial = Fake::new(vec![news(), stalled.clone(), later]);
    let empty = Fake::new(vec![stalled]);
    let first = partial.clone().serve().await;
    let second = empty.clone().serve().await;
    let input = json!({"account":ME,"accessToken":"fake","stream":true});
    let started = Instant::now();
    let (kept, failed) = tokio::time::timeout(Duration::from_secs(65), async {
        tokio::join!(invoke(&first, "review", input.clone()), invoke(&second, "review", input))
    })
    .await
    .unwrap();
    assert!(started.elapsed() >= Duration::from_secs(60));
    assert!(kept.status.success());
    let rows: Vec<Value> = String::from_utf8(kept.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(rows.len(), 5);
    assert_eq!(rows[2]["mail"]["id"], "n1");
    assert_eq!(rows[3]["mail"]["id"], "later");
    assert_eq!(rows[4], json!({"unasked":[],"unread":1}));
    assert_eq!(failed.status.code(), Some(1));
    assert_eq!(String::from_utf8(failed.stdout).unwrap().lines().count(), 2);
    assert!(String::from_utf8_lossy(&failed.stderr).contains("read.slow"));
    assert_eq!(empty.asked.lock().unwrap().len(), 3);
}

#[tokio::test]
async fn a_refresh_rechecks_negative_and_unchecked_senders_before_moving_mail() {
    let source = fixtures("people").into_iter().find(|f| f.written).unwrap();
    let make = |id: &str, written: bool, starred: bool| crate::fake::Fixture {
        id: id.into(),
        written,
        labels: Some(if starred {
            vec!["INBOX".into(), "STARRED".into()]
        } else {
            vec!["INBOX".into()]
        }),
        headers: Default::default(),
        ..source.clone()
    };
    let server = |mail| {
        Fake::new(mail).script(|body| (200, answers(body, "vendor", "newsletter", [0.02; 3])))
    };
    let searches = |fake: &Fake| {
        fake.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|call| call.search.as_deref().is_some_and(|q| q.starts_with("in:sent to:")))
            .count()
    };
    for (starred, new_mail) in [(false, false), (false, true), (true, false)] {
        let first = server(vec![make("earlier", starred, starred)]);
        let mut input = json!({"account":ME,"accessToken":"fake","config":{"labels":[
            {"key":"nyhetsbrev","name":"News","on":true,"action":"skipInbox"}
        ]}});
        let original = run(&first.clone().serve().await, "review", input.clone()).await;
        assert_eq!(original["mails"][0]["skipsInbox"], !starred);
        assert_eq!(searches(&first), usize::from(!starred));
        let evidence = &original["mails"][0]["evidence"];
        let mut answer = json!({"model":evidence["model"],"seen":evidence["seen"],"answers":{}});
        if !starred {
            answer["wrote"] = json!(false);
        }
        input["known"] = json!({"earlier":answer});
        input["stream"] = json!(true);
        let mut mails = vec![make("earlier", true, false)];
        if new_mail {
            mails.push(make("later", true, false));
        }
        let second = server(mails);
        let result = invoke(&second.clone().serve().await, "review", input).await;
        assert!(result.status.success());
        let output = String::from_utf8(result.stdout).unwrap();
        let rows: Vec<Value> = output
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).unwrap().get("mail").cloned())
            .collect();
        assert_eq!(rows.len(), second.fixtures.len());
        assert_eq!(searches(&second), 1);
        assert_eq!(second.asked.lock().unwrap().len(), usize::from(new_mail));
        for row in rows {
            assert_eq!(row["skipsInbox"], false);
            assert_eq!(row["held"], "known");
        }
    }
}

#[tokio::test]
async fn deciding_for_a_write_looks_in_sent_mail_again_and_keeps_mail_written_to_since() {
    let mut news = fixtures("first").into_iter().find(|f| f.id == "n2").unwrap();
    news.headers.clear();
    let url = Fake::new(vec![news.clone()]).serve().await;
    let leaves = json!({"key":"nyhetsbrev","name":"Newsletters","on":true,"action":"skipInbox"});
    let config = json!({ "labels": [leaves] });
    let read = json!({"account": ME, "accessToken": "fake", "config": config});
    let read = run(&url, "review", read).await;
    assert_eq!(read["mails"][0]["skipsInbox"], true);
    let mails = json!([read["mails"][0]["evidence"]]);

    news.written = true;
    let since = Fake::new(vec![news]);
    let url = since.clone().serve().await;
    let offline = run(&url, "decide", json!({"config": config, "mails": mails})).await;
    assert_eq!(offline["mails"][0]["skipsInbox"], true);
    assert!(since.calls.lock().unwrap().is_empty());

    let write = json!({"config": config, "mails": mails, "account": ME, "accessToken": "fake"});
    let decided = run(&url, "decide", write.clone()).await;
    assert_eq!(decided["mails"][0]["skipsInbox"], false);
    assert_eq!(decided["mails"][0]["held"], "known");
    assert_eq!(since.calls.lock().unwrap().len(), 2);

    let mut other = write;
    other["account"] = json!("another@example.test");
    assert!(!invoke(&url, "decide", other).await.status.success());
}

#[tokio::test]
async fn sender_facts_handed_in_label_the_mail_and_keep_it_in_the_inbox_without_asking_who() {
    let mut news = fixtures("first").into_iter().find(|f| f.id == "n2").unwrap();
    news.headers.clear();
    let sender = news.from.split('<').nth(1).unwrap().trim_end_matches('>').to_lowercase();
    let fake = Fake::new(vec![news]);
    let url = fake.clone().serve().await;
    let leaves = json!({"key":"nyhetsbrev","name":"Newsletters","on":true,"action":"skipInbox"});
    let mut input = json!({"account": ME, "accessToken": "fake", "config": {"labels": [leaves]}});
    let stranger = run(&url, "review", input.clone()).await;
    assert_eq!(stranger["mails"][0]["skipsInbox"], true);

    input["facts"] = json!({ sender: { "sender": "customer" }, "other@example.test": { "sender": "candidate" } });
    let known = run(&url, "review", input).await;
    let mail = &known["mails"][0];
    assert_eq!(mail["evidence"]["facts"]["sender"], "customer");
    assert_eq!(mail["skipsInbox"], false);
    assert_eq!(mail["held"], "known");
    assert_eq!(mail["why"]["who"], "customer");
    let asked = fake.asked.lock().unwrap();
    assert!(asked.last().unwrap()["questions"].get("who").is_none());
}

#[tokio::test]
async fn deciding_for_a_write_uses_what_is_known_about_the_sender_now() {
    let mut news = fixtures("first").into_iter().find(|f| f.id == "n2").unwrap();
    news.headers.clear();
    let sender = news.from.split('<').nth(1).unwrap().trim_end_matches('>').to_lowercase();
    let url = Fake::new(vec![news]).serve().await;
    let leaves = json!({"key":"nyhetsbrev","name":"Newsletters","on":true,"action":"skipInbox"});
    let config = json!({ "labels": [leaves] });
    let read = json!({"account": ME, "accessToken": "fake", "config": config});
    let stranger = run(&url, "review", read.clone()).await["mails"][0]["evidence"].clone();
    let decide =
        |mails: Value, facts: Value| json!({"config": config, "mails": mails, "facts": facts});

    let since = decide(json!([stranger]), json!({ sender.clone(): { "sender": "contact" } }));
    let held = run(&url, "decide", since).await;
    assert_eq!(held["mails"][0]["skipsInbox"], false);
    assert_eq!(held["mails"][0]["held"], "known");
    assert_eq!(held["mails"][0]["evidence"]["facts"]["sender"], "contact");

    let mut known = read.clone();
    known["facts"] = json!({ sender.clone(): { "sender": "customer" } });
    let customer = run(&url, "review", known).await["mails"][0]["evidence"].clone();
    let kept = run(&url, "decide", decide(json!([customer]), json!({}))).await;
    assert_eq!(kept["mails"][0]["evidence"]["facts"]["sender"], "customer");
    assert_eq!(kept["mails"][0]["skipsInbox"], false);
}

#[tokio::test]
async fn an_answer_from_before_the_sender_was_known_is_not_reused() {
    let mut news = fixtures("first").into_iter().find(|f| f.id == "n2").unwrap();
    news.headers.clear();
    let sender = news.from.split('<').nth(1).unwrap().trim_end_matches('>').to_lowercase();
    let fake = Fake::new(vec![news]);
    let url = fake.clone().serve().await;
    let mut input = json!({"account": ME, "accessToken": "fake"});
    let first = run(&url, "review", input.clone()).await;
    let e = &first["mails"][0]["evidence"];
    let id = first["mails"][0]["id"].as_str().unwrap();
    input["known"] = json!({ id: {"model": e["model"], "answers": e["answers"], "seen": e["seen"], "wrote": false} });
    run(&url, "review", input.clone()).await;
    assert_eq!(fake.asked.lock().unwrap().len(), 1);
    input["facts"] = json!({ sender: { "sender": "partner" } });
    run(&url, "review", input).await;
    assert_eq!(fake.asked.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn send_as_aliases_count_as_direct_and_own_domain_without_trusting_public_or_pending_aliases()
{
    let base = || crate::fake::Fixture {
        id: String::new(),
        expect: None,
        from: "Customer <elias@acuminor.com>".into(),
        subject: "Infra overview".into(),
        text: "Short update".into(),
        to: None,
        cc: None,
        headers: Default::default(),
        labels: Some(vec!["INBOX".into()]),
        crm: None,
        stays: false,
        written: false,
    };
    let direct_alias = crate::fake::Fixture {
        id: "alias-to".into(),
        to: Some("erik.lund@sdnit.se".into()),
        ..base()
    };
    let cc_alias = crate::fake::Fixture {
        id: "alias-cc".into(),
        to: Some("other@acuminor.com".into()),
        cc: Some("erik.lund@sdnit.se".into()),
        ..base()
    };
    let from_alias_domain = crate::fake::Fixture {
        id: "colleague-alias".into(),
        from: "Colleague <anna@sdnit.se>".into(),
        to: Some(ME.into()),
        ..base()
    };
    let from_gmail = crate::fake::Fixture {
        id: "stranger-gmail".into(),
        from: "Stranger <pitch@gmail.com>".into(),
        to: Some("erik.personal@gmail.com".into()),
        ..base()
    };
    let to_pending = crate::fake::Fixture {
        id: "pending-to".into(),
        to: Some("erik@pending.example".into()),
        ..base()
    };
    let to_missing_status = crate::fake::Fixture {
        id: "missing-status".into(),
        to: Some("erik@unverified.example".into()),
        ..base()
    };
    let to_non_alias = crate::fake::Fixture {
        id: "non-alias".into(),
        to: Some("desk@shared.example".into()),
        ..base()
    };
    let from_uk_hotmail = crate::fake::Fixture {
        id: "hotmail-uk".into(),
        from: "Stranger <other@hotmail.co.uk>".into(),
        to: Some("erik@hotmail.co.uk".into()),
        ..base()
    };
    let to_group_in_send_as = crate::fake::Fixture {
        id: "group-alias".into(),
        to: Some("hello@sdnit.se".into()),
        headers: [("List-Id".into(), "\"Team\" <hello.\n sdnit.se>".into())].into(),
        ..base()
    };
    let mut fake = Fake::new(vec![
        direct_alias,
        cc_alias,
        from_alias_domain,
        from_gmail,
        to_pending,
        to_missing_status,
        to_non_alias,
        from_uk_hotmail,
        to_group_in_send_as,
    ]);
    fake.aliases = Some(vec![
        json!({"sendAsEmail": ME, "isPrimary": true, "isDefault": true}),
        json!({"sendAsEmail": "erik.lund@sdnit.se", "verificationStatus": "accepted"}),
        json!({"sendAsEmail": "erik.personal@gmail.com", "verificationStatus": "accepted"}),
        json!({"sendAsEmail": "erik@hotmail.co.uk", "verificationStatus": "accepted"}),
        json!({"sendAsEmail": "erik@pending.example", "isDefault": true, "verificationStatus": "pending"}),
        json!({"sendAsEmail": "erik@unverified.example"}),
        json!({"sendAsEmail": "desk@shared.example", "treatAsAlias": false, "verificationStatus": "accepted"}),
        json!({"sendAsEmail": "bad@extra@domain.example", "verificationStatus": "accepted"}),
        json!({"sendAsEmail": "hello@sdnit.se", "verificationStatus": "accepted"}),
    ]);
    let url = fake.serve().await;
    let out = run(&url, "review", json!({"account": ME, "accessToken": "fake"})).await;
    let mail = |id: &str| {
        out["mails"].as_array().unwrap().iter().find(|m| m["id"] == id).unwrap()["evidence"]["mail"]
            .clone()
    };
    assert_eq!(mail("alias-to")["to_me"], "direct");
    assert_eq!(mail("alias-cc")["to_me"], "cc");
    assert_eq!(mail("colleague-alias")["signals"]["from_own_domain"], true);
    assert_eq!(mail("stranger-gmail")["to_me"], "direct");
    assert_eq!(mail("stranger-gmail")["signals"]["from_own_domain"], false);
    assert_eq!(mail("hotmail-uk")["to_me"], "direct");
    assert_eq!(mail("hotmail-uk")["signals"]["from_own_domain"], false);
    assert_eq!(mail("pending-to")["to_me"], "list");
    assert_eq!(mail("missing-status")["to_me"], "list");
    assert_eq!(mail("non-alias")["to_me"], "list");
    assert_eq!(mail("group-alias")["to_me"], "list");
}

#[tokio::test]
async fn group_relayed_mail_on_own_domain_is_not_treated_as_a_colleague() {
    let pitch_via_group = crate::fake::Fixture {
        id: "via-pitch".into(),
        expect: Some("saljmail".into()),
        from: r#""sales via hello" <hello@shebang.se>"#.into(),
        to: Some("hello@shebang.se".into()),
        cc: None,
        subject: "Alpha Edge IT Services UK".into(),
        text: "We offer outsourcing services".into(),
        headers: [
            ("List-Id".into(), "<hello.shebang.se>".into()),
            ("X-Original-Sender".into(), "sales@alphaedge.example".into()),
        ]
        .into(),
        labels: Some(vec!["INBOX".into()]),
        crm: None,
        stays: false,
        written: false,
    };
    let colleague_on_group = crate::fake::Fixture {
        id: "colleague-on-group".into(),
        expect: None,
        from: "Daniel <daniel@shebang.se>".into(),
        to: Some("hello@shebang.se, daniel@shebang.se".into()),
        cc: None,
        subject: "Internal note on hello".into(),
        text: "I took care of this".into(),
        headers: [("List-Id".into(), "\"daniel.shebang.se\" <hello.shebang.se>".into())].into(),
        labels: Some(vec!["INBOX".into()]),
        crm: None,
        stays: false,
        written: false,
    };
    let self_unsub = crate::fake::Fixture {
        id: "self-unsub".into(),
        expect: None,
        from: "Daniel <daniel@shebang.se>".into(),
        to: Some("daniel@shebang.se".into()),
        cc: None,
        subject: "Draft reminder".into(),
        text: "Note to self".into(),
        headers: [("List-Unsubscribe".into(), "<mailto:unsub@shebang.se>".into())].into(),
        labels: Some(vec!["INBOX".into()]),
        crm: None,
        stays: false,
        written: false,
    };
    let direct_with_orig = crate::fake::Fixture {
        id: "direct-orig".into(),
        expect: None,
        from: "Daniel <daniel@shebang.se>".into(),
        to: Some(ME.into()),
        cc: None,
        subject: "Direct note".into(),
        text: "Sent via another header".into(),
        headers: [("X-Original-Sender".into(), "alias@other.example".into())].into(),
        labels: Some(vec!["INBOX".into()]),
        crm: None,
        stays: false,
        written: false,
    };
    let internal_rewritten = crate::fake::Fixture {
        id: "internal-via-group".into(),
        expect: None,
        from: r#""Anna via hello" <hello@shebang.se>"#.into(),
        to: Some("hello@shebang.se".into()),
        cc: None,
        subject: "Update from alias domain".into(),
        text: "Internal summary for everyone".into(),
        headers: [
            ("List-Id".into(), "<hello.shebang.se>".into()),
            ("X-Original-Sender".into(), "anna@sdnit.se".into()),
        ]
        .into(),
        labels: Some(vec!["INBOX".into()]),
        crm: None,
        stays: false,
        written: false,
    };
    let mut fake = Fake::new(vec![
        pitch_via_group,
        colleague_on_group,
        self_unsub,
        direct_with_orig,
        internal_rewritten,
    ]);
    fake.aliases = Some(vec![
        json!({"sendAsEmail": ME, "isPrimary": true, "isDefault": true}),
        json!({"sendAsEmail": "erik.lund@sdnit.se", "verificationStatus": "accepted"}),
    ]);
    let url = fake.clone().serve().await;
    let stale_colleague = json!({
        "via-pitch": {
            "model": "clef",
            "answers": {},
            "wrote": false,
            "seen": {
                "who": "colleague", "p_who": 1.0,
                "what": "pitch", "p_what": 0.95,
                "needs_me": 0.1, "now": 0.02, "money": 0.02, "recruiting": 0.02, "many": 0.1
            }
        }
    });
    let out = run(
        &url,
        "review",
        json!({"account": ME, "accessToken": "fake", "known": stale_colleague}),
    )
    .await;
    let row = |id: &str| out["mails"].as_array().unwrap().iter().find(|m| m["id"] == id).unwrap();
    assert_eq!(row("via-pitch")["evidence"]["mail"]["signals"]["from_own_domain"], false);
    assert_eq!(row("via-pitch")["labels"], json!(["saljmail"]));
    assert_ne!(row("via-pitch")["why"]["who"], json!("colleague"));
    for internal in ["colleague-on-group", "self-unsub", "direct-orig", "internal-via-group"] {
        assert_eq!(
            row(internal)["evidence"]["mail"]["signals"]["from_own_domain"],
            true,
            "{internal}"
        );
        assert_eq!(row(internal)["why"]["who"], json!("colleague"), "{internal}");
        assert_eq!(row(internal)["skipsInbox"], false, "{internal}");
    }
    let org_subdomain =
        sortera::defaults::Identity::from_addresses("erik@live.sdnit.se".into(), []);
    assert!(org_subdomain.own_domain("colleague@live.sdnit.se"));
    for public in [
        "erik@fastmail.org",
        "erik@fastmail.com.au",
        "erik@fastmail.us",
        "erik@fastmail.im",
        "erik@fastmail.to",
    ] {
        let id = sortera::defaults::Identity::from_addresses(ME.into(), [public.into()]);
        assert!(id.owns(public), "{public}");
        let stranger = format!("stranger@{}", public.split('@').nth(1).unwrap());
        assert!(!id.own_domain(&stranger), "{stranger}");
    }
}

#[tokio::test]
async fn send_as_failure_falls_back_cleanly_to_primary_address() {
    let mut fake = Fake::new(vec![news()]);
    fake.send_as_error = true;
    let url = fake.serve().await;
    let out = run(&url, "review", json!({"account": ME, "accessToken": "fake"})).await;
    assert_eq!(out["mails"][0]["labels"], json!(["nyhetsbrev"]));
}
