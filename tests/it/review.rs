use std::io::Write;
use std::process::{Command, Output, Stdio};
use std::sync::Arc;

use serde_json::{Value, json};

use crate::fake::{Fake, ME, answers, fixtures};

async fn invoke(url: &str, command: &'static str, input: Value) -> Output {
    let url = url.to_owned();
    tokio::task::spawn_blocking(move || {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_sortera"));
        cmd.env_clear().arg(command);
        if command == "review" {
            cmd.env("GMAIL_API_URL", format!("{url}/gmail"));
        }
        if command == "review" || input["ask"] == true {
            cmd.env("CLOUDFLARE_API_URL", format!("{url}/clef"))
                .env("CLOUDFLARE_ACCOUNT_ID", "account")
                .env("CLOUDFLARE_API_TOKEN", "fake");
        }
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        write!(child.stdin.take().unwrap(), "{input}").unwrap();
        child.wait_with_output().unwrap()
    })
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
    assert_eq!(
        run(&url, "review", input.clone()).await,
        json!({"historyId":"20","mails":[{"id":"n1","labels":["moten","project"],"skipsInbox":true}]})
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
        (0..12).map(|n| crate::fake::Fixture { id: format!("k{n}"), ..customer.clone() }).collect();
    let fake = Fake::new(customers).script(refuse);
    let url = fake.clone().serve().await;
    let result = invoke(&url, "review", json!({"account": ME, "accessToken": "fake"})).await;
    assert!(!result.status.success());
    assert!(result.stdout.is_empty());
    let log = String::from_utf8_lossy(&result.stderr);
    let last: Value = serde_json::from_str(log.lines().last().unwrap()).unwrap();
    assert_eq!(last["fields"]["reason"], "model.refused: The model answered 400.");
    assert!(fake.asked.lock().unwrap().len() < 10);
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
