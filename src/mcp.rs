//! The MCP front end over `session::Session` (Roadmap item 7), gated
//! behind the `mcp` Cargo feature — the one place `rmcp`/`tokio` are used,
//! keeping the default build synchronous.
//!
//! There is no per-tool code here: the tool list and every call are driven
//! by `command::COMMANDS`, the same table the REPL uses — each row's tool
//! name, description and argument schema become a `Tool`, and a call's JSON
//! becomes a `Command` run against the shared `Session`. `list_tools`/
//! `call_tool` are implemented directly rather than through rmcp's
//! `#[tool]` macros, whose descriptions must be string literals and so
//! couldn't share that prose.
//!
//! A command's *outcome* — a diagnostic from a bad operation, or a failed
//! `check` — is an MCP tool error (`CallToolResult::error`, `isError:
//! true`), not a protocol-level `McpError`: the call itself worked, it's the
//! architectural result that's bad news. Protocol errors are kept for calls
//! that can't be understood at all (an unknown tool, malformed arguments).

use crate::command;
use crate::session::Session;
use rmcp::model::{
    CallToolRequestParam, CallToolResult, Content, ListToolsResult, PaginatedRequestParam,
    ServerCapabilities, ServerInfo, Tool,
};
use rmcp::service::RequestContext;
use rmcp::{ErrorData as McpError, RoleServer, ServerHandler, ServiceExt};
use std::future::{Future, ready};
use std::sync::{Arc, Mutex};

#[derive(Clone)]
struct GulliverServer {
    session: Arc<Mutex<Session>>,
}

impl GulliverServer {
    fn call(&self, request: CallToolRequestParam) -> Result<CallToolResult, McpError> {
        let spec = command::by_tool(&request.name).ok_or_else(|| {
            McpError::invalid_params(format!("unknown tool {:?}", request.name), None)
        })?;
        let arguments = serde_json::Value::Object(request.arguments.unwrap_or_default());
        let command = (spec.from_json)(arguments).map_err(|e| McpError::invalid_params(e, None))?;
        let mut session = self.session.lock().expect("session lock poisoned");
        Ok(match command.execute(&mut session) {
            Ok(output) => CallToolResult::success(vec![Content::text(output.text())]),
            Err(output) => CallToolResult::error(vec![Content::text(output.text())]),
        })
    }
}

impl ServerHandler for GulliverServer {
    fn get_info(&self) -> ServerInfo {
        ServerInfo {
            instructions: Some(
                "Build an architecture change set one operation at a time: load_schema/\
                 load_model, add_element/add_relationship, delete/retract, check, save. \
                 Loaded files are cached for the session; reload picks up edits on disk. \
                 See `gulliver doc yaml-model` for what each field means."
                    .into(),
            ),
            capabilities: ServerCapabilities::builder().enable_tools().build(),
            ..Default::default()
        }
    }

    fn list_tools(
        &self,
        _request: Option<PaginatedRequestParam>,
        _context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<ListToolsResult, McpError>> + Send + '_ {
        ready(Ok(ListToolsResult {
            tools: command::COMMANDS
                .iter()
                .map(|spec| Tool::new(spec.tool, spec.description, (spec.schema)()))
                .collect(),
            next_cursor: None,
        }))
    }

    fn call_tool(
        &self,
        request: CallToolRequestParam,
        _context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<CallToolResult, McpError>> + Send + '_ {
        ready(self.call(request))
    }
}

/// Runs the MCP stdio server until the client disconnects. The caller
/// (`main.rs`) owns constructing the Tokio runtime.
pub async fn serve() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let server = GulliverServer {
        session: Arc::new(Mutex::new(Session::new())),
    };
    let service = server.serve(rmcp::transport::stdio()).await?;
    service.waiting().await?;
    Ok(())
}
