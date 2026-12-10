use serde_json::{Value, json};
use sortera::api::operations;
use sortera::domain::Config;

use crate::fake::{Fake, fixtures, mailbox};

async fn serve(fake: &Fake) -> String {
    let url = fake.clone().serve().await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let router = operations(mailbox(&url)).router();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    format!("http://{address}")
}

async fn mcp(base: &str, method: &str, mut params: Value) -> Value {
    params["_meta"] = json!({
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientCapabilities": {},
    });
    let mut request = reqwest::Client::new()
        .post(format!("{base}/mcp"))
        .header("accept", "application/json, text/event-stream")
        .header("mcp-protocol-version", "2026-07-28")
        .header("mcp-method", method);
    if let Some(name) = params["name"].as_str() {
        request = request.header("mcp-name", name);
    }
    let body = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
    let text = request.json(&body).send().await.unwrap().text().await.unwrap();
    let json = text.lines().find_map(|line| line.strip_prefix("data:")).unwrap_or(&text);
    let answer: Value = serde_json::from_str(json.trim()).unwrap_or_else(|_| panic!("{text}"));
    assert!(answer.get("error").is_none(), "{answer}");
    answer["result"].clone()
}

async fn http(base: &str, name: &str, input: Value) -> (u16, Value) {
    let response = reqwest::Client::new()
        .post(format!("{base}/api/{name}"))
        .json(&input)
        .send()
        .await
        .unwrap();
    (response.status().as_u16(), response.json().await.unwrap())
}

#[tokio::test]
async fn an_agent_discovers_the_server_and_two_read_only_tools_with_typed_results() {
    let base = serve(&Fake::new(fixtures("first"))).await;
    let discovered = mcp(&base, "server/discover", json!({})).await;
    assert_eq!(discovered["supportedVersions"], json!(["2026-07-28"]));
    let listed = mcp(&base, "tools/list", json!({})).await;
    let tools = listed["tools"].as_array().unwrap();
    let names: Vec<&str> = tools.iter().map(|tool| tool["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["config.get", "preview"]);
    for tool in tools {
        assert_eq!(tool["annotations"]["readOnlyHint"], true);
        assert_eq!(tool["inputSchema"]["type"], "object");
        assert_eq!(tool["outputSchema"]["type"], "object");
    }
    let preview = &tools[1]["outputSchema"];
    assert!(preview.to_string().contains("messageId"));
}

#[tokio::test]
async fn an_agent_reads_the_configuration_and_previews_a_change_without_touching_gmail() {
    let fake = Fake::new(fixtures("first"));
    let base = serve(&fake).await;
    let read = mcp(&base, "tools/call", json!({ "name": "config.get", "arguments": {} })).await;
    let mut config: Config = serde_json::from_value(read["structuredContent"].clone()).unwrap();
    assert_eq!(config, Config::default());
    config.labels.retain(|label| label.key != "nyhetsbrev");
    let arguments = json!({ "limit": 65, "config": config });
    let tried =
        mcp(&base, "tools/call", json!({ "name": "preview", "arguments": arguments })).await;
    assert_ne!(tried["isError"], true, "{tried}");
    let mails = tried["structuredContent"]["mails"].as_array().unwrap();
    assert_eq!(mails.len(), 65);
    let newsletter = mails.iter().find(|mail| mail["decision"]["messageId"] == "n1").unwrap();
    assert_eq!(newsletter["decision"]["label"], Value::Null);
    assert!(fake.calls.lock().unwrap().iter().all(|call| call.method == "GET"));
}

#[tokio::test]
async fn the_same_operations_answer_over_http_and_refuse_with_a_code_and_a_sentence() {
    let base = serve(&Fake::new(fixtures("first"))).await;
    let (status, answer) = http(&base, "preview", json!({ "limit": 3 })).await;
    assert_eq!(status, 200);
    assert_eq!(answer["mails"].as_array().unwrap().len(), 3);
    let (status, refusal) = http(&base, "preview", json!({ "limit": 0 })).await;
    assert_eq!((status, refusal["code"].as_str()), (400, Some("input.invalid")));
    assert!(refusal["sentence"].as_str().unwrap().contains("limit"));
    let (status, refusal) = http(&base, "nope", json!({})).await;
    assert_eq!((status, refusal["code"].as_str()), (404, Some("operation.unknown")));

    let marker = "HEMLIGT-INNEHALL";
    let mut broken = Fake::new(fixtures("first"));
    broken.broken = Some(json!({ "id": 7, "snippet": marker }));
    let (status, refusal) = http(&serve(&broken).await, "preview", json!({})).await;
    assert_eq!((status, refusal["code"].as_str()), (502, Some("gmail.unreadable")));
    assert!(!refusal.to_string().contains(marker));
    let tool =
        mcp(&serve(&broken).await, "tools/call", json!({ "name": "preview", "arguments": {} }))
            .await;
    assert_eq!(tool["isError"], true);
    assert_eq!(tool["structuredContent"]["code"], "gmail.unreadable");
}
