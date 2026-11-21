//! The MCP front end over `command::COMMANDS` (Roadmap item 7) — the
//! one place `rmcp`/`tokio` are used.
//!
//! There is no per-tool code here: the tool list and every call are driven
//! by `command::COMMANDS`, the same table the REPL uses — each row's tool
//! name, description and argument schema become a `Tool`, and a call's JSON
//! becomes a `Command` and runs. `list_tools`/`call_tool` are implemented
//! directly rather than through rmcp's `#[tool]` macros, whose descriptions
//! must be string literals and so couldn't share that prose.
//!
//! Every call is a stateless, one-shot read of whatever path its arguments
//! name — there is no session, no shared mutable state between calls at
//! all, so (unlike an earlier version of this file) there's nothing to
//! lock: `GulliverServer` carries no fields.
//!
//! A command's *outcome* — a diagnostic from a bad file, or a failed
//! `check` — is an MCP tool error (`CallToolResult::error`, `isError:
//! true`), not a protocol-level `McpError`: the call itself worked, it's the
//! architectural result that's bad news. Protocol errors are kept for calls
//! that can't be understood at all (an unknown tool, malformed arguments).

use crate::command;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, ListToolsResult,
    PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool,
};
use rmcp::service::RequestContext;
use rmcp::{ErrorData as McpError, RoleServer, ServerHandler, ServiceExt};
use std::future::{Future, ready};

#[derive(Clone, Default)]
struct GulliverServer;

impl GulliverServer {
    fn call(&self, request: CallToolRequestParams) -> Result<CallToolResult, McpError> {
        let spec = command::by_tool(&request.name)
            .filter(|spec| spec.mcp)
            .ok_or_else(|| {
                McpError::invalid_params(format!("unknown tool {:?}", request.name), None)
            })?;
        let arguments = serde_json::Value::Object(request.arguments.unwrap_or_default());
        let command = (spec.from_json)(arguments).map_err(|e| McpError::invalid_params(e, None))?;
        if let command::Command::View(view) = &command
            && (view.live || view.serve || view.save_to.is_some())
        {
            return Err(McpError::invalid_params(
                "`live`, `serve` and `save_to` are REPL/CLI-only — over MCP, `view` returns the \
                 rendering as text and writes nothing"
                    .to_string(),
                None,
            ));
        }
        Ok(
            match command
                .refused_in_standing()
                .map_or_else(|| command.execute(), Err)
            {
                Ok(output) => CallToolResult::success(vec![ContentBlock::text(output.text())]),
                Err(output) => CallToolResult::error(vec![ContentBlock::text(output.text())]),
            },
        )
    }
}

impl ServerHandler for GulliverServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(rmcp::model::Implementation::new(
                "gulliver",
                env!("CARGO_PKG_VERSION"),
            ))
            .with_instructions(
                "Check, inspect, draw or query schemas and models: check, describe, view, \
                 query (SPARQL), convert, list, doc. A target is a file, a glob, or `@id` (an id found on the \
                 library path — see list and the `library` doc topic). There is no \
                 change set to build here — author the file directly (by hand or as an \
                 agent), then point these at it. Call doc for what each field means.",
            )
    }

    fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<ListToolsResult, McpError>> + Send + '_ {
        ready(Ok(ListToolsResult::with_all_items(
            command::COMMANDS
                .iter()
                .filter(|spec| spec.mcp)
                .map(|spec| {
                    Tool::new(
                        spec.tool,
                        spec.description,
                        without_library((spec.schema)()),
                    )
                })
                .collect(),
        )))
    }

    fn call_tool(
        &self,
        request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<CallToolResponse, McpError>> + Send + '_ {
        ready(self.call(request).map(Into::into))
    }
}

/// A server has one library; its tools do not offer a `library` argument.
fn without_library(
    schema: std::sync::Arc<rmcp::model::JsonObject>,
) -> std::sync::Arc<rmcp::model::JsonObject> {
    let mut schema = (*schema).clone();
    if let Some(serde_json::Value::Object(properties)) = schema.get_mut("properties") {
        properties.remove("library");
    }
    std::sync::Arc::new(schema)
}

/// Runs the MCP stdio server until the client disconnects. The caller
/// (`main.rs`) owns constructing the Tokio runtime.
pub async fn serve() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    // Calls that name no `--library` share one workspace, which follows the files on disk.
    if let Ok(standing) = crate::model::standing::Standing::open(&[]) {
        crate::model::standing::install(standing);
    }
    let server = GulliverServer;
    let service = server.serve(rmcp::transport::stdio()).await?;
    service.waiting().await?;
    Ok(())
}
