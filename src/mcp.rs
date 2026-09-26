//! The MCP front end over `session::Session` (Roadmap item 7), gated
//! behind the `mcp` Cargo feature — this is the one place `rmcp`/`tokio`
//! are used at all, keeping the rest of the codebase's synchronous build
//! untouched for anyone not using it. One tool per `Session` method; see
//! that module's doc comment for what each operation actually does, and
//! `repl.rs` for the equivalent text front end.
//!
//! A tool call's *outcome* — a diagnostic from a bad operation, or a
//! failed `check` — is reported as an MCP tool error (`CallToolResult::
//! error`, `isError: true`), not a protocol-level `McpError`: the call
//! itself succeeded, it's the architectural result that's bad news, the
//! same distinction `main.rs`/`repl.rs` already draw between "the command
//! ran" and "what it found."

use crate::render_yaml;
use crate::session::{SchemaLabel, Session};
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::tool::Parameters;
use rmcp::model::{CallToolResult, Content, ServerCapabilities, ServerInfo};
use rmcp::{
    ErrorData as McpError, ServerHandler, ServiceExt, schemars, tool, tool_handler, tool_router,
};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct LoadModelParams {
    path: String,
    /// Makes this import reachable as `label:id` from `source:`/`target:`/
    /// `retract:` without sharing its namespace. Omit for an unlabeled
    /// import (the shared-namespace bare-id convention).
    #[serde(default)]
    label: Option<String>,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct LoadSchemaParams {
    path: String,
    /// Either the literal string `"default"` (exactly one schema must be)
    /// or a custom label this change set chooses for it.
    label: String,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct AddElementParams {
    id: String,
    /// Bare (resolves under the current default schema) or `label:Name`.
    type_name: String,
    #[serde(default)]
    properties: Option<BTreeMap<String, Vec<String>>>,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct AddRelationshipParams {
    id: String,
    type_name: String,
    /// Bare (this change set's own namespace) or `label:id` (a labeled import).
    source: String,
    /// Same resolution rule as `source`.
    target: String,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct IdParams {
    id: String,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct LabelParams {
    label: String,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct NamespaceParams {
    namespace: String,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct PathParams {
    path: String,
}

#[derive(Clone)]
struct GulliverServer {
    session: Arc<Mutex<Session>>,
    tool_router: ToolRouter<Self>,
}

impl GulliverServer {
    fn new() -> Self {
        Self {
            session: Arc::new(Mutex::new(Session::new())),
            tool_router: Self::tool_router(),
        }
    }
}

fn ok(text: impl Into<String>) -> Result<CallToolResult, McpError> {
    Ok(CallToolResult::success(vec![Content::text(text.into())]))
}

fn err(text: impl Into<String>) -> Result<CallToolResult, McpError> {
    Ok(CallToolResult::error(vec![Content::text(text.into())]))
}

#[tool_router]
impl GulliverServer {
    #[tool(description = "Load a model file, composing its data into the change set via imports:")]
    fn load_model(
        &self,
        Parameters(LoadModelParams { path, label }): Parameters<LoadModelParams>,
    ) -> Result<CallToolResult, McpError> {
        let mut session = self.session.lock().unwrap();
        match session.load_model(Path::new(&path), label.as_deref()) {
            Ok(()) => ok("loaded"),
            Err(diagnostic) => err(diagnostic.message),
        }
    }

    #[tool(description = "Load a schema file, adding it to schemas:")]
    fn load_schema(
        &self,
        Parameters(LoadSchemaParams { path, label }): Parameters<LoadSchemaParams>,
    ) -> Result<CallToolResult, McpError> {
        let mut session = self.session.lock().unwrap();
        let label = if label == "default" {
            SchemaLabel::Default
        } else {
            SchemaLabel::Named(label)
        };
        match session.load_schema(Path::new(&path), label) {
            Ok(()) => ok("loaded"),
            Err(diagnostic) => err(diagnostic.message),
        }
    }

    #[tool(description = "Add an element to the change set")]
    fn add_element(
        &self,
        Parameters(AddElementParams {
            id,
            type_name,
            properties,
        }): Parameters<AddElementParams>,
    ) -> Result<CallToolResult, McpError> {
        let mut session = self.session.lock().unwrap();
        match session.add_element(&id, &type_name, properties.unwrap_or_default()) {
            Ok(()) => ok("added"),
            Err(diagnostic) => err(diagnostic.message),
        }
    }

    #[tool(description = "Add a relationship to the change set")]
    fn add_relationship(
        &self,
        Parameters(AddRelationshipParams {
            id,
            type_name,
            source,
            target,
        }): Parameters<AddRelationshipParams>,
    ) -> Result<CallToolResult, McpError> {
        let mut session = self.session.lock().unwrap();
        match session.add_relationship(&id, &type_name, &source, &target) {
            Ok(()) => ok("added"),
            Err(diagnostic) => err(diagnostic.message),
        }
    }

    #[tool(
        description = "Delete a session-added element or relationship by id (not something from an imported model — use retract for that)"
    )]
    fn delete(
        &self,
        Parameters(IdParams { id }): Parameters<IdParams>,
    ) -> Result<CallToolResult, McpError> {
        let mut session = self.session.lock().unwrap();
        match session.delete(&id) {
            Ok(()) => ok("deleted"),
            Err(diagnostic) => err(diagnostic.message),
        }
    }

    #[tool(
        description = "Retract an id from the loaded import closure (bare, or label:id for a labeled import)"
    )]
    fn retract(
        &self,
        Parameters(IdParams { id }): Parameters<IdParams>,
    ) -> Result<CallToolResult, McpError> {
        let mut session = self.session.lock().unwrap();
        match session.retract(&id) {
            Ok(()) => ok("retracted"),
            Err(diagnostic) => err(diagnostic.message),
        }
    }

    #[tool(
        description = "Change which loaded schema is the default (bare type: references resolve against it)"
    )]
    fn use_default(
        &self,
        Parameters(LabelParams { label }): Parameters<LabelParams>,
    ) -> Result<CallToolResult, McpError> {
        let mut session = self.session.lock().unwrap();
        match session.use_default(&label) {
            Ok(()) => ok("default changed"),
            Err(diagnostic) => err(diagnostic.message),
        }
    }

    #[tool(description = "Set this change set's own id")]
    fn set_id(
        &self,
        Parameters(IdParams { id }): Parameters<IdParams>,
    ) -> Result<CallToolResult, McpError> {
        self.session.lock().unwrap().set_id(&id);
        ok("id set")
    }

    #[tool(description = "Set this change set's own namespace")]
    fn set_namespace(
        &self,
        Parameters(NamespaceParams { namespace }): Parameters<NamespaceParams>,
    ) -> Result<CallToolResult, McpError> {
        self.session.lock().unwrap().set_namespace(&namespace);
        ok("namespace set")
    }

    #[tool(
        description = "Show the change set's current state: schemas, imports, counts, retractions"
    )]
    fn list(&self) -> Result<CallToolResult, McpError> {
        let session = self.session.lock().unwrap();
        ok(render_yaml(&session.list()))
    }

    #[tool(
        description = "Show the change set's full current content as YAML (all elements/relationships) — exactly what `save` would write"
    )]
    fn show(&self) -> Result<CallToolResult, McpError> {
        let session = self.session.lock().unwrap();
        match session.show() {
            Ok(yaml) => ok(yaml),
            Err(diagnostics) => err(render_yaml(&diagnostics)),
        }
    }

    #[tool(
        description = "Show a schema's own declared content (classes, properties, relationship types, enums) as YAML — path takes a file path, or the label a schema was already load_schema'd under this session"
    )]
    fn describe_schema(
        &self,
        Parameters(PathParams { path }): Parameters<PathParams>,
    ) -> Result<CallToolResult, McpError> {
        let session = self.session.lock().unwrap();
        match session.describe_schema(&path) {
            Ok(yaml) => ok(yaml),
            Err(diagnostic) => err(diagnostic.message),
        }
    }

    #[tool(
        description = "Show a model's own declared content (elements/relationships, not resolving its own imports) as YAML — path takes a file path, or the label a model was already load_model'd under this session"
    )]
    fn describe_model(
        &self,
        Parameters(PathParams { path }): Parameters<PathParams>,
    ) -> Result<CallToolResult, McpError> {
        let session = self.session.lock().unwrap();
        match session.describe_model(&path) {
            Ok(yaml) => ok(yaml),
            Err(diagnostic) => err(diagnostic.message),
        }
    }

    #[tool(
        description = "Show one element or relationship's own declaration as YAML — a bare id from this session's own state, label:id from a labeled import's own file"
    )]
    fn describe_id(
        &self,
        Parameters(IdParams { id }): Parameters<IdParams>,
    ) -> Result<CallToolResult, McpError> {
        let session = self.session.lock().unwrap();
        match session.describe_id(&id) {
            Ok(yaml) => ok(yaml),
            Err(diagnostic) => err(diagnostic.message),
        }
    }

    #[tool(description = "Check the change set as it stands right now")]
    fn check(&self) -> Result<CallToolResult, McpError> {
        let mut session = self.session.lock().unwrap();
        match session.check() {
            Ok(summary) => ok(render_yaml(&summary)),
            Err(diagnostics) => err(render_yaml(&diagnostics)),
        }
    }

    #[tool(description = "Save the change set to a YAML file at the given path")]
    fn save(
        &self,
        Parameters(PathParams { path }): Parameters<PathParams>,
    ) -> Result<CallToolResult, McpError> {
        let session = self.session.lock().unwrap();
        match session.save(Path::new(&path)) {
            Ok(()) => ok(format!("saved {path}")),
            Err(diagnostics) => err(render_yaml(&diagnostics)),
        }
    }
}

#[tool_handler]
impl ServerHandler for GulliverServer {
    fn get_info(&self) -> ServerInfo {
        ServerInfo {
            instructions: Some(
                "Build an architecture change set one operation at a time: load_schema/\
                 load_model, add_element/add_relationship, delete/retract, check, save. \
                 See `gulliver doc yaml-model` for what each field means."
                    .into(),
            ),
            capabilities: ServerCapabilities::builder().enable_tools().build(),
            ..Default::default()
        }
    }
}

/// Runs the MCP stdio server until the client disconnects. The caller
/// (`main.rs`) owns constructing the Tokio runtime — this function is the
/// only place `rmcp`/async are actually used, everything else in this
/// crate stays synchronous.
pub async fn serve() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let service = GulliverServer::new()
        .serve(rmcp::transport::stdio())
        .await?;
    service.waiting().await?;
    Ok(())
}
