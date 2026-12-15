use std::process::ExitCode;

use serde::Deserialize;
use serde_json::json;
use sortera::api::operations;
use sortera::clef::{CLOUDFLARE, Clef};
use sortera::domain::{Action, Config};
use sortera::gmail::{GOOGLE, Gmail};
use sortera::ops::Refusal;
use sortera::pace::Pace;
use sortera::work::{Crm, Mailbox, arrivals, preview};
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

fn mailbox(token: String, expected_account: Option<String>) -> Result<Mailbox, String> {
    let http = reqwest::Client::new();
    Ok(Mailbox {
        gmail: Gmail {
            http: http.clone(),
            base: variable("GMAIL_API_URL").unwrap_or_else(|| GOOGLE.to_owned()),
            token,
            expected_account,
            pace: Pace::default(),
        },
        clef: Clef {
            http: http.clone(),
            base: variable("CLOUDFLARE_API_URL").unwrap_or_else(|| CLOUDFLARE.to_owned()),
            account: variable("CLOUDFLARE_ACCOUNT_ID")
                .ok_or("CLOUDFLARE_ACCOUNT_ID must be set")?,
            token: secret("CLOUDFLARE_API_TOKEN")?,
            pace: Pace::default(),
        },
        crm: Crm { http, url: variable("SCOPE_CONTEXT_URL") },
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Review {
    account: String,
    access_token: String,
    since: Option<String>,
}

async fn review() -> Result<(), String> {
    let input: Review = serde_json::from_reader(std::io::stdin()).map_err(|_| "Invalid input")?;
    let mailbox = mailbox(input.access_token, Some(input.account))?;
    if let Some(since) = input.since {
        if since.is_empty() || !since.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err("Invalid history cursor".to_owned());
        }
        let (mails, cursor) =
            arrivals(&mailbox, &since).await.map_err(|error| Refusal::from(error).code)?;
        let decisions: Vec<_> = mails
            .into_iter()
            .filter_map(|mail| {
                let label = mail.decision.label?;
                Some(json!({ "id": mail.decision.message_id, "label": label }))
            })
            .collect();
        return serde_json::to_writer(
            std::io::stdout(),
            &json!({ "historyId": cursor, "mails": decisions }),
        )
        .map_err(|_| "Could not write decisions".to_owned());
    }
    let config = Config::archive_preview();
    let mails = preview(&mailbox, &config, 200).await.map_err(|error| Refusal::from(error).code)?;
    let labels: Vec<_> = config
        .labels
        .iter()
        .map(|label| {
            json!({
                "key": label.key, "name": label.name, "description": label.description,
                "canArchive": label.action.moves(),
            })
        })
        .collect();
    let messages: Vec<_> = mails
        .iter()
        .map(|mail| {
            let decision = &mail.decision;
            json!({
                "id": decision.message_id, "subject": mail.subject, "from": mail.from,
                "date": mail.date, "inInbox": mail.in_inbox, "label": decision.label,
                "outcome": decision.outcome, "held": decision.held,
                "canArchive": decision.action.is_some_and(Action::moves),
            })
        })
        .collect();
    serde_json::to_writer(std::io::stdout(), &json!({ "labels": labels, "mails": messages }))
        .map_err(|_| "Could not write preview".to_owned())
}

async fn serve() -> Result<(), String> {
    let operations = operations(mailbox(secret("GMAIL_ACCESS_TOKEN")?, None)?);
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
    let result = if std::env::args().nth(1).as_deref() == Some("review") {
        review().await
    } else {
        serve().await
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(reason) => {
            tracing::error!(reason, "stopped");
            ExitCode::FAILURE
        }
    }
}
