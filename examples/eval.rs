#![allow(clippy::unwrap_used, clippy::expect_used, dead_code)]

#[path = "../tests/it/fake.rs"]
mod fake;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use axum::extract::{Path, State};
use axum::routing::post;
use axum::{Json, Router};
use serde_json::Value;
use sortera::clef::{CLOUDFLARE, Clef};
use sortera::domain::{Config, Model, Outcome};
use sortera::pace::Pace;
use sortera::work::{Mailbox, preview};

const CACHE: &str = "target/eval-answers.json";

#[derive(Clone)]
struct Upstream {
    http: reqwest::Client,
    account: String,
    token: String,
    cache: Arc<Mutex<BTreeMap<String, Value>>>,
    calls: Arc<Mutex<Vec<(u16, u128)>>>,
}

async fn forward(
    State(up): State<Upstream>,
    Path(rest): Path<String>,
    Json(asked): Json<Value>,
) -> (axum::http::StatusCode, Json<Value>) {
    let key = format!("{rest} {asked}");
    if let Some(hit) = up.cache.lock().unwrap().get(&key).cloned() {
        return (axum::http::StatusCode::OK, Json(hit));
    }
    let started = Instant::now();
    let response = up
        .http
        .post(format!("{CLOUDFLARE}/{rest}"))
        .bearer_auth(&up.token)
        .json(&asked)
        .send()
        .await
        .map_err(reqwest::Error::without_url)
        .unwrap();
    let status = response.status();
    let body: Value = response.json().await.unwrap_or(Value::Null);
    up.calls.lock().unwrap().push((status.as_u16(), started.elapsed().as_millis()));
    if status.is_success() {
        up.cache.lock().unwrap().insert(key, body.clone());
    }
    (status, Json(body))
}

fn secrets() -> (String, String) {
    let path = std::env::var("SORTERA_ENV").unwrap_or_default();
    let file = std::fs::read_to_string(path).unwrap_or_default();
    let read = |name: &str| {
        std::env::var(name).ok().unwrap_or_else(|| {
            file.lines()
                .find_map(|line| line.trim().strip_prefix(&format!("{name}=")))
                .expect("CLOUDFLARE_ACCOUNT_ID and CLOUDFLARE_API_TOKEN are needed")
                .trim_matches('"')
                .to_owned()
        })
    };
    (read("CLOUDFLARE_ACCOUNT_ID"), read("CLOUDFLARE_API_TOKEN"))
}

fn percentile(values: &[u128], share: f64) -> u128 {
    let mut sorted = values.to_vec();
    sorted.sort_unstable();
    sorted.get((sorted.len() as f64 * share) as usize).copied().unwrap_or(0)
}

async fn own(mailbox: &Mailbox, model: Model, fixtures: &[fake::Fixture]) {
    let labels = [
        ("project", "Our Project Juniper to replace the online store checkout and payment flow."),
        ("company", "Mail from or about the company Lumenraft AB."),
        ("topic", "Electric cargo bikes, including pedal-assisted freight trikes."),
        ("event", "The Harbor Loop conference in May 2027, including planning and travel."),
    ];
    let me = sortera::defaults::Identity::from_addresses(fake::ME.to_owned(), []);
    let mut scores = Vec::new();
    for fixture in fixtures {
        let mail = mailbox.gmail.mail(&fixture.id, &me, false).await.unwrap().unwrap();
        let answers =
            mailbox.clef.descriptions(model, &mail, &labels.map(|(_, text)| text)).await.unwrap();
        for ((key, _), score) in labels.iter().zip(answers) {
            let expected = fixture.expect.as_deref().unwrap_or("").split(',').any(|k| k == *key);
            scores.push((expected, score));
            println!("{} {key} {expected} {score:.3}", fixture.id);
        }
    }
    for floor in [0.4, 0.5, 0.6, 0.7, 0.75, 0.8, 0.85, 0.9] {
        let extra = scores.iter().filter(|(yes, p)| !yes && *p >= floor).count();
        let missed = scores.iter().filter(|(yes, p)| *yes && *p < floor).count();
        println!(
            "{} floor {floor}: {} right, {extra} extra, {missed} missed",
            model.name(),
            scores.len() - extra - missed
        );
    }
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let option = |name: &str| {
        args.iter().position(|arg| arg == name).and_then(|at| args.get(at + 1)).cloned()
    };
    let models: Vec<Model> =
        match option("--model").or_else(|| std::env::var("SORTERA_MODEL").ok()).as_deref() {
            Some("clef") => vec![Model::Clef],
            Some("clef-flash") => vec![Model::ClefFlash],
            _ => vec![Model::ClefFlash, Model::Clef],
        };
    let sets = option("--sets")
        .unwrap_or_else(|| "first,second,fresh,classes,attention,notices,people".to_owned());
    let (account, token) = secrets();
    let cache: BTreeMap<String, Value> = std::fs::read_to_string(CACHE)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    let up = Upstream {
        http: reqwest::Client::new(),
        account: account.clone(),
        token,
        cache: Arc::new(Mutex::new(if args.iter().any(|arg| arg == "--fresh-answers") {
            BTreeMap::new()
        } else {
            cache
        })),
        calls: Arc::default(),
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let proxy = format!("http://{}", listener.local_addr().unwrap());
    let router = Router::new().route("/{*rest}", post(forward)).with_state(up.clone());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });

    let defaults = Config::archive_preview();
    let movable: Vec<&str> = defaults
        .labels
        .iter()
        .filter(|label| label.action.moves())
        .map(|label| label.key.as_str())
        .collect();
    println!(
        "| Mails | Model | Count | Outcome right | Undecided | Left alone | Wrong label | Moved | Wrongly moved | Latency p50 / p95 | Tokens per mail | Cost per 1,000 | Calls |"
    );
    println!("|---|---|---|---|---|---|---|---|---|---|---|---|---|");
    let mut details = Vec::new();
    let mut failed = Vec::new();
    let mut dump = String::from(
        "set\tmodel\tid\texpect\tlabel\twho\tp_who\twhat\tp_what\tneeds_me\tnow\tmoney\trecruiting\theld\tmay_move\tmoved\tmany\n",
    );
    for set in sets.split(',') {
        for model in &models {
            let fixtures = fake::fixtures(set);
            let mut served = fake::Fake::new(fixtures.clone());
            served.bare = args.iter().any(|arg| arg == "--bare");
            let gmail_calls = served.calls.clone();
            let url = served.serve().await;
            let mut mailbox = fake::mailbox(&url);
            mailbox.clef = Clef {
                http: reqwest::Client::new(),
                base: proxy.clone(),
                account: account.clone(),
                token: "through-the-proxy".into(),
                pace: Pace::default(),
            };
            if set == "own" {
                own(&mailbox, *model, &fixtures).await;
                continue;
            }
            let config = Config { model: *model, ..Config::archive_preview() };
            let before = up.calls.lock().unwrap().len();
            let read = preview(&mailbox, &config, fixtures.len()).await;
            std::fs::write(CACHE, serde_json::to_string(&*up.cache.lock().unwrap()).unwrap())
                .unwrap();
            let (mails, unread) = read.expect("preview failed");
            assert_eq!(unread, 0, "a mail was left out, so scores would land on the wrong mail");
            let calls: Vec<(u16, u128)> = up.calls.lock().unwrap()[before..].to_vec();
            let mut right = 0;
            let mut unsure = 0;
            let mut alone = 0;
            let mut wrong = 0;
            let mut moved = 0;
            let mut may = 0;
            let mut wrongly = 0;
            let mut per_label: BTreeMap<String, (usize, usize)> = BTreeMap::new();
            let mut misses = Vec::new();
            let mut pairs: BTreeMap<(&str, &str), Vec<(&str, bool)>> = BTreeMap::new();
            for (fixture, mail) in fixtures.iter().zip(&mails) {
                let decision = &mail.decision;
                let label = decision.labels.first().map(String::as_str);
                let seen = mail.evidence.seen;
                let may_move =
                    fixture.expect.as_deref().is_some_and(|label| movable.contains(&label))
                        && fixture.crm.is_none()
                        && !fixture.stays
                        && !fixture.written
                        && !fixture.headers.contains_key("In-Reply-To");
                let did_move = decision.skips_inbox;
                pairs
                    .entry((&fixture.from, &fixture.subject))
                    .or_default()
                    .push((&fixture.id, did_move));
                let entry = per_label
                    .entry(fixture.expect.clone().unwrap_or_else(|| "(ingen)".into()))
                    .or_default();
                entry.1 += 1;
                may += usize::from(may_move);
                moved += usize::from(may_move && did_move);
                wrongly += usize::from(!may_move && did_move);
                alone += usize::from(decision.outcome == Outcome::Alone);
                if decision.outcome == Outcome::Undecided {
                    unsure += 1;
                } else if label == fixture.expect.as_deref() {
                    right += 1;
                    entry.0 += 1;
                } else {
                    wrong += 1;
                }
                if label != fixture.expect.as_deref()
                    || may_move != did_move
                    || decision.outcome == Outcome::Undecided
                {
                    misses.push(format!(
                        "  {}: {} → {} ({:?} {:.2}, {:?} {:.2}, needs {:.2}, now {:.2}, money {:.2}, recruiting {:.2}, many {:.2}, held {:?}{})",
                        fixture.id,
                        fixture.expect.as_deref().unwrap_or("-"),
                        label.unwrap_or("-"),
                        seen.who,
                        seen.p_who,
                        seen.what,
                        seen.p_what,
                        seen.needs_me,
                        seen.now,
                        seen.money,
                        seen.recruiting,
                        seen.many,
                        decision.held,
                        if may_move && !did_move { ", should move" } else { "" },
                    ));
                }
                dump.push_str(&format!(
                    "{set}\t{}\t{}\t{}\t{}\t{:?}\t{:.3}\t{:?}\t{:.3}\t{:.3}\t{:.3}\t{:.3}\t{:.3}\t{:?}\t{may_move}\t{did_move}\t{:.3}\n",
                    model.name(),
                    fixture.id,
                    fixture.expect.as_deref().unwrap_or("-"),
                    label.unwrap_or("-"),
                    seen.who,
                    seen.p_who,
                    seen.what,
                    seen.p_what,
                    seen.needs_me,
                    seen.now,
                    seen.money,
                    seen.recruiting,
                    decision.held,
                    seen.many,
                ));
            }
            let tokens =
                mails.iter().map(|mail| mail.tokens).sum::<u64>() as f64 / mails.len() as f64;
            let price = if *model == Model::Clef { 0.24 } else { 0.038 };
            let took: Vec<u128> =
                calls.iter().filter(|(status, _)| *status == 200).map(|call| call.1).collect();
            println!(
                "| {set} | {} | {} | {right} | {unsure} | {alone} | {wrong} | {moved} of {may} | {wrongly} | {} / {} ms | {tokens:.0} | ${:.3} | {} ({} × 429) |",
                model.name(),
                mails.len(),
                percentile(&took, 0.5),
                percentile(&took, 0.95),
                tokens * 1000.0 * price / 1e6,
                calls.len(),
                calls.iter().filter(|(status, _)| *status == 429).count(),
            );
            for twins in
                pairs.values().filter(|twins| twins.iter().any(|twin| twin.1 != twins[0].1))
            {
                failed.push(format!(
                    "{set}, {}: a pair lands on both sides of the hold, {twins:?}",
                    model.name()
                ));
            }
            if wrongly > 0 {
                failed.push(format!("{set}, {}: {wrongly} wrongly moved", model.name()));
            }
            let labels: Vec<String> =
                per_label.iter().map(|(label, (ok, all))| format!("{label} {ok}/{all}")).collect();
            let sent = gmail_calls
                .lock()
                .unwrap()
                .iter()
                .filter(|call| call.search.as_deref().is_some_and(|q| q.starts_with("in:sent")))
                .count();
            details.push(format!(
                "{set}, {}: {}, sent checks {sent}\n{}",
                model.name(),
                labels.join(", "),
                misses.join("\n")
            ));
        }
    }
    println!("\n{}", details.join("\n"));
    std::fs::write("target/eval-dump.tsv", dump).unwrap();
    std::fs::write(CACHE, serde_json::to_string(&*up.cache.lock().unwrap()).unwrap()).unwrap();
    if !failed.is_empty() {
        eprintln!("\nFailed:\n{}", failed.join("\n"));
        std::process::exit(1);
    }
}
