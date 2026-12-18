use std::collections::HashMap;
use std::process::ExitCode;

use serde::{Deserialize, Serialize};
use serde_json::json;
use sortera::api::operations;
use sortera::clef::{CLOUDFLARE, Clef};
use sortera::domain::{Config, Evidence, Facts, Sender};
use sortera::gmail::{GOOGLE, Gmail};
use sortera::pace::Pace;
use sortera::work::{Crm, Mailbox, Options, Review, arrivals, read, replay};
use tracing::Level;
use tracing_subscriber::filter::filter_fn;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::{Layer, fmt};

fn variable(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

fn secret(name: &str) -> Result<String, String> {
    match variable(&format!("{name}_FILE")) {
        Some(path) => std::fs::read_to_string(&path)
            .map(|text| text.trim().to_owned())
            .map_err(|_| format!("{name}_FILE names a file that cannot be read")),
        None => variable(name).ok_or(format!("{name} or {name}_FILE must be set")),
    }
}

fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|_| "Could not start".to_owned())
}

fn clef(http: reqwest::Client) -> Result<Clef, String> {
    Ok(Clef {
        http,
        base: variable("CLOUDFLARE_API_URL").unwrap_or_else(|| CLOUDFLARE.to_owned()),
        account: variable("CLOUDFLARE_ACCOUNT_ID").ok_or("CLOUDFLARE_ACCOUNT_ID must be set")?,
        token: secret("CLOUDFLARE_API_TOKEN")?,
        pace: Pace::default(),
    })
}

fn gmail(http: reqwest::Client, token: String, expected_account: Option<String>) -> Gmail {
    Gmail {
        http,
        base: variable("GMAIL_API_URL").unwrap_or_else(|| GOOGLE.to_owned()),
        token,
        expected_account,
        pace: Pace::default(),
        slot: Default::default(),
    }
}

fn mailbox(
    token: String,
    expected_account: Option<String>,
    known: Option<HashMap<String, Facts>>,
) -> Result<Mailbox, String> {
    let http = client()?;
    Ok(Mailbox {
        gmail: gmail(http.clone(), token, expected_account),
        clef: clef(http.clone())?,
        crm: Crm { http, url: variable("SCOPE_CONTEXT_URL"), known },
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Read {
    account: String,
    access_token: String,
    since: Option<String>,
    limit: Option<usize>,
    facts: Option<HashMap<String, Facts>>,
    #[serde(flatten)]
    options: Options,
    #[serde(default)]
    config: Config,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Decide {
    config: Config,
    mails: Vec<Evidence>,
    #[serde(default)]
    ask: bool,
    account: Option<String>,
    access_token: Option<String>,
    facts: Option<HashMap<String, Facts>>,
}

fn input<T: serde::de::DeserializeOwned>() -> Result<T, String> {
    serde_json::from_str(
        &std::io::read_to_string(std::io::stdin()).map_err(|_| "Could not read input")?,
    )
    .map_err(|_| "Invalid input".into())
}

fn output(value: impl Serialize) -> Result<(), String> {
    let mut out = std::io::BufWriter::new(std::io::stdout().lock());
    serde_json::to_writer(&mut out, &value)
        .and_then(|()| std::io::Write::flush(&mut out).map_err(serde_json::Error::io))
        .map_err(|_| "Could not write decisions".to_owned())
}

async fn decide() -> Result<(), String> {
    let Decide { config, mut mails, ask, account, access_token, facts } = input()?;
    for evidence in mails.iter_mut().filter(|it| it.facts.sender == Sender::Unknown) {
        let known = facts.as_ref().and_then(|facts| facts.get(&evidence.mail.from_address));
        evidence.facts = known.cloned().unwrap_or_default();
    }
    let model = if ask { Some(clef(client()?)?) } else { None };
    let sent = match access_token {
        Some(token) => Some(gmail(client()?, token, Some(account.ok_or("Invalid input")?))),
        None => None,
    };
    let rows = replay(&config, mails, model.as_ref(), sent.as_ref()).await;
    output(Review::new(config, rows.map_err(|e| e.reason())?, 0))
}

async fn review() -> Result<(), String> {
    let Read { account, access_token, since, limit, facts, config, options } = input()?;
    let mailbox = mailbox(access_token, Some(account), facts)?;
    if let Some(since) = since {
        if since.is_empty() || !since.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err("Invalid history cursor".to_owned());
        }
        let (mails, cursor) = arrivals(&mailbox, &config, &since).await.map_err(|e| e.reason())?;
        let decisions: Vec<_> = mails
            .into_iter()
            .map(|m| {
                json!({
                    "id": m.id,
                    "labels": m.decision.labels,
                    "skipsInbox": m.decision.skips_inbox,
                    "held": m.decision.held,
                    "why": m.decision.why,
                    "facts": { "sender": m.evidence.facts.sender }
                })
            })
            .collect();
        return output(json!({ "historyId": cursor, "mails": decisions }));
    }
    let limit = limit.unwrap_or(200);
    if !(1..=200).contains(&limit) {
        return Err("limit must be 1 to 200.".to_owned());
    }
    let (mails, unread) = read(&mailbox, &config, limit, &options).await.map_err(|e| e.reason())?;
    if options.stream {
        return Ok(());
    }
    output(Review::new(config, mails, unread))
}

async fn serve() -> Result<(), String> {
    let operations = operations(mailbox(secret("GMAIL_ACCESS_TOKEN")?, None, None)?);
    if std::env::args().nth(1).as_deref() == Some("schema") {
        println!("{:#}", operations.schema());
        return Ok(());
    }
    let address = variable("SORTERA_LISTEN").unwrap_or_else(|| "127.0.0.1:8790".to_owned());
    let listener = tokio::net::TcpListener::bind(&address)
        .await
        .map_err(|error| format!("SORTERA_LISTEN {address} cannot be bound: {error}"))?;
    tracing::info!(address, "listening");
    axum::serve(listener, operations.router())
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await
        .map_err(|error| error.to_string())
}

#[tokio::main]
async fn main() -> ExitCode {
    let ours =
        filter_fn(|meta| meta.target().starts_with("sortera") || *meta.level() <= Level::WARN);
    tracing_subscriber::registry()
        .with(fmt::layer().json().with_writer(std::io::stderr).with_filter(ours))
        .init();
    let result = match std::env::args().nth(1).as_deref() {
        Some("review") => review().await,
        Some("decide") => decide().await,
        _ => serve().await,
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(reason) => {
            tracing::error!(reason, "stopped");
            ExitCode::FAILURE
        }
    }
}
