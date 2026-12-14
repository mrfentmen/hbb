//! Fill AcroForm fields from a UTF-8 JSON file; optionally flatten.
//!
//! PARITY: `skills/productivity/pdf/scripts/pdf_fill_form.py` @ a6d60ed
//! (113 LOC, ported 1:1 for observable behavior).
//!
//! Upstream parses a positional `pdf`, required `--fields-json` (flat JSON
//! object: text fields as strings, checkboxes as booleans or an explicit
//! on-state name like `"/Yes"`, radio/dropdown as the export value string),
//! required `-o/--output`, `--flatten`, and `--password`; imports `pypdf`;
//! refuses encrypted input without a working password (exit 3); warns on
//! stderr for JSON keys missing from the form but still exits 0; normalizes
//! checkbox booleans to the field's actual on-state name (first `_States_`
//! entry that is not `"/Off"`, default `"/Yes"`); when `--flatten` bakes the
//! fields the JSON leaves out with their current `/V` values, sets update
//! flags to 1, merges appearances into page content, then removes widget
//! annotations and the `/AcroForm` dictionary; otherwise sets
//! `NeedAppearances`; writes the output file; and prints
//! `{"output": ..., "filled": sorted(fill), "skipped": missing,
//! "flattened": bool}`.
//!
//! DOCUMENTED DIVERGENCE: `Cargo.toml` is frozen and carries no PDF crate, so
//! the byte-level work (`PdfReader`/`PdfWriter`/`get_fields`/
//! `update_page_form_field_values`/`write`) is the caller's job behind
//! [`PdfFillFormBackend`]. This module owns everything around it: request
//! validation, the exact stderr messages, exit codes, missing-field order,
//! Python list-repr warning shape, checkbox on-state resolution, flatten
//! bake rules, update flags, appearance/widget decisions, field-value JSON
//! parsing, and the result JSON. Field-name ordering follows the JSON
//! document order for `skipped` and sorted order for `filled`, matching
//! upstream (`missing` in `values` order, `filled` via `sorted`).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;

/// Process exit code on success.
pub const EXIT_SUCCESS: i32 = 0;
/// Process exit code when `pypdf` is not importable (or CLI usage is wrong).
pub const EXIT_MISSING_DEPENDENCY: i32 = 2;
/// Process exit code when the input PDF is encrypted and no working
/// password was given.
pub const EXIT_ENCRYPTED_INPUT: i32 = 3;

/// Exact stderr line when `pypdf` cannot be imported.
pub const MISSING_PYPDF_MESSAGE: &str = "Missing dependency: 'pypdf' is not importable here; rerun with the documents interpreter $PY from the pdf skill's Prerequisites setup block";

/// Exact stderr line when the input is encrypted without a working password.
pub const ENCRYPTED_MESSAGE: &str = "Error: input is encrypted; pass --password";

/// Validated fill request: positional input, required fields-JSON and
/// output paths, flatten flag, optional password for encrypted input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FillRequest {
    pub pdf: String,
    pub fields_json: String,
    pub output: String,
    pub flatten: bool,
    pub password: Option<String>,
}

/// Typed validation failure for [`validate_request`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FillRequestError {
    /// The positional `pdf` was missing or empty.
    MissingInput,
    /// `--fields-json` was missing or empty (upstream marks it required).
    MissingFieldsJson,
    /// `-o/--output` was missing or empty (upstream marks it required).
    MissingOutput,
}

impl FillRequestError {
    /// Upstream process exit code: every request failure exits 2.
    pub const fn exit_code(&self) -> i32 {
        EXIT_MISSING_DEPENDENCY
    }
}

impl fmt::Display for FillRequestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingInput => f.write_str("input PDF path is required"),
            Self::MissingFieldsJson => f.write_str("--fields-json is required"),
            Self::MissingOutput => f.write_str("output path is required (-o/--output)"),
        }
    }
}

impl std::error::Error for FillRequestError {}

/// Validate raw CLI values into a [`FillRequest`].
pub fn validate_request(
    pdf: &str,
    fields_json: &str,
    output: &str,
    flatten: bool,
    password: Option<&str>,
) -> Result<FillRequest, FillRequestError> {
    if pdf.is_empty() {
        return Err(FillRequestError::MissingInput);
    }
    if fields_json.is_empty() {
        return Err(FillRequestError::MissingFieldsJson);
    }
    if output.is_empty() {
        return Err(FillRequestError::MissingOutput);
    }
    Ok(FillRequest {
        pdf: pdf.to_string(),
        fields_json: fields_json.to_string(),
        output: output.to_string(),
        flatten,
        password: password.map(str::to_string),
    })
}

/// Upstream encrypted-input failure: `reader.is_encrypted` with no password
/// or a password `decrypt` rejects. The message names no path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncryptedInput {
    pub input: String,
}

impl EncryptedInput {
    pub fn exit_code(&self) -> i32 {
        EXIT_ENCRYPTED_INPUT
    }

    pub fn message(&self) -> String {
        ENCRYPTED_MESSAGE.to_string()
    }
}

impl fmt::Display for EncryptedInput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(ENCRYPTED_MESSAGE)
    }
}

impl std::error::Error for EncryptedInput {}

/// Mirror the upstream gate: an encrypted reader with no password, or one
/// whose password fails `decrypt`, exits 3 before fields are read.
/// `decrypt_ok` is the upstream `reader.decrypt(password)` verdict;
/// unencrypted input always passes.
pub fn check_encrypted(
    input: &str,
    encrypted: bool,
    password: Option<&str>,
    decrypt_ok: bool,
) -> Result<(), EncryptedInput> {
    if encrypted && (password.is_none() || !decrypt_ok) {
        return Err(EncryptedInput {
            input: input.to_string(),
        });
    }
    Ok(())
}

/// Requested keys missing from the form, in JSON document order (upstream
/// `missing = [name for name in values if name not in available]`).
pub fn find_missing(available: &HashSet<String>, requested_order: &[String]) -> Vec<String> {
    requested_order
        .iter()
        .filter(|name| !available.contains(name.as_str()))
        .cloned()
        .collect()
}

/// Python `repr` of one string: single quotes, backslash and quote escaped,
/// plus the whitespace escapes `repr` emits. Field names are plain text in
/// practice; this matches the warning shape for anything else.
pub fn python_string_repr(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('\'');
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\'' => out.push_str("\\'"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            _ => out.push(ch),
        }
    }
    out.push('\'');
    out
}

/// Python `repr` of the missing-name list, e.g. `['a', 'b']`.
pub fn python_str_list_repr(names: &[String]) -> String {
    let inner: Vec<String> = names.iter().map(|n| python_string_repr(n)).collect();
    format!("[{}]", inner.join(", "))
}

/// Exact stderr warning for unknown fields:
/// `Warning: fields not found in form, skipped: ['a', 'b']`.
pub fn missing_fields_warning(missing: &[String]) -> String {
    format!(
        "Warning: fields not found in form, skipped: {}",
        python_str_list_repr(missing)
    )
}

/// Checkbox on-state: first `_States_` entry that is not `"/Off"`, else
/// `"/Yes"` (upstream `next((s for s in states if s != "/Off"), "/Yes")`).
pub fn resolve_on_state(states: &[String]) -> &str {
    states
        .iter()
        .find(|s| s.as_str() != "/Off")
        .map(String::as_str)
        .unwrap_or("/Yes")
}

/// Normalize requested values against the form: drop keys absent from
/// `available`, map JSON booleans to the field's on-state name (`true`) or
/// `"/Off"` (`false`), pass every other value through unchanged. Only real
/// JSON booleans coerce; numbers and strings never do.
pub fn normalize_fill(
    requested: &[(String, serde_json::Value)],
    available: &HashSet<String>,
    states_by_field: &HashMap<String, Vec<String>>,
) -> BTreeMap<String, serde_json::Value> {
    let mut fill = BTreeMap::new();
    for (name, value) in requested {
        if !available.contains(name) {
            continue;
        }
        if let Some(flag) = value.as_bool() {
            let on_state = states_by_field
                .get(name)
                .map(|states| resolve_on_state(states))
                .unwrap_or("/Yes");
            let normalized = if flag { on_state } else { "/Off" };
            fill.insert(name.clone(), serde_json::Value::String(normalized.to_string()));
        } else {
            fill.insert(name.clone(), value.clone());
        }
    }
    fill
}

/// Current `/V` values keyed by field name; absent or cleared fields map to
/// `None`/empty and are skipped when baking (upstream
/// `info.get("/V") not in (None, "")`).
pub fn bake_current_values(
    current: &BTreeMap<String, serde_json::Value>,
) -> BTreeMap<String, serde_json::Value> {
    current
        .iter()
        .filter(|(_, value)| {
            !value.is_null() && *value != &serde_json::Value::String(String::new())
        })
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect()
}

/// Fields handed to `update_page_form_field_values`: without `--flatten` the
/// normalized fill only; with `--flatten` the current values baked first so
/// fields the JSON leaves out keep their visible value, then the fill wins.
pub fn compute_to_write(
    current: &BTreeMap<String, serde_json::Value>,
    fill: &BTreeMap<String, serde_json::Value>,
    flatten: bool,
) -> BTreeMap<String, serde_json::Value> {
    if !flatten {
        return fill.clone();
    }
    let mut to_write = bake_current_values(current);
    for (name, value) in fill {
        to_write.insert(name.clone(), value.clone());
    }
    to_write
}

/// Upstream update flags: 1 when flattening, else 0.
pub fn update_flags(flatten: bool) -> u8 {
    if flatten { 1 } else { 0 }
}

/// Flattening removes widget annotations and the `/AcroForm` dictionary.
pub fn should_remove_widgets(flatten: bool) -> bool {
    flatten
}

/// Without flattening, a present `/AcroForm` gets `NeedAppearances = True`
/// so conforming viewers regenerate field appearances.
pub fn needs_need_appearances(flatten: bool, has_acroform: bool) -> bool {
    !flatten && has_acroform
}

/// Sorted fill names for the result JSON (`sorted(fill)` upstream).
pub fn sorted_fill_names(fill: &BTreeMap<String, serde_json::Value>) -> Vec<String> {
    fill.keys().cloned().collect()
}

/// Parse the `--fields-json` document into ordered pairs. The object must be
/// flat; the error names the exact failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FieldValuesError {
    /// The document is not valid JSON.
    InvalidJson(String),
    /// The top level is not a JSON object.
    NotAnObject,
}

impl fmt::Display for FieldValuesError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidJson(message) => write!(f, "invalid fields JSON: {message}"),
            Self::NotAnObject => f.write_str("fields JSON must be an object"),
        }
    }
}

impl std::error::Error for FieldValuesError {}

/// Parse `--fields-json` text into `(name, value)` pairs in document order.
pub fn parse_field_values(
    text: &str,
) -> Result<Vec<(String, serde_json::Value)>, FieldValuesError> {
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|err| FieldValuesError::InvalidJson(err.to_string()))?;
    match value {
        serde_json::Value::Object(map) => Ok(map.into_iter().collect()),
        _ => Err(FieldValuesError::NotAnObject),
    }
}

/// Pure fill plan: normalized fill, skipped names, and the exact map handed
/// to the page updater.
#[derive(Debug, Clone, PartialEq)]
pub struct FillPlan {
    pub fill: BTreeMap<String, serde_json::Value>,
    pub missing: Vec<String>,
    pub to_write: BTreeMap<String, serde_json::Value>,
    pub flags: u8,
}

/// Compose [`find_missing`], [`normalize_fill`], and [`compute_to_write`]
/// over caller-supplied form facts. `requested` is in JSON document order.
pub fn plan_fill(
    available: &HashSet<String>,
    states_by_field: &HashMap<String, Vec<String>>,
    current: &BTreeMap<String, serde_json::Value>,
    requested: &[(String, serde_json::Value)],
    flatten: bool,
) -> FillPlan {
    let requested_order: Vec<String> = requested.iter().map(|(name, _)| name.clone()).collect();
    let missing = find_missing(available, &requested_order);
    let fill = normalize_fill(requested, available, states_by_field);
    let to_write = compute_to_write(current, &fill, flatten);
    let flags = update_flags(flatten);
    FillPlan {
        fill,
        missing,
        to_write,
        flags,
    }
}

/// Result JSON shape printed on success:
/// `{"output": ..., "filled": sorted, "skipped": missing,
/// "flattened": bool}`.
pub fn result_json(
    output: &str,
    filled_sorted: &[String],
    skipped: &[String],
    flattened: bool,
) -> serde_json::Value {
    serde_json::json!({
        "output": output,
        "filled": filled_sorted,
        "skipped": skipped,
        "flattened": flattened,
    })
}

/// Facts the executor reads from the input before planning: encryption
/// state, the `decrypt` verdict for `password`, field names, each field's
/// `_States_` list, each field's current `/V`, and whether `/AcroForm` is
/// present for the `NeedAppearances` decision.
#[derive(Debug, Clone, PartialEq)]
pub struct FormProbe {
    pub is_encrypted: bool,
    pub password_ok: bool,
    pub field_names: Vec<String>,
    pub states_by_field: HashMap<String, Vec<String>>,
    pub current: BTreeMap<String, serde_json::Value>,
    pub has_acroform: bool,
}

impl FormProbe {
    /// The `available` set upstream builds from `reader.get_fields()`.
    pub fn available_set(&self) -> HashSet<String> {
        self.field_names.iter().cloned().collect()
    }
}

/// Executor seam: byte-level PDF fill using the caller's PDF stack. `probe`
/// mirrors `PdfReader` + `is_encrypted` + `decrypt` + `get_fields` (names,
/// `_States_`, `/V`); `write_filled` mirrors `append` +
/// `update_page_form_field_values` (with `flags`/`flatten`) + widget and
/// `AcroForm` handling + `NeedAppearances` + `write`. Must preserve the
/// `to_write` contract from [`plan_fill`].
pub trait PdfFillFormBackend {
    type Error: std::error::Error;
    fn probe_form(
        &self,
        pdf: &str,
        password: Option<&str>,
    ) -> Result<FormProbe, Self::Error>;
    fn write_filled(
        &self,
        request: &FillRequest,
        to_write: &BTreeMap<String, serde_json::Value>,
    ) -> Result<(), Self::Error>;
}
