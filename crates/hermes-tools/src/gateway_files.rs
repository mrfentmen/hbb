//! File inputs and outputs of connector tools.
//!
//! PARITY: `tools/connectors/gateway/files.py` @ a6d60ed (325 lines, whole module).
//!
//! The model passes a local path wherever a tool takes a file. Before execute, each path is
//! checked with the media-delivery rule, staged through the tool gateway, and PUT to the
//! presigned storage URL; the gateway's descriptor replaces the path. Files a tool returns
//! are downloaded at once into the profile's connector downloads folder, and the model
//! sees `{name, mimetype, path}`. Storage URLs and keys never reach the model or the logs.
//!
//! SEAMS (deferred subsystems this module imports rather than defines):
//! - `tools.connectors.gateway.errors.ToolGatewayError`: carried here as
//!   [`ToolGatewayError`] with the same constructor fields (`code`, `status`,
//!   `request_id`, `retryable`); the envelope parser itself belongs to the
//!   gateway errors port, not this module.
//! - `tools.connectors.gateway.wire`: [`CONNECTOR_FILE_MAX_BYTES`] and
//!   [`execute_error_family`] mirror `wire.py` (`CONNECTOR_FILE_MAX_BYTES`,
//!   `EXECUTE_ERROR_CODES`, `FILE_ERROR_FAMILIES`); the wire models belong to
//!   the gateway wire port.
//! - `tools.connectors.gateway.names`: [`parse_connector_name`] and
//!   [`vendor_slug_candidates`] mirror `names.py` (bounded split, prefixed-vendor
//!   candidate first); the composer lives in the names port.
//! - `tools.connectors.gateway.merge.PlannedCall`: mirrored as [`PlannedCall`]
//!   (`position`, `name`, `connector`, `tool`, `arguments`).
//! - `tools.schema_sanitizer.resolve_local_schema_ref`: mirrored locally as
//!   [`resolve_local_schema_ref`] (percent-decode, JSON-pointer read, `~` escape
//!   check, cycle guard, sibling-merge with referenced-wins).
//! - `gateway.platforms.base.validate_media_delivery_path` +
//!   `gateway.session_context.get_session_env`: the policy check is a seam
//!   ([`set_media_validator_for_tests`], [`set_session_key_override_for_tests`]);
//!   unwired denies (fail-closed) until the gateway platform lands.
//! - `terminal_backends.workspace_paths`: backend name via `TERMINAL_ENV`
//!   ([`set_backend_override_for_tests`]) and path resolution via
//!   [`set_path_resolver_for_tests`] (default: absolute stays, relative joins
//!   `TERMINAL_CWD` or the process cwd).
//! - `hermes_constants.CONNECTOR_DOWNLOADS_SUBDIR` / `get_hermes_home` /
//!   `mkdir_under_hermes_home`: the downloads folder is
//!   `<hermes-home>/downloads/connectors` ([`set_downloads_dir_override_for_tests`]).
//! - `ConnectorClient` (`schemas`, `stage_file`, `put_file`, `get_file`): the
//!   [`GatewayFilesClient`] trait; `get_file` streams into a `FnMut` sink like
//!   upstream's `sink(chunk)` callback.

use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use once_cell::sync::Lazy;
use serde_json::{Map, Value};

/// Upstream `DOWNLOAD_MAX_BYTES` (files.py line 37).
pub const DOWNLOAD_MAX_BYTES: usize = 50 * 1024 * 1024;
/// Upstream `CONNECTOR_FILE_MAX_BYTES` (wire.py line 23); test-mutable like the oracle.
pub const CONNECTOR_FILE_MAX_BYTES: usize = 20 * 1024 * 1024;
/// Upstream `FILE_INPUT_NOTE` (files.py line 38).
pub const FILE_INPUT_NOTE: &str = "Pass a local file path.";

const ARRAY_ITEM: &str = "*";
const MAX_SCHEMA_DEPTH: usize = 32;
const MAX_NAME_CHARS: usize = 150;
const HOST_READABLE_BACKENDS: &[&str] = &["local", "docker"];

// ---------------------------------------------------------------------------
// Gateway error (errors.py constructor surface)
// ---------------------------------------------------------------------------

/// `ToolGatewayError(message, code=..., status=..., request_id=..., retryable=...)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolGatewayError {
    pub message: String,
    pub code: String,
    pub status: Option<i64>,
    pub request_id: Option<String>,
    pub retryable: bool,
}

impl ToolGatewayError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            code: "GATEWAY_ERROR".to_string(),
            status: None,
            request_id: None,
            retryable: false,
        }
    }

    pub fn with_code(message: impl Into<String>, code: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            code: code.into(),
            status: None,
            request_id: None,
            retryable: false,
        }
    }
}

impl std::fmt::Display for ToolGatewayError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ToolGatewayError {}

// ---------------------------------------------------------------------------
// execute_error_family (wire.py)
// ---------------------------------------------------------------------------

const EXECUTE_ERROR_CODES: &[(&str, &str)] = &[
    ("TOOL_NOT_ALLOWED", "product"),
    ("CONNECTION_REQUIRED", "product"),
    ("CONNECTION_EXPIRED", "product"),
    ("ALIAS_REQUIRED", "product"),
    ("ALIAS_UNKNOWN", "product"),
    ("INVALID_ARGUMENTS", "product"),
    ("TOOL_NOT_FOUND", "product"),
    ("PROVIDER_ERROR", "backend"),
    ("PROVIDER_RATE_LIMITED", "backend"),
    ("PROVIDER_TIMEOUT", "backend"),
    ("POLICY_UNAVAILABLE", "backend"),
    ("GATEWAY_ERROR", "backend"),
];

const FILE_ERROR_FAMILIES: &[(&str, &str)] = &[
    ("FILE_NOT_ALLOWED", "product"),
    ("FILE_NOT_FOUND", "product"),
    ("FILE_TOO_LARGE", "product"),
    ("FILE_UPLOAD_FAILED", "backend"),
];

/// Upstream `wire.execute_error_family`: the gateway's family when it sent one,
/// else the table's; `None` for an unknown code.
pub fn execute_error_family(code: &str, family: Option<&str>) -> Option<String> {
    if matches!(family, Some("product" | "backend")) {
        return family.map(str::to_string);
    }
    for (known, fam) in EXECUTE_ERROR_CODES {
        if *known == code {
            return Some((*fam).to_string());
        }
    }
    for (known, fam) in FILE_ERROR_FAMILIES {
        if *known == code {
            return Some((*fam).to_string());
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Connector names (names.py)
// ---------------------------------------------------------------------------

/// Upstream `names.ConnectorName`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorName {
    pub raw: String,
    pub connector: String,
    pub tool: String,
}

/// Upstream `names.parse_connector_name`: bounded split so tool slugs retain underscores.
pub fn parse_connector_name(name: &str) -> Option<ConnectorName> {
    let mut parts = name.splitn(3, "__");
    let prefix = parts.next()?;
    let connector = parts.next()?;
    let tool = parts.next()?;
    if prefix != "connectors" || connector.is_empty() || tool.is_empty() {
        return None;
    }
    Some(ConnectorName {
        raw: name.to_string(),
        connector: connector.to_string(),
        tool: tool.to_string(),
    })
}

/// Upstream `names.vendor_slug_candidates`: stripped conventional prefix before literal slug.
pub fn vendor_slug_candidates(connector: &str, tool: &str) -> Vec<String> {
    vec![format!("{}_{}", connector.to_ascii_uppercase(), tool), tool.to_string()]
}

// ---------------------------------------------------------------------------
// PlannedCall (merge.py)
// ---------------------------------------------------------------------------

/// Upstream `merge.PlannedCall`.
#[derive(Debug, Clone, PartialEq)]
pub struct PlannedCall {
    pub position: usize,
    pub name: String,
    pub connector: String,
    pub tool: String,
    pub arguments: Value,
}

impl PlannedCall {
    pub fn new(
        position: usize,
        name: impl Into<String>,
        connector: impl Into<String>,
        tool: impl Into<String>,
        arguments: Value,
    ) -> Self {
        Self {
            position,
            name: name.into(),
            connector: connector.into(),
            tool: tool.into(),
            arguments,
        }
    }
}

// ---------------------------------------------------------------------------
// Client seam (ConnectorClient surface used by this module)
// ---------------------------------------------------------------------------

/// Staged upload: `{upload_url, headers, descriptor}` (upstream `stage_file` reply minus `expiresAt`).
#[derive(Debug, Clone)]
pub struct StagedFile {
    pub upload_url: String,
    pub headers: Value,
    pub descriptor: Value,
}

/// The `ConnectorClient` surface this module calls. `get_file` streams into `sink`
/// like upstream's `get_file(url, sink, max_bytes)`.
pub trait GatewayFilesClient {
    fn schemas(&self, slugs: &[String]) -> Result<Value, ToolGatewayError>;
    fn stage_file(
        &self,
        toolkit: &str,
        tool: &str,
        filename: &str,
        mimetype: &str,
        size: u64,
    ) -> Result<StagedFile, ToolGatewayError>;
    fn put_file(&self, url: &str, headers: &Value, data: &[u8]) -> Result<(), ToolGatewayError>;
    fn get_file(
        &self,
        url: &str,
        max_bytes: usize,
        sink: &mut dyn FnMut(&[u8]),
    ) -> Result<(), ToolGatewayError>;
}

// ---------------------------------------------------------------------------
// Test seams and globals
// ---------------------------------------------------------------------------

static FILE_INPUTS: Lazy<Mutex<HashMap<String, Vec<Vec<String>>>>> =
    Lazy::new(|| Mutex::new(HashMap::new()));

static BACKEND_OVERRIDE: Lazy<Mutex<Option<String>>> = Lazy::new(|| Mutex::new(None));
static PATH_RESOLVER: Lazy<Mutex<Option<Arc<PathResolver>>>> = Lazy::new(|| Mutex::new(None));
static MEDIA_VALIDATOR: Lazy<Mutex<Option<Arc<MediaValidator>>>> = Lazy::new(|| Mutex::new(None));
static SESSION_KEY_OVERRIDE: Lazy<Mutex<Option<String>>> = Lazy::new(|| Mutex::new(None));
static DOWNLOADS_OVERRIDE: Lazy<Mutex<Option<PathBuf>>> = Lazy::new(|| Mutex::new(None));
static MAX_BYTES_OVERRIDE: Lazy<Mutex<Option<usize>>> = Lazy::new(|| Mutex::new(None));

/// `(raw, task_id) -> absolute host path` (upstream `_resolve_path_for_task`).
pub type PathResolver = dyn Fn(&str, &str) -> String + Send + Sync;
/// `(candidate, session_key) -> allowed absolute path or None` (upstream policy).
pub type MediaValidator = dyn Fn(&str, &str) -> Option<String> + Send + Sync;

/// Recorded file-input argument paths for `name` (upstream `_FILE_INPUTS[name]`).
pub fn file_input_paths(name: &str) -> Vec<Vec<String>> {
    FILE_INPUTS.lock().unwrap().get(name).cloned().unwrap_or_default()
}

/// Clear the recorded file-input cache (tests; mirrors the oracle's fixture reset).
pub fn clear_file_inputs_for_tests() {
    FILE_INPUTS.lock().unwrap().clear();
}

/// Upstream `CONNECTOR_FILE_MAX_BYTES` with the oracle's monkeypatch seam.
pub fn connector_file_max_bytes() -> usize {
    MAX_BYTES_OVERRIDE.lock().unwrap().unwrap_or(CONNECTOR_FILE_MAX_BYTES)
}

/// Oracle seam: `monkeypatch.setattr(files, "CONNECTOR_FILE_MAX_BYTES", n)`.
pub fn set_connector_file_max_bytes_for_tests(bytes: Option<usize>) {
    *MAX_BYTES_OVERRIDE.lock().unwrap() = bytes;
}

/// Install (or clear) the terminal-backend override (`TERMINAL_ENV` seam).
pub fn set_backend_override_for_tests(backend: Option<String>) {
    *BACKEND_OVERRIDE.lock().unwrap() = backend;
}

/// Install (or clear) the `_resolve_path_for_task` seam.
pub fn set_path_resolver_for_tests(resolver: Option<Arc<PathResolver>>) {
    *PATH_RESOLVER.lock().unwrap() = resolver;
}

/// Install (or clear) the `validate_media_delivery_path` seam. Unwired denies.
pub fn set_media_validator_for_tests(validator: Option<Arc<MediaValidator>>) {
    *MEDIA_VALIDATOR.lock().unwrap() = validator;
}

/// Install (or clear) the `HERMES_SESSION_KEY` override seam.
pub fn set_session_key_override_for_tests(key: Option<String>) {
    *SESSION_KEY_OVERRIDE.lock().unwrap() = key;
}

/// Install (or clear) the connector downloads folder override.
pub fn set_downloads_dir_override_for_tests(dir: Option<PathBuf>) {
    *DOWNLOADS_OVERRIDE.lock().unwrap() = dir;
}

fn session_key() -> String {
    if let Some(key) = SESSION_KEY_OVERRIDE.lock().unwrap().clone() {
        return key;
    }
    std::env::var("HERMES_SESSION_KEY").unwrap_or_default()
}

fn terminal_backend() -> String {
    if let Some(backend) = BACKEND_OVERRIDE.lock().unwrap().clone() {
        return backend;
    }
    std::env::var("TERMINAL_ENV")
        .unwrap_or_else(|_| "local".to_string())
        .trim()
        .to_lowercase()
}

fn resolve_task_path(raw: &str, task_id: &str) -> String {
    if let Some(resolver) = PATH_RESOLVER.lock().unwrap().clone() {
        return resolver(raw, task_id);
    }
    let path = Path::new(raw);
    if path.is_absolute() {
        return raw.to_string();
    }
    if let Ok(cwd) = std::env::var("TERMINAL_CWD") {
        if !cwd.trim().is_empty() {
            let base = Path::new(&cwd);
            return base.join(path).to_string_lossy().into_owned();
        }
    }
    std::env::current_dir()
        .map(|base| base.join(path).to_string_lossy().into_owned())
        .unwrap_or_else(|_| raw.to_string())
}

fn validate_media_path(candidate: &str, key: &str) -> Option<String> {
    MEDIA_VALIDATOR
        .lock()
        .unwrap()
        .clone()
        .and_then(|validator| validator(candidate, key))
}

fn downloads_folder() -> PathBuf {
    if let Some(dir) = DOWNLOADS_OVERRIDE.lock().unwrap().clone() {
        return dir;
    }
    hermes_constants::home::get_hermes_home()
        .join("downloads")
        .join("connectors")
}

// ---------------------------------------------------------------------------
// FileInputError
// ---------------------------------------------------------------------------

/// Upstream `files.FileInputError`: a file input refused before execute; nothing ran.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileInputError {
    pub code: String,
    pub message: String,
    pub hint: Option<String>,
}

impl FileInputError {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            hint: None,
        }
    }

    pub fn with_hint(
        code: impl Into<String>,
        message: impl Into<String>,
        hint: impl Into<String>,
    ) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            hint: Some(hint.into()),
        }
    }

    /// Upstream `FileInputError.result`: the call's error entry in execute-error shape.
    pub fn result(&self) -> Value {
        let mut error = Map::new();
        error.insert("code".to_string(), Value::String(self.code.clone()));
        error.insert("message".to_string(), Value::String(self.message.clone()));
        if let Some(family) = execute_error_family(&self.code, None) {
            error.insert("family".to_string(), Value::String(family));
        }
        if let Some(hint) = &self.hint {
            error.insert("hint".to_string(), Value::String(hint.clone()));
        }
        let mut out = Map::new();
        out.insert("data".to_string(), Value::Null);
        out.insert("error".to_string(), Value::Object(error));
        Value::Object(out)
    }
}

impl std::fmt::Display for FileInputError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for FileInputError {}

// ---------------------------------------------------------------------------
// Schemas: what the model sees, and where the file inputs are
// ---------------------------------------------------------------------------

/// Upstream `files.model_parameters`: the tool's parameters as the model sees them
/// (file inputs become path strings); records the file-input paths for `name`.
pub fn model_parameters(name: &str, input_schema: &Value) -> Value {
    let Value::Object(_) = input_schema else {
        return Value::Object(Map::new());
    };
    let mut paths: Vec<Vec<String>> = Vec::new();
    collect_file_paths(input_schema, input_schema, &mut Vec::new(), 0, &mut paths);
    let mut seen = HashSet::new();
    let mut deduped: Vec<Vec<String>> = Vec::new();
    for path in paths {
        let key = path.join("\u{0}");
        if seen.insert(key) {
            deduped.push(path);
        }
    }
    FILE_INPUTS.lock().unwrap().insert(name.to_string(), deduped);
    as_model_schema(input_schema)
}

fn as_model_schema(node: &Value) -> Value {
    if let Value::Array(items) = node {
        return Value::Array(items.iter().map(as_model_schema).collect());
    }
    let Value::Object(map) = node else {
        return node.clone();
    };
    if map.get("file_uploadable").is_some_and(|v| *v == Value::Bool(true)) {
        let description = map
            .get("description")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let text = if description.is_empty() {
            FILE_INPUT_NOTE.to_string()
        } else {
            format!("{description} {FILE_INPUT_NOTE}")
        };
        let mut out = Map::new();
        out.insert("type".to_string(), Value::String("string".to_string()));
        out.insert("description".to_string(), Value::String(text));
        return Value::Object(out);
    }
    let mut out = Map::new();
    for (key, value) in map {
        out.insert(key.clone(), as_model_schema(value));
    }
    Value::Object(out)
}

fn collect_file_paths(
    node: &Value,
    root: &Value,
    path: &mut Vec<String>,
    depth: usize,
    out: &mut Vec<Vec<String>>,
) {
    if depth > MAX_SCHEMA_DEPTH {
        return;
    }
    let Value::Object(_) = node else {
        return;
    };
    let resolved = resolve_local_schema_ref(node, root);
    let Value::Object(map) = &resolved else {
        return;
    };
    if map.get("file_uploadable").is_some_and(|v| *v == Value::Bool(true)) {
        out.push(path.clone());
        return;
    }
    for branch in ["anyOf", "oneOf", "allOf"] {
        if let Some(Value::Array(options)) = map.get(branch) {
            for option in options {
                collect_file_paths(option, root, path, depth + 1, out);
            }
        }
    }
    if let Some(Value::Object(properties)) = map.get("properties") {
        for (key, child) in properties {
            path.push(key.clone());
            collect_file_paths(child, root, path, depth + 1, out);
            path.pop();
        }
    }
    if let Some(items) = map.get("items") {
        path.push(ARRAY_ITEM.to_string());
        collect_file_paths(items, root, path, depth + 1, out);
        path.pop();
    }
}

// ---------------------------------------------------------------------------
// resolve_local_schema_ref (schema_sanitizer.py)
// ---------------------------------------------------------------------------

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && index + 2 < bytes.len()
            && bytes[index + 1].is_ascii_hexdigit()
            && bytes[index + 2].is_ascii_hexdigit()
        {
            let hex = &input[index + 1..index + 3];
            if let Ok(byte) = u8::from_str_radix(hex, 16) {
                out.push(byte);
                index += 3;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn is_pointer_index(token: &str) -> bool {
    if token == "0" {
        return true;
    }
    !token.is_empty()
        && token.as_bytes()[0] != b'0'
        && token.bytes().all(|b| b.is_ascii_digit())
}

fn has_bad_pointer_escape(token: &str) -> bool {
    let chars: Vec<char> = token.chars().collect();
    let mut index = 0;
    while index < chars.len() {
        if chars[index] == '~' {
            match chars.get(index + 1) {
                Some('0') | Some('1') => index += 2,
                _ => return true,
            }
        } else {
            index += 1;
        }
    }
    false
}

/// Upstream `schema_sanitizer.resolve_local_schema_ref` for dispatch-time decisions.
pub fn resolve_local_schema_ref(schema: &Value, root: &Value) -> Value {
    let mut seen = HashSet::new();
    resolve_ref_inner(schema, root, &mut seen)
}

fn resolve_ref_inner(schema: &Value, root: &Value, seen: &mut HashSet<String>) -> Value {
    let (Value::Object(map), Value::Object(_)) = (schema, root) else {
        return schema.clone();
    };
    let Some(reference) = map.get("$ref").and_then(|v| v.as_str()) else {
        return schema.clone();
    };
    if !reference.starts_with('#') {
        return schema.clone();
    }
    let pointer = percent_decode(&reference[1..]);
    if !pointer.is_empty() && !pointer.starts_with('/') {
        return schema.clone();
    }
    if !seen.insert(reference.to_string()) {
        return schema.clone();
    }
    let mut target = root.clone();
    for raw_token in pointer.split('/').skip(1) {
        if has_bad_pointer_escape(raw_token) {
            return schema.clone();
        }
        let token = raw_token.replace("~1", "/").replace("~0", "~");
        if let Value::Object(obj) = &target {
            if let Some(next) = obj.get(&token) {
                target = next.clone();
                continue;
            }
            return schema.clone();
        }
        if let Value::Array(items) = &target {
            if is_pointer_index(&token) {
                if let Ok(index) = token.parse::<usize>() {
                    if index < items.len() {
                        target = items[index].clone();
                        continue;
                    }
                }
            }
            return schema.clone();
        }
        return schema.clone();
    }
    if !matches!(target, Value::Object(_)) {
        return target;
    }
    let resolved = resolve_ref_inner(&target, root, seen);
    let siblings: Vec<(String, Value)> = map
        .iter()
        .filter(|(key, _)| *key != "$ref")
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    if siblings.is_empty() || !matches!(resolved, Value::Object(_)) {
        return resolved;
    }
    let Value::Object(mut combined) = resolved else {
        return schema.clone();
    };
    for (key, value) in siblings {
        combined.entry(key).or_insert(value);
    }
    Value::Object(combined)
}

// ---------------------------------------------------------------------------
// Execute: stage every path at a file input
// ---------------------------------------------------------------------------

fn known_file_inputs(client: &dyn GatewayFilesClient, plan: &PlannedCall) -> Vec<Vec<String>> {
    if let Some(paths) = FILE_INPUTS.lock().unwrap().get(&plan.name).cloned() {
        return paths;
    }
    let Some(parsed) = parse_connector_name(&plan.name) else {
        return Vec::new();
    };
    let candidates = vendor_slug_candidates(&parsed.connector, &parsed.tool);
    let reply = match client.schemas(&candidates) {
        Ok(reply) => reply,
        Err(exc) => {
            log::warn!(
                "connector {}: schema fetch for file inputs failed ({}); executing without staging",
                plan.name,
                exc.code
            );
            return Vec::new();
        }
    };
    let schemas = reply
        .get("schemas")
        .and_then(|v| v.as_object())
        .cloned()
        .unwrap_or_default();
    let mut schema = Value::Object(Map::new());
    for slug in &candidates {
        if let Some(candidate) = schemas.get(slug) {
            if candidate.is_object() {
                schema = candidate.clone();
                break;
            }
        }
    }
    let input_schema = schema
        .get("input_schema")
        .cloned()
        .unwrap_or_else(|| Value::Object(Map::new()));
    model_parameters(&plan.name, &input_schema);
    FILE_INPUTS
        .lock()
        .unwrap()
        .get(&plan.name)
        .cloned()
        .unwrap_or_default()
}

/// Upstream `files.stage_inputs`: `plan` with each file-input path replaced by a
/// staged descriptor. Raises `FileInputError` when a path is refused or a stage fails.
pub fn stage_inputs(
    client: &dyn GatewayFilesClient,
    plan: &PlannedCall,
    task_id: Option<&str>,
) -> Result<PlannedCall, FileInputError> {
    if !has_text(&plan.arguments) {
        return Ok(plan.clone());
    }
    let paths = known_file_inputs(client, plan);
    if paths.is_empty() {
        return Ok(plan.clone());
    }
    let mut arguments = plan.arguments.clone();
    let mut staged: HashSet<String> = HashSet::new();
    for path in &paths {
        let mut stager = |raw: String| stage_one(client, plan, &raw, task_id);
        arguments = substitute(&arguments, path, &mut stager, &mut staged, path)?;
    }
    Ok(PlannedCall {
        position: plan.position,
        name: plan.name.clone(),
        connector: plan.connector.clone(),
        tool: plan.tool.clone(),
        arguments,
    })
}

fn has_text(value: &Value) -> bool {
    match value {
        Value::String(_) => true,
        Value::Object(map) => map.values().any(has_text),
        Value::Array(items) => items.iter().any(has_text),
        _ => false,
    }
}

fn substitute(
    value: &Value,
    path: &[String],
    stage: &mut dyn FnMut(String) -> Result<Value, FileInputError>,
    staged: &mut HashSet<String>,
    full: &[String],
) -> Result<Value, FileInputError> {
    if path.is_empty() {
        if let Value::String(raw) = value {
            let staged_value = stage(raw.clone())?;
            staged.insert(full.join("\u{0}"));
            return Ok(staged_value);
        }
        if let Value::Object(map) = value {
            if map.contains_key("s3key") {
                if staged.contains(&full.join("\u{0}")) {
                    return Ok(value.clone());
                }
                return Err(FileInputError::with_hint(
                    "FILE_NOT_ALLOWED",
                    "File inputs take a local file path, not a storage descriptor.",
                    "Pass the path of the local file to send.",
                ));
            }
        }
        return Ok(value.clone());
    }
    let (head, rest) = (&path[0], &path[1..]);
    if head == ARRAY_ITEM {
        if let Value::Array(items) = value {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(substitute(item, rest, stage, staged, full)?);
            }
            return Ok(Value::Array(out));
        }
        return Ok(value.clone());
    }
    if let Value::Object(map) = value {
        if let Some(child) = map.get(head) {
            let replaced = substitute(child, rest, stage, staged, full)?;
            let mut out = map.clone();
            out.insert(head.clone(), replaced);
            return Ok(Value::Object(out));
        }
    }
    Ok(value.clone())
}

fn stage_one(
    client: &dyn GatewayFilesClient,
    plan: &PlannedCall,
    raw: &str,
    task_id: Option<&str>,
) -> Result<Value, FileInputError> {
    let path = readable_file(raw, task_id)?;
    let data = read_bytes(raw, &path)?;
    let name = Path::new(&path)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.clone());
    let name = if name.chars().count() > 255 {
        name.chars().skip(name.chars().count() - 255).collect()
    } else {
        name
    };
    let mimetype = guess_mimetype(&name);
    let staged = match client.stage_file(
        &plan.connector.to_lowercase(),
        &plan.tool,
        &name,
        &mimetype,
        data.len() as u64,
    ) {
        Ok(staged) => staged,
        Err(exc) => {
            if exc.code == "TOOL_NOT_ALLOWED" {
                return Err(FileInputError::new("TOOL_NOT_ALLOWED", exc.message));
            }
            return Err(FileInputError::new(
                "FILE_UPLOAD_FAILED",
                format!("The tool gateway could not stage {name}: {exc}"),
            ));
        }
    };
    if let Err(exc) = client.put_file(&staged.upload_url, &staged.headers, &data) {
        return Err(FileInputError::new(
            "FILE_UPLOAD_FAILED",
            format!("Uploading {name} to storage failed: {exc}"),
        ));
    }
    Ok(staged.descriptor)
}

fn readable_file(raw: &str, task_id: Option<&str>) -> Result<String, FileInputError> {
    let candidate = backend_path(raw, task_id)?;
    if let Some(allowed) = validate_media_path(&candidate, &session_key()) {
        return Ok(allowed);
    }
    if !Path::new(&candidate).is_file() {
        return Err(FileInputError::with_hint(
            "FILE_NOT_FOUND",
            format!("{raw} is not a regular file on this machine."),
            "Pass the path of an existing file.",
        ));
    }
    Err(FileInputError::with_hint(
        "FILE_NOT_ALLOWED",
        format!("{raw} may not leave this machine: the file-sending policy refuses it."),
        "Files under the Hermes downloads and cache folders, or a folder listed in \
         gateway.media_delivery_allow_dirs, can be sent.",
    ))
}

fn backend_path(raw: &str, task_id: Option<&str>) -> Result<String, FileInputError> {
    let task = task_id.unwrap_or("default");
    let backend = terminal_backend();
    if !HOST_READABLE_BACKENDS.contains(&backend.as_str()) {
        return Err(FileInputError::with_hint(
            "FILE_NOT_ALLOWED",
            format!(
                "Files in the {backend} terminal backend are not on this machine, \
                 so they cannot be sent as a connector file input."
            ),
            "Use a file on this machine, or switch to the local or Docker terminal backend.",
        ));
    }
    Ok(resolve_task_path(raw, task))
}

fn read_bytes(raw: &str, path: &str) -> Result<Vec<u8>, FileInputError> {
    let cap = connector_file_max_bytes();
    let size = std::fs::metadata(path).map(|meta| meta.len()).unwrap_or(0);
    if size > cap as u64 {
        return Err(FileInputError::new(
            "FILE_TOO_LARGE",
            format!(
                "{raw} is {} MiB; connector file inputs are limited to {} MiB.",
                size / (1024 * 1024),
                cap / (1024 * 1024)
            ),
        ));
    }
    let data = std::fs::read(Path::new(path)).map_err(|exc| {
        FileInputError::new(
            "FILE_NOT_FOUND",
            format!("{raw} could not be read: {exc}."),
        )
    })?;
    if data.is_empty() {
        return Err(FileInputError::new("FILE_NOT_FOUND", format!("{raw} is empty.")));
    }
    Ok(data)
}

pub fn guess_mimetype(filename: &str) -> String {
    let extension = filename
        .rfind('.')
        .map(|dot| filename[dot + 1..].to_ascii_lowercase())
        .unwrap_or_default();
    match extension.as_str() {
        "pdf" => "application/pdf",
        "json" => "application/json",
        "txt" | "log" | "md" => "text/plain",
        "csv" => "text/csv",
        "html" | "htm" => "text/html",
        "xml" => "application/xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "mp4" => "video/mp4",
        "zip" => "application/zip",
        _ => "application/octet-stream",
    }
    .to_string()
}

// ---------------------------------------------------------------------------
// Results: save every returned file
// ---------------------------------------------------------------------------

/// Upstream `files.save_outputs`: a successful result with each
/// `{name, mimetype, url}` replaced by `{name, mimetype, path}`,
/// or `{name, mimetype, error}` when the download failed.
pub fn save_outputs(client: &dyn GatewayFilesClient, result: &Value) -> Value {
    let Value::Object(map) = result else {
        return result.clone();
    };
    if !map.get("error").is_none_or(Value::is_null) {
        return result.clone();
    }
    let Some(data) = map.get("data") else {
        return result.clone();
    };
    if data.is_null() {
        return result.clone();
    }
    let mut out = map.clone();
    out.insert("data".to_string(), saved(client, data));
    Value::Object(out)
}

fn saved(client: &dyn GatewayFilesClient, value: &Value) -> Value {
    if let Value::Array(items) = value {
        return Value::Array(items.iter().map(|item| saved(client, item)).collect());
    }
    if let Value::Object(map) = value {
        if is_file_output(value) {
            return download(client, map);
        }
        let mut out = Map::new();
        for (key, item) in map {
            out.insert(key.clone(), saved(client, item));
        }
        return Value::Object(out);
    }
    value.clone()
}

fn is_file_output(value: &Value) -> bool {
    let Value::Object(map) = value else {
        return false;
    };
    let is_text = ["name", "mimetype", "url"]
        .iter()
        .all(|key| map.get(*key).is_some_and(|v| v.is_string()));
    if !is_text {
        return false;
    }
    map.get("url")
        .and_then(|v| v.as_str())
        .is_some_and(|url| url.starts_with("https://") || url.starts_with("http://"))
}

fn download(client: &dyn GatewayFilesClient, file: &Map<String, Value>) -> Value {
    let mut kept = Map::new();
    for (key, value) in file {
        if key != "url" && key != "expiresAt" {
            kept.insert(key.clone(), value.clone());
        }
    }
    let url = file.get("url").and_then(|v| v.as_str()).unwrap_or_default();
    let name = file.get("name").and_then(|v| v.as_str()).unwrap_or("file");
    match fetch_to_downloads(client, url, name) {
        Ok(path) => {
            kept.insert("path".to_string(), Value::String(path));
        }
        Err(exc) => {
            log::warn!("connector file download of {} failed: {}", safe_name(name), exc);
            kept.insert(
                "error".to_string(),
                Value::String(format!("download failed: {exc}")),
            );
        }
    }
    Value::Object(kept)
}

fn fetch_to_downloads(
    client: &dyn GatewayFilesClient,
    url: &str,
    name: &str,
) -> Result<String, String> {
    let folder = downloads_folder();
    std::fs::create_dir_all(&folder).map_err(|exc| exc.to_string())?;
    let mut handle = tempfile::Builder::new()
        .prefix(".partial-")
        .tempfile_in(&folder)
        .map_err(|exc| exc.to_string())?;
    let write_result = (|| {
        client
            .get_file(url, DOWNLOAD_MAX_BYTES, &mut |chunk: &[u8]| {
                let _ = handle.write_all(chunk);
            })
            .map_err(|exc| exc.to_string())?;
        handle.flush().map_err(|exc| exc.to_string())?;
        Ok::<_, String>(())
    })();
    let temp_path = handle.into_temp_path();
    if let Err(exc) = write_result {
        let _ = std::fs::remove_file(&temp_path);
        return Err(exc);
    }
    // Include the failure class only (never the URL, key, or bearer).
    let target = reserve_name(&folder, &safe_name(name)).map_err(|exc| exc.to_string())?;
    std::fs::rename(&temp_path, &target).map_err(|exc| exc.to_string())?;
    Ok(target.to_string_lossy().into_owned())
}

fn reserve_name(folder: &Path, name: &str) -> std::io::Result<PathBuf> {
    let stamp = chrono::Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
    let (stem, suffix) = match name.rfind('.') {
        Some(dot) if dot != 0 => (name[..dot].to_string(), name[dot..].to_string()),
        _ => (name.to_string(), String::new()),
    };
    for attempt in 0..1000 {
        let target = if attempt == 0 {
            folder.join(format!("{stamp}-{name}"))
        } else {
            folder.join(format!("{stamp}-{stem}-{attempt}{suffix}"))
        };
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)
        {
            Ok(_) => return Ok(target),
            Err(exc) if exc.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(exc) => return Err(exc),
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        format!("no free name for {name}"),
    ))
}

/// Upstream `_safe_name`: a basename safe on every OS.
pub fn safe_name(name: &str) -> String {
    let base = name.split(['/', '\\']).next_back().unwrap_or(name);
    let mut cleaned = String::with_capacity(base.len());
    for ch in base.chars() {
        if ch.is_control() || ch == '\u{7f}' || matches!(ch, '<' | '>' | ':' | '"' | '|' | '?' | '*' | '/' | '\\') {
            cleaned.push('_');
        } else {
            cleaned.push(ch);
        }
    }
    let trimmed = cleaned.trim().trim_matches('.').to_string();
    let tail = if trimmed.chars().count() > MAX_NAME_CHARS {
        trimmed
            .chars()
            .skip(trimmed.chars().count() - MAX_NAME_CHARS)
            .collect()
    } else {
        trimmed
    };
    if tail.is_empty() { "file".to_string() } else { tail }
}
