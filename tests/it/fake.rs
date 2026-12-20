use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::{Path, RawQuery, State};
use axum::http::{Method, StatusCode};
use axum::routing::{any, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use sortera::clef::Clef;
use sortera::domain::Facts;
use sortera::gmail::Gmail;
use sortera::pace::Pace;
use sortera::work::{Crm, Mailbox};

pub const ME: &str = "erik.lund@shebang.se";

#[derive(Clone, Debug, Deserialize)]
pub struct Fixture {
    pub id: String,
    pub expect: Option<String>,
    pub from: String,
    pub subject: String,
    pub text: String,
    pub to: Option<String>,
    pub cc: Option<String>,
    #[serde(default)]
    pub headers: HashMap<String, String>,
    pub labels: Option<Vec<String>>,
    pub crm: Option<Facts>,
    #[serde(default)]
    pub stays: bool,
    #[serde(default)]
    pub written: bool,
}

pub fn own(fixture: &Fixture) -> bool {
    fixture.from.ends_with(&format!("@{}>", ME.split('@').nth(1).unwrap()))
}

pub fn fixtures(set: &str) -> Vec<Fixture> {
    let path = format!("{}/tests/fixtures/{set}.json", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

pub struct Call {
    pub method: String,
    pub format: Option<String>,
    pub search: Option<String>,
}

pub type Script = Arc<dyn Fn(&Value) -> (u16, Value) + Send + Sync>;

#[derive(Clone)]
pub struct Fake {
    pub fixtures: Arc<Vec<Fixture>>,
    pub script: Script,
    pub aliases: Option<Vec<Value>>,
    pub send_as_error: bool,
    pub broken: Option<Value>,
    pub gone: Vec<String>,
    pub delay: Option<String>,
    pub slow_down: Arc<AtomicUsize>,
    pub bare: bool,
    pub calls: Arc<Mutex<Vec<Call>>>,
    pub asked: Arc<Mutex<Vec<Value>>>,
}

pub fn answers(asked: &Value, who: &str, what: &str, flags: [f64; 3]) -> Value {
    let choice = |question: &str, chosen: &str| {
        let keys: Vec<&String> = asked["questions"][question]["criteria"]
            .as_object()
            .map(|criteria| criteria.keys().collect())
            .unwrap_or_default();
        let spread: Map<String, Value> = keys
            .iter()
            .map(|key| {
                let p = if *key == chosen { 0.9 } else { 0.1 / (keys.len() - 1) as f64 };
                ((*key).clone(), json!(p))
            })
            .collect();
        json!({ "type": "choice", "choice": chosen, "probabilities": spread, "confidence": 0.9 })
    };
    let mut given = Map::new();
    for (question, value) in [
        ("who", choice("who", who)),
        ("what", choice("what", what)),
        ("needs_me", json!({ "type": "noul", "noul": flags[0] })),
        ("now", json!({ "type": "noul", "noul": 0.02 })),
        ("money", json!({ "type": "noul", "noul": flags[1] })),
        ("recruiting", json!({ "type": "noul", "noul": flags[2] })),
        ("many", json!({ "type": "noul", "noul": if what == "newsletter" { 0.9 } else { 0.1 } })),
    ] {
        if asked["questions"].get(question).is_some() {
            given.insert(question.to_owned(), value);
        }
    }
    json!({ "success": true, "result": { "answers": given, "usage": { "input_tokens": 500, "output_tokens": 0 } } })
}

pub fn expected(label: Option<&str>) -> (&'static str, &'static str, [f64; 3]) {
    match label {
        Some("kunder") => ("customer", "conversation", [0.9, 0.02, 0.02]),
        Some("uppdrag") => ("broker", "assignment", [0.8, 0.02, 0.02]),
        Some("kandidater") => ("service", "notification", [0.9, 0.02, 0.95]),
        Some("moten") => ("stranger", "meeting", [0.8, 0.02, 0.02]),
        Some("ekonomi") => ("service", "notification", [0.6, 0.95, 0.02]),
        Some("aviseringar") => ("service", "notification", [0.6, 0.02, 0.02]),
        Some("nyhetsbrev") => ("vendor", "newsletter", [0.05, 0.02, 0.02]),
        Some("saljmail") => ("stranger", "pitch", [0.2, 0.02, 0.02]),
        _ => ("private", "conversation", [0.9, 0.02, 0.02]),
    }
}

impl Fake {
    pub fn new(fixtures: Vec<Fixture>) -> Self {
        let known = fixtures.clone();
        Self {
            fixtures: Arc::new(fixtures),
            script: Arc::new(move |asked| {
                let subject = asked["state"]["subject"].as_str();
                let fixture =
                    known.iter().find(|fixture| Some(fixture.subject.as_str()) == subject);
                let (who, what, flags) = expected(fixture.and_then(|it| it.expect.as_deref()));
                let mut given = answers(asked, who, what, flags);
                if fixture.is_some_and(|it| it.stays && !own(it)) {
                    given["result"]["answers"]["now"]["noul"] = json!(0.9);
                }
                (200, given)
            }),
            aliases: None,
            send_as_error: false,
            broken: None,
            gone: vec![],
            delay: None,
            slow_down: Arc::default(),
            bare: false,
            calls: Arc::default(),
            asked: Arc::default(),
        }
    }

    pub fn script(
        mut self,
        script: impl Fn(&Value) -> (u16, Value) + Send + Sync + 'static,
    ) -> Self {
        self.script = Arc::new(script);
        self
    }

    pub async fn serve(self) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let router = Router::new()
            .route("/gmail/{*rest}", any(gmail))
            .route("/clef/{*rest}", post(clef))
            .route("/scope/context", post(context))
            .with_state(self);
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        url
    }
}

pub fn mailbox(url: &str) -> Mailbox {
    let http = reqwest::Client::new();
    let pace = Pace {
        tries: 3,
        base: Duration::from_millis(1),
        gap: Duration::ZERO,
        patience: Duration::from_secs(45),
    };
    Mailbox {
        gmail: Gmail {
            http: http.clone(),
            base: format!("{url}/gmail"),
            token: "fake".into(),
            expected_account: None,
            pace,
            slot: Default::default(),
        },
        clef: Clef {
            http: http.clone(),
            base: format!("{url}/clef"),
            account: "account".into(),
            token: "token".into(),
            pace,
        },
        crm: Crm { http, url: Some(format!("{url}/scope/context")), known: None },
    }
}

fn wire(fixture: &Fixture, wanted: &[&str], bare: bool) -> Value {
    let mut headers = vec![
        ("From", fixture.from.clone()),
        ("To", fixture.to.clone().unwrap_or_else(|| ME.to_owned())),
        ("Cc", fixture.cc.clone().unwrap_or_default()),
        ("Subject", fixture.subject.clone()),
        ("Date", "Wed, 9 Dec 2026 14:02:00 +0100".to_owned()),
    ];
    headers.extend(
        fixture
            .headers
            .iter()
            .filter(|(name, _)| !bare || *name == "In-Reply-To")
            .map(|(name, value)| (name.as_str(), value.clone())),
    );
    let headers: Vec<Value> = headers
        .iter()
        .filter(|(name, value)| wanted.contains(name) && !value.is_empty())
        .map(|(name, value)| json!({ "name": name, "value": value }))
        .collect();
    json!({
        "id": fixture.id,
        "threadId": format!("t-{}", fixture.id),
        "labelIds": fixture.labels.clone().unwrap_or_else(|| vec!["INBOX".to_owned()]),
        "snippet": fixture.text.chars().take(200).collect::<String>(),
        "payload": { "headers": headers },
    })
}

async fn gmail(
    State(fake): State<Fake>,
    method: Method,
    Path(rest): Path<String>,
    RawQuery(query): RawQuery,
) -> (StatusCode, Json<Value>) {
    let query = query.unwrap_or_default();
    let values = |name: &str| -> Vec<&str> {
        query
            .split('&')
            .filter_map(|pair| pair.split_once('='))
            .filter(|(key, _)| *key == name)
            .map(|(_, value)| value)
            .collect()
    };
    fake.calls.lock().unwrap().push(Call {
        method: method.to_string(),
        format: values("format").first().map(|format| (*format).to_owned()),
        search: values("q")
            .first()
            .map(|q| q.replace('+', " ").replace("%3A", ":").replace("%40", "@")),
    });
    if method != Method::GET {
        return (StatusCode::METHOD_NOT_ALLOWED, Json(json!({})));
    }
    let found = |id: &str| fake.fixtures.iter().find(|fixture| fixture.id == id);
    match rest.as_str() {
        "profile" => (StatusCode::OK, Json(json!({ "emailAddress": ME }))),
        "settings/sendAs" if fake.send_as_error => {
            (StatusCode::FORBIDDEN, Json(json!({ "error": { "code": 403 } })))
        }
        "settings/sendAs" => match &fake.aliases {
            Some(list) => (StatusCode::OK, Json(json!({ "sendAs": list }))),
            None => (
                StatusCode::OK,
                Json(
                    json!({ "sendAs": [{ "sendAsEmail": ME, "isPrimary": true, "isDefault": true }] }),
                ),
            ),
        },
        "history"
            if values("startHistoryId") == ["10"]
                && values("historyTypes") == ["messageAdded"]
                && values("labelId") == ["INBOX"] =>
        {
            (
                StatusCode::OK,
                Json(json!({ "historyId": "90", "nextPageToken": "more", "history": [
                    {"id":"11", "messagesAdded": [{"message":{"id":"n1"}}, {"message":{"id":"gone"}}]},
                    {"id":"20", "messagesAdded": [{"message":{"id":"archived"}}, {"message":{"id":"n1"}}]},
                ]})),
            )
        }
        "messages" if values("q").first().is_some_and(|q| q.starts_with("in%3Asent")) => {
            let wanted =
                format!("<{}>", values("q")[0].rsplit("to%3A").next().unwrap().replace("%40", "@"));
            let written = fake.fixtures.iter().any(|it| it.written && it.from.contains(&wanted));
            (
                StatusCode::OK,
                Json(if written { json!({ "messages": [{ "id": "sent" }] }) } else { json!({}) }),
            )
        }
        "messages" => {
            let limit = values("maxResults").first().and_then(|limit| limit.parse().ok());
            let listed: Vec<Value> = fake
                .fixtures
                .iter()
                .take(limit.unwrap_or(100))
                .map(|fixture| &fixture.id)
                .chain(&fake.gone)
                .map(|id| json!({ "id": id }))
                .collect();
            (StatusCode::OK, Json(json!({ "messages": listed })))
        }
        path => match path.strip_prefix("messages/").and_then(found) {
            Some(_)
                if fake
                    .slow_down
                    .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
                    .is_ok() =>
            {
                let reason = json!({ "reason": "userRateLimitExceeded" });
                (
                    StatusCode::FORBIDDEN,
                    Json(json!({ "error": { "code": 403, "errors": [reason] } })),
                )
            }
            Some(fixture) => {
                if fake.delay.as_ref() == Some(&fixture.id) {
                    tokio::time::sleep(Duration::from_millis(450)).await;
                }
                let body = fake
                    .broken
                    .clone()
                    .unwrap_or_else(|| wire(fixture, &values("metadataHeaders"), fake.bare));
                (StatusCode::OK, Json(body))
            }
            None => (StatusCode::NOT_FOUND, Json(json!({ "error": "not found" }))),
        },
    }
}

async fn clef(State(fake): State<Fake>, Json(asked): Json<Value>) -> (StatusCode, Json<Value>) {
    if asked["state"]["subject"] == "Wait for the deadline" {
        fake.asked.lock().unwrap().push(asked);
        return std::future::pending().await;
    }
    let (status, body) = (fake.script)(&asked);
    fake.asked.lock().unwrap().push(asked);
    (StatusCode::from_u16(status).unwrap(), Json(body))
}

#[derive(Deserialize)]
struct Asked {
    addresses: Vec<String>,
}

async fn context(State(fake): State<Fake>, Json(asked): Json<Asked>) -> Json<Value> {
    let facts: Map<String, Value> = asked
        .addresses
        .iter()
        .filter_map(|address| {
            let needle = format!("<{address}>");
            let fixture = fake
                .fixtures
                .iter()
                .find(|fixture| fixture.from.to_lowercase().contains(&needle))?;
            Some((address.clone(), json!(fixture.crm.clone()?)))
        })
        .collect();
    Json(json!({ "facts": facts }))
}
