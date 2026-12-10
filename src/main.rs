use std::process::ExitCode;

use sortera::api::operations;
use sortera::clef::{CLOUDFLARE, Clef};
use sortera::gmail::{GOOGLE, Gmail};
use sortera::pace::Pace;
use sortera::work::{Crm, Mailbox};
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

fn mailbox() -> Result<Mailbox, String> {
    let http = reqwest::Client::new();
    Ok(Mailbox {
        gmail: Gmail {
            http: http.clone(),
            base: variable("GMAIL_API_URL").unwrap_or_else(|| GOOGLE.to_owned()),
            token: secret("GMAIL_ACCESS_TOKEN")?,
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

async fn serve() -> Result<(), String> {
    let operations = operations(mailbox()?);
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
    tracing_subscriber::registry().with(fmt::layer().json().with_filter(ours)).init();
    match serve().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(reason) => {
            tracing::error!(reason, "stopped");
            ExitCode::FAILURE
        }
    }
}
