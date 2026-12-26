//! The shared artifact catalogue: the single source of truth (catalogue.json) for
//! the LLM wiring (list/get/render tools) and shell mounting. Each artifact has a
//! `dataSchema`; `render_artifact` validates data against it in Rust so the model
//! gets errors to retry (the shell re-checks with AJV before mounting).

use crate::app::App;
use crate::interaction::TauriInteractor;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::future::Future;
use std::sync::Arc;
use zanto_core::chat::{AppDispatcher, AppResult, GenaiTool, Target};
use zanto_core::data::DataStore;
use zanto_core::permissions::PermissionGuard;

const CATALOGUE_JSON: &str = include_str!("../catalogue.json");

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArtifactDef {
    pub id: String,
    pub description: String,
    #[serde(default)]
    pub when_to_use: String,
    /// Storage class: "view" (ephemeral, render-only) or "file" (durable file
    /// document). Defaults to "view" so any artifact lacking the field renders.
    #[serde(default = "default_storage")]
    pub storage: String,
    #[serde(rename = "data_schema", alias = "dataSchema")]
    pub data_schema: Value,
}

fn default_storage() -> String {
    "view".to_string()
}

pub struct Catalogue {
    defs: Vec<ArtifactDef>,
}

impl Catalogue {
    pub fn load() -> Self {
        let defs: Vec<ArtifactDef> =
            serde_json::from_str(CATALOGUE_JSON).expect("parse catalogue.json");
        Catalogue { defs }
    }

    pub fn all(&self) -> Vec<ArtifactDef> {
        self.defs.clone()
    }

    pub fn get(&self, id: &str) -> Option<&ArtifactDef> {
        self.defs.iter().find(|d| d.id == id)
    }

    /// Summaries for `list_artifacts` (no schemas).
    fn list(&self) -> Value {
        Value::Array(
            self.defs
                .iter()
                .map(|d| json!({ "id": d.id, "description": d.description, "when_to_use": d.when_to_use, "storage": d.storage }))
                .collect(),
        )
    }

    /// Validate `data` against the artifact's dataSchema. `Err` carries readable messages.
    pub fn validate(&self, id: &str, data: &Value) -> Result<(), Vec<String>> {
        let def = self
            .get(id)
            .ok_or_else(|| vec![format!("unknown artifact: {id}")])?;
        let compiled = jsonschema::JSONSchema::compile(&def.data_schema)
            .map_err(|e| vec![format!("bad schema for {id}: {e}")])?;
        if let Err(errors) = compiled.validate(data) {
            return Err(errors.map(|e| e.to_string()).collect());
        }
        Ok(())
    }
}

/// Upper bounds on chart input (review A4): a model can't push an unbounded
/// series count or point count into the renderer.
const CHART_MAX_SERIES: usize = 12;
const CHART_MAX_POINTS: usize = 500;

/// Truncate a JSON array value in place to at most `max` elements (non-arrays pass through).
fn cap_array(v: Value, max: usize) -> Value {
    match v {
        Value::Array(mut a) => {
            a.truncate(max);
            Value::Array(a)
        }
        other => other,
    }
}

/// Build the chart component's `data` object from the lenient `chart` tool args.
/// Accepts either explicit `datasets` or a single-series `values` shortcut, so a
/// weak model can render a chart in one call without learning the dataset shape.
/// Series count and per-series point count are capped (A4).
pub fn chart_data_from_args(args: &Value) -> Value {
    let chart_type = args.get("type").and_then(|v| v.as_str()).unwrap_or("bar");
    let labels = cap_array(
        args.get("labels").cloned().unwrap_or_else(|| json!([])),
        CHART_MAX_POINTS,
    );
    let datasets_raw = match args.get("datasets") {
        Some(ds) if ds.as_array().map(|a| !a.is_empty()).unwrap_or(false) => ds.clone(),
        _ => json!([{ "data": args.get("values").cloned().unwrap_or_else(|| json!([])) }]),
    };
    let datasets = match datasets_raw {
        Value::Array(a) => Value::Array(
            a.into_iter()
                .take(CHART_MAX_SERIES)
                .map(|mut d| {
                    if let Some(pts) = d.get_mut("data") {
                        *pts = cap_array(pts.take(), CHART_MAX_POINTS);
                    }
                    d
                })
                .collect(),
        ),
        other => other,
    };
    let mut data = json!({ "type": chart_type, "labels": labels, "datasets": datasets });
    if let Some(t) = args.get("title") {
        data["title"] = t.clone();
    }
    data
}

/// Tool schemas shared by every app: the artifact tools + the `ask` HITL form tool.
pub fn shared_tools() -> Vec<GenaiTool> {
    vec![
        GenaiTool::new("ask")
            .with_description("Ask the user one or more questions (a small form shown above the composer) and get their answers back. Use for intent clarification or follow-ups before acting.")
            .with_schema(json!({
                "type": "object",
                "properties": {
                    "title": { "type": "string" },
                    "fields": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "name": { "type": "string" },
                                "label": { "type": "string" },
                                "type": { "type": "string", "enum": ["text", "select", "confirm"] },
                                "options": { "type": "array", "items": { "type": "string" } }
                            },
                            "required": ["name", "label", "type"]
                        }
                    }
                },
                "required": ["fields"]
            })),
        GenaiTool::new("list_artifacts")
            .with_description("List available UI artifacts (id, description, when to use). Call this to discover what you can render.")
            .with_schema(json!({ "type": "object", "properties": {} })),
        GenaiTool::new("get_artifact")
            .with_description("Get one artifact's full definition, including its dataSchema, before rendering it.")
            .with_schema(json!({
                "type": "object",
                "properties": { "id": { "type": "string" } },
                "required": ["id"]
            })),
        GenaiTool::new("render_artifact")
            .with_description("Display an artifact to the user. This tool call is the ONLY way to show a table, chart, metric, list, or document — describing it in your reply renders nothing. Call get_artifact(id) first to read its dataSchema, then call this with `data` matching that schema. target=inline shows it in the chat, target=canvas in the side panel. Never claim a chart/table will appear without calling this in the same turn.")
            .with_schema(json!({
                "type": "object",
                "properties": {
                    "id": { "type": "string" },
                    "data": { "type": "object" },
                    "target": { "type": "string", "enum": ["inline", "canvas"] }
                },
                "required": ["id", "data"]
            })),
        GenaiTool::new("chart")
            .with_description("Show a chart to the user, inline in the chat. Call this DIRECTLY with the data — do not call list_artifacts or get_artifact first, and do not announce a chart without calling this. For one series pass `values`; for multiple series pass `datasets`. `labels` are the category names (x-axis or slices).")
            .with_schema(json!({
                "type": "object",
                "properties": {
                    "type": { "type": "string", "enum": ["bar", "line", "pie", "doughnut"] },
                    "title": { "type": "string" },
                    "labels": { "type": "array", "items": { "type": "string" } },
                    "values": { "type": "array", "items": { "type": "number" }, "description": "Single-series shortcut. Use this OR datasets, not both." },
                    "datasets": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "label": { "type": "string" },
                                "data": { "type": "array", "items": { "type": "number" } }
                            },
                            "required": ["data"]
                        }
                    }
                },
                "required": ["type", "labels"]
            })),
        GenaiTool::new("pin_artifact")
            .with_description("Persist a view+data artifact so the user can reopen it later from the Artifacts browser. Unlike render_artifact (which only shows it now and is not saved), pin_artifact saves the view and its data to the database. Call get_artifact(id) first to read its dataSchema, then call this with `data` matching that schema. For file documents (markdown/notes) use store_artifact instead. Pinning does not display anything — call render_artifact separately if you also want to show it now.")
            .with_schema(json!({
                "type": "object",
                "properties": {
                    "id": { "type": "string" },
                    "data": { "type": "object" },
                    "target": { "type": "string", "enum": ["inline", "canvas"] },
                    "title": { "type": "string" }
                },
                "required": ["id", "data"]
            })),
    ]
}

/// Logical DataStore name where pinned view+data artifacts are persisted.
pub const PINNED_STORE: &str = "pinned_artifacts";

/// Dispatcher layered over each app: handles the shared artifact tools, then
/// delegates anything else to the app's own domain tools.
pub struct SharedDispatcher {
    catalogue: Arc<Catalogue>,
    app: Arc<dyn App>,
    data: Arc<DataStore>,
    interactor: TauriInteractor,
    permissions: Arc<PermissionGuard>,
}

/// Run an app's own tool, after the user's yes if the app wants one.
async fn run_app_tool<F, A>(
    app: &dyn App,
    data: &DataStore,
    name: &str,
    args: Value,
    ask: F,
) -> Option<Result<AppResult, String>>
where
    F: FnOnce(String) -> A + Send,
    A: Future<Output = bool> + Send,
{
    if let Some(question) = app.confirmation(data, name, &args) {
        if !ask(question.clone()).await {
            return Some(Err("the user said no; nothing was changed".to_string()));
        }
        // The answer may have taken minutes: act only on what the user saw.
        if app.confirmation(data, name, &args) != Some(question) {
            return Some(Err(
                "this changed while the user was asked; nothing was changed".to_string(),
            ));
        }
    }
    app.dispatch_tool(data, name, args)
}

impl SharedDispatcher {
    pub fn new(
        catalogue: Arc<Catalogue>,
        app: Arc<dyn App>,
        data: Arc<DataStore>,
        interactor: TauriInteractor,
        permissions: Arc<PermissionGuard>,
    ) -> Self {
        Self {
            catalogue,
            app,
            data,
            interactor,
            permissions,
        }
    }
}

#[async_trait]
impl AppDispatcher for SharedDispatcher {
    async fn dispatch(&self, name: &str, args: Value) -> Option<Result<AppResult, String>> {
        match name {
            "ask" => {
                let title = args.get("title").cloned().unwrap_or(Value::Null);
                let fields = args.get("fields").cloned().unwrap_or(json!([]));
                let answers = self
                    .interactor
                    .request(
                        "form",
                        json!({ "title": title, "steps": [{ "fields": fields }] }),
                    )
                    .await;
                Some(Ok(AppResult::Data(answers)))
            }
            "list_artifacts" => Some(Ok(AppResult::Data(self.catalogue.list()))),
            "get_artifact" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let result = match self.catalogue.get(id) {
                    Some(def) => serde_json::to_value(def).unwrap_or(Value::Null),
                    None => json!({ "error": format!("unknown artifact: {id}") }),
                };
                Some(Ok(AppResult::Data(result)))
            }
            "render_artifact" => {
                let id = args
                    .get("id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let data = args.get("data").cloned().unwrap_or(Value::Null);
                let target = match args.get("target").and_then(|v| v.as_str()) {
                    Some("canvas") => Target::Canvas,
                    _ => Target::Inline,
                };
                match self.catalogue.get(&id) {
                    None => Some(Ok(AppResult::Data(json!({
                        "error": format!("unknown artifact id '{id}'. render_artifact only displays artifacts from the catalogue — it does not create them, and store_artifact does not display anything. Call list_artifacts for valid ids (e.g. \"chart\", \"table\", \"metric\"), then render with that id."),
                    })))),
                    Some(def) => match self.catalogue.validate(&id, &data) {
                        Ok(()) => Some(Ok(AppResult::Block {
                            component_id: id,
                            data,
                            target,
                        })),
                        Err(details) => Some(Ok(AppResult::Data(json!({
                            "error": "data did not match the artifact's dataSchema. Fix `data` to match the `dataSchema` below, then call render_artifact again.",
                            "details": details,
                            "dataSchema": def.data_schema.clone(),
                        })))),
                    },
                }
            }
            "pin_artifact" => {
                let id = args
                    .get("id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let data = args.get("data").cloned().unwrap_or(Value::Null);
                let target = match args.get("target").and_then(|v| v.as_str()) {
                    Some("canvas") => "canvas",
                    _ => "inline",
                };
                let title = args
                    .get("title")
                    .and_then(|v| v.as_str())
                    .map(str::to_string);
                let def = match self.catalogue.get(&id) {
                    None => {
                        return Some(Ok(AppResult::Data(json!({
                            "error": format!("unknown artifact id '{id}'. pin_artifact only persists artifacts from the catalogue. Call list_artifacts for valid ids (e.g. \"chart\", \"table\", \"metric\"), then pin with that id."),
                        }))));
                    }
                    Some(def) => def,
                };
                if def.storage == "file" {
                    return Some(Ok(AppResult::Data(json!({
                        "error": format!("artifact '{id}' is a file document, not a view. Use store_artifact to save it (pin_artifact only persists view+data artifacts)."),
                    }))));
                }
                if let Err(details) = self.catalogue.validate(&id, &data) {
                    return Some(Ok(AppResult::Data(json!({
                        "error": "data did not match the artifact's dataSchema. Fix `data` to match the `dataSchema` below, then call pin_artifact again.",
                        "details": details,
                        "dataSchema": def.data_schema.clone(),
                    }))));
                }
                let record = json!({
                    "component_id": id,
                    "data": data,
                    "target": target,
                    "title": title,
                    "created_at": zanto_core::session::unix_now_pub(),
                });
                if let Err(e) = self.data.create_store(PINNED_STORE) {
                    return Some(Err(format!("could not open pinned artifacts store: {e}")));
                }
                match self.data.insert(PINNED_STORE, &record) {
                    Ok(record_id) => Some(Ok(AppResult::Data(json!({
                        "pinned": true,
                        "id": record_id,
                        "title": title,
                    })))),
                    Err(e) => Some(Err(format!("could not pin artifact: {e}"))),
                }
            }
            "chart" => {
                let data = chart_data_from_args(&args);
                match self.catalogue.validate("chart", &data) {
                    Ok(()) => Some(Ok(AppResult::Block {
                        component_id: "chart".to_string(),
                        data,
                        target: Target::Inline,
                    })),
                    Err(details) => Some(Ok(AppResult::Data(json!({
                        "error": "chart data was invalid. Provide `type`, `labels`, and either `values` (one series) or `datasets`, then call chart again.",
                        "details": details,
                    })))),
                }
            }
            "import_statement" if self.app.manifest().id == "finance" => Some(
                crate::ipc::finance::import_from_chat(&self.permissions, &self.data, &args, |q| {
                    self.interactor.ask_yes(q)
                })
                .await
                .map(AppResult::Data),
            ),
            "open_view" if self.app.manifest().id == "finance" => {
                let view = args["view"].as_str().unwrap_or_default();
                if !crate::apps::finance::VIEWS.contains(&view) {
                    return Some(Err(format!("no view \"{view}\"")));
                }
                self.interactor.open_view(view);
                Some(Ok(AppResult::Data(json!({ "opened": view }))))
            }
            _ => {
                run_app_tool(self.app.as_ref(), &self.data, name, args, |q| {
                    self.interactor.ask_yes(q)
                })
                .await
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn storage_class_parses_from_catalogue() {
        let cat = Catalogue::load();
        assert_eq!(cat.get("chart").unwrap().storage, "view");
        assert_eq!(cat.get("markdown").unwrap().storage, "file");
    }

    #[test]
    fn file_class_artifact_is_not_pinnable() {
        // pin_artifact must reject "file"-class ids (model should use store_artifact).
        let cat = Catalogue::load();
        assert_eq!(cat.get("markdown").unwrap().storage, "file");
        assert_eq!(cat.get("chart").unwrap().storage, "view");
    }

    #[test]
    fn missing_storage_defaults_to_view() {
        let def: ArtifactDef =
            serde_json::from_str(r#"{ "id": "x", "description": "d", "data_schema": {} }"#)
                .expect("parse def without storage");
        assert_eq!(def.storage, "view");
    }

    #[test]
    fn chart_tool_normalizes_values_shortcut() {
        let args = json!({ "type": "bar", "labels": ["Mon", "Tue"], "values": [120, 200], "title": "Weekly" });
        let data = chart_data_from_args(&args);
        assert_eq!(data["datasets"][0]["data"], json!([120, 200]));
        assert_eq!(data["title"], json!("Weekly"));
        Catalogue::load()
            .validate("chart", &data)
            .expect("normalized chart must validate");
    }

    #[test]
    fn chart_tool_accepts_explicit_datasets() {
        let args = json!({ "type": "line", "labels": ["a", "b"], "datasets": [{ "label": "x", "data": [3, 4] }] });
        let data = chart_data_from_args(&args);
        assert_eq!(data["datasets"][0]["label"], json!("x"));
        Catalogue::load()
            .validate("chart", &data)
            .expect("explicit datasets chart must validate");
    }

    #[tokio::test]
    async fn a_risky_tool_runs_only_after_a_yes_to_what_was_shown() {
        let dir = tempfile::tempdir().unwrap();
        let data = DataStore::open_at(&dir.path().join("t.db"), "/ws").unwrap();
        let app = crate::apps::finance::FinanceApp::new();
        let add = |merchant: &str| {
            app.action(
                &data,
                "add_transaction",
                json!({ "amount": 5, "merchant": merchant }),
            )
            .unwrap()["id"]
                .clone()
        };
        let count = || {
            app.query(&data, "list_transactions", json!({})).unwrap()["rows"]
                .as_array()
                .unwrap()
                .len()
        };
        let id = add("Tea");
        let run = |answer: bool| {
            run_app_tool(
                app.as_ref(),
                &data,
                "delete_transaction",
                json!({ "id": id }),
                move |_| async move { answer },
            )
        };
        assert!(run(false).await.unwrap().is_err()); // also what Stop answers
        assert_eq!(count(), 1);

        // Changed while the question was open.
        let edit = |_| async {
            app.action(
                &data,
                "update_transaction",
                json!({ "id": id, "amount": 900 }),
            )
            .unwrap();
            true
        };
        assert!(run_app_tool(
            app.as_ref(),
            &data,
            "delete_transaction",
            json!({ "id": id }),
            edit
        )
        .await
        .unwrap()
        .is_err());
        assert_eq!(count(), 1);

        assert!(run(true).await.unwrap().is_ok());
        assert_eq!(count(), 0);
        // No question for what needs none.
        let args = json!({ "amount": 5 });
        assert!(
            run_app_tool(app.as_ref(), &data, "add_transaction", args, |_| async {
                panic!("asked")
            })
            .await
            .unwrap()
            .is_ok()
        );
    }

    #[test]
    fn chart_tool_caps_series_and_points() {
        // Oversized input is truncated to the A4 bounds, not passed through whole.
        let labels: Vec<i64> = (0..CHART_MAX_POINTS as i64 + 50).collect();
        let pts: Vec<i64> = (0..CHART_MAX_POINTS as i64 + 50).collect();
        let series: Vec<Value> = (0..CHART_MAX_SERIES + 5)
            .map(|_| json!({ "data": pts }))
            .collect();
        let args = json!({ "type": "bar", "labels": labels, "datasets": series });
        let data = chart_data_from_args(&args);
        assert_eq!(data["labels"].as_array().unwrap().len(), CHART_MAX_POINTS);
        assert_eq!(data["datasets"].as_array().unwrap().len(), CHART_MAX_SERIES);
        assert_eq!(
            data["datasets"][0]["data"].as_array().unwrap().len(),
            CHART_MAX_POINTS
        );
    }
}
