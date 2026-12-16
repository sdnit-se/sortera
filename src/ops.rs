use std::borrow::Cow;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Instant;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::post;
use axum::{Json, Router};
use rmcp::handler::server::tool::{schema_for_output, schema_for_type};
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, Implementation, JsonObject,
    ListToolsResult, PaginatedRequestParams, ProtocolVersion, ServerCapabilities, ServerConfig,
    Tool, ToolAnnotations,
};
use rmcp::schemars::JsonSchema;
use rmcp::service::{RequestContext, RoleServer};
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use rmcp::{ErrorData, ServerHandler};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Effect {
    Read,
    Write,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Refusal {
    pub code: &'static str,
    pub sentence: String,
}

impl Refusal {
    pub fn new(code: &'static str, sentence: impl Into<String>) -> Self {
        Self { code, sentence: sentence.into() }
    }

    fn status(&self) -> StatusCode {
        match self.code.split('.').next() {
            Some("input") => StatusCode::BAD_REQUEST,
            Some("operation") => StatusCode::NOT_FOUND,
            Some("internal") => StatusCode::INTERNAL_SERVER_ERROR,
            _ => StatusCode::BAD_GATEWAY,
        }
    }
}

type Answer = Pin<Box<dyn Future<Output = Result<Value, Refusal>> + Send>>;

pub struct Operation<C> {
    pub name: &'static str,
    pub description: &'static str,
    pub effect: Effect,
    pub input: Arc<JsonObject>,
    pub output: Arc<JsonObject>,
    run: Box<dyn Fn(Arc<C>, Value) -> Answer + Send + Sync>,
}

pub fn operation<C, I, O, F, Fut>(
    name: &'static str,
    description: &'static str,
    effect: Effect,
    run: F,
) -> Operation<C>
where
    C: Send + Sync + 'static,
    I: DeserializeOwned + JsonSchema + 'static,
    O: Serialize + JsonSchema + 'static,
    F: Fn(Arc<C>, I) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Result<O, Refusal>> + Send + 'static,
{
    Operation {
        name,
        description,
        effect,
        input: schema_for_type::<I>(),
        output: schema_for_output::<O>(),
        run: Box::new(move |context, input| match serde_json::from_value(input) {
            Err(error) => {
                Box::pin(async move { Err(Refusal::new("input.invalid", error.to_string())) })
            }
            Ok(input) => {
                let answer = run(context, input);
                Box::pin(async move {
                    serde_json::to_value(answer.await?)
                        .map_err(|_| Refusal::new("internal", "The answer could not be written."))
                })
            }
        }),
    }
}

pub struct Operations<C> {
    pub name: &'static str,
    pub instructions: &'static str,
    pub context: Arc<C>,
    pub list: Arc<Vec<Operation<C>>>,
}

impl<C> Clone for Operations<C> {
    fn clone(&self) -> Self {
        Self {
            name: self.name,
            instructions: self.instructions,
            context: self.context.clone(),
            list: self.list.clone(),
        }
    }
}

impl<C: Send + Sync + 'static> Operations<C> {
    pub async fn call(&self, name: &str, input: Value) -> Result<Value, Refusal> {
        let started = Instant::now();
        let answer = match self.list.iter().find(|operation| operation.name == name) {
            Some(operation) => (operation.run)(self.context.clone(), input).await,
            None => {
                Err(Refusal::new("operation.unknown", format!("There is no operation {name}.")))
            }
        };
        let outcome = answer.as_ref().map_or_else(|refusal| refusal.code, |_| "ok");
        tracing::info!(operation = name, outcome, ms = started.elapsed().as_millis() as u64);
        answer
    }

    pub fn schema(&self) -> Value {
        let operations: Vec<Value> = self
            .list
            .iter()
            .map(|operation| {
                json!({
                    "name": operation.name,
                    "description": operation.description,
                    "effect": operation.effect,
                    "input": *operation.input,
                    "output": *operation.output,
                })
            })
            .collect();
        json!({ "operations": operations })
    }

    pub fn router(self) -> Router {
        let mcp = self.clone();
        let service = StreamableHttpService::new(
            move || Ok(mcp.clone()),
            Arc::new(LocalSessionManager::default()),
            StreamableHttpServerConfig::default().with_sse_keep_alive(None),
        );
        Router::new()
            .route("/api/{name}", post(over_http::<C>))
            .with_state(self)
            .route_service("/mcp", service)
    }
}

async fn over_http<C: Send + Sync + 'static>(
    State(operations): State<Operations<C>>,
    Path(name): Path<String>,
    Json(input): Json<Value>,
) -> (StatusCode, Json<Value>) {
    match operations.call(&name, input).await {
        Ok(answer) => (StatusCode::OK, Json(answer)),
        Err(refusal) => (refusal.status(), Json(json!(refusal))),
    }
}

impl<C: Send + Sync + 'static> ServerHandler for Operations<C> {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new(self.name, env!("CARGO_PKG_VERSION")))
            .with_instructions(self.instructions)
    }

    fn supported_protocol_versions(&self) -> Cow<'static, [ProtocolVersion]> {
        Cow::Borrowed(&[ProtocolVersion::V_2026_07_28])
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        let tools = self
            .list
            .iter()
            .map(|operation| {
                let read = operation.effect == Effect::Read;
                Tool::new(operation.name, operation.description, operation.input.clone())
                    .with_raw_output_schema(operation.output.clone())
                    .with_annotations(
                        ToolAnnotations::new()
                            .read_only(read)
                            .destructive(false)
                            .idempotent(read)
                            .open_world(false),
                    )
            })
            .collect();
        Ok(ListToolsResult::with_all_items(tools))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let input = Value::Object(request.arguments.unwrap_or_default());
        Ok(match self.call(&request.name, input).await {
            Ok(answer) => CallToolResult::structured(answer),
            Err(refusal) => CallToolResult::structured_error(json!(refusal)),
        }
        .into())
    }
}
