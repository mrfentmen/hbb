//! Model catalog builder, ported from `scripts/build_model_catalog.py` @ a6d60ed (116 LOC).
//!
//! Upstream reads the in-repo hardcoded curated lists (`OPENROUTER_MODELS`,
//! `_PROVIDER_MODELS["nous"]` from `hermes_cli/models_catalog_static.py`) and
//! writes them to `website/static/api/model-catalog.json`, which the Hermes
//! CLI fetches at runtime (fallback is the same in-repo lists). This module
//! owns the portable contract: entry rendering, catalog assembly, timestamp
//! formatting, pretty-JSON serialization, file write, and report lines.
//!
//! The caller supplies the model lists so this crate never embeds a stale
//! copy of the curated tables; the constants below are the script-owned
//! values (version, output path, metadata, notes, silent-default id).
//! Upstream oracle: no dedicated `tests/scripts/test_build_model_catalog.py`;
//! the observable contract is `build_catalog()` / `main()` in the script.

use std::io;
use std::path::Path;

use serde_json::{json, Value};

/// `CATALOG_VERSION = 1` in the script.
pub const CATALOG_VERSION: u32 = 1;

/// `OUTPUT_PATH` relative to the repo root.
pub const RELATIVE_OUTPUT_PATH: &str = "website/static/api/model-catalog.json";

/// `metadata.source` in the manifest.
pub const CATALOG_SOURCE: &str = "hermes-agent repo";

/// `metadata.docs` in the manifest.
pub const CATALOG_DOCS: &str =
    "https://hermes-agent.nousresearch.com/docs/reference/model-catalog";

/// Silent-default model id (`PREFERRED_SILENT_DEFAULT_MODEL`).
pub const PREFERRED_SILENT_DEFAULT_MODEL: &str = "z-ai/glm-5.3";

/// Display name for the `openrouter` provider block.
pub const OPENROUTER_DISPLAY_NAME: &str = "OpenRouter";

/// Display name for the `nous` provider block.
pub const NOUS_DISPLAY_NAME: &str = "Nous Portal";

/// Note for the `openrouter` provider block (concatenated upstream literals).
pub const OPENROUTER_NOTE: &str = "Descriptions drive picker badges. Live /api/v1/models filters curated ids by tool-calling support and free pricing. The entry labeled \"default\": true is the model Hermes silently lands on when the user never picked one.";

/// Note for the `nous` provider block (concatenated upstream literals).
pub const NOUS_NOTE: &str = "The entry labeled \"default\": true is the model Hermes silently lands on when the user never picked one.";

/// Upstream `_openrouter_entry(mid, desc)`.
///
/// Non-default models render as `{"id", "description"}` with the description
/// kept verbatim (including `""`). The default model also sets
/// `"default": true` and falls back to `"default"` when `desc` is empty
/// (`desc or "default"`).
pub fn openrouter_entry(mid: &str, desc: &str, default_model: &str) -> Value {
    if mid == default_model {
        let description = if desc.is_empty() { "default" } else { desc };
        json!({"id": mid, "description": description, "default": true})
    } else {
        json!({"id": mid, "description": desc})
    }
}

/// Upstream `_nous_entry(mid)`.
///
/// Renders as `{"id"}` plus `"default": true` when `mid` is the silent
/// default. Nous entries carry no description.
pub fn nous_entry(mid: &str, default_model: &str) -> Value {
    if mid == default_model {
        json!({"id": mid, "default": true})
    } else {
        json!({"id": mid})
    }
}

/// Upstream `build_catalog()` with caller-supplied lists and timestamp.
///
/// `openrouter_models` mirrors `OPENROUTER_MODELS` (`(id, description)`
/// pairs); `nous_models` mirrors `_PROVIDER_MODELS.get("nous", [])`.
/// `updated_at` must already be `%Y-%m-%dT%H:%M:%SZ` (see
/// [`current_updated_at`]); it is stored verbatim so tests are deterministic.
pub fn build_catalog(
    openrouter_models: &[(&str, &str)],
    nous_models: &[&str],
    default_model: &str,
    updated_at: &str,
) -> Value {
    let openrouter: Vec<Value> = openrouter_models
        .iter()
        .map(|(mid, desc)| openrouter_entry(mid, desc, default_model))
        .collect();
    let nous: Vec<Value> = nous_models
        .iter()
        .map(|mid| nous_entry(mid, default_model))
        .collect();
    json!({
        "version": CATALOG_VERSION,
        "updated_at": updated_at,
        "metadata": {
            "source": CATALOG_SOURCE,
            "docs": CATALOG_DOCS,
        },
        "providers": {
            "openrouter": {
                "metadata": {
                    "display_name": OPENROUTER_DISPLAY_NAME,
                    "note": OPENROUTER_NOTE,
                },
                "models": openrouter,
            },
            "nous": {
                "metadata": {
                    "display_name": NOUS_DISPLAY_NAME,
                    "note": NOUS_NOTE,
                },
                "models": nous,
            },
        }
    })
}

/// Upstream `datetime.now(UTC).strftime("%Y-%m-%dT%H:%M:%SZ")`.
pub fn current_updated_at() -> String {
    chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

/// [`build_catalog`] stamped with the current UTC time.
pub fn build_catalog_now(
    openrouter_models: &[(&str, &str)],
    nous_models: &[&str],
    default_model: &str,
) -> Value {
    build_catalog(
        openrouter_models,
        nous_models,
        default_model,
        &current_updated_at(),
    )
}

/// Upstream `json.dump(catalog, fh, indent=2); fh.write("\n")`.
pub fn serialize_catalog(catalog: &Value) -> String {
    let mut out = serde_json::to_string_pretty(catalog).unwrap_or_else(|_| "{}".to_string());
    out.push('\n');
    out
}

/// Upstream `main()` write half: `makedirs` + pretty-JSON write.
///
/// Creates the parent directory when missing, matching
/// `os.makedirs(os.path.dirname(OUTPUT_PATH), exist_ok=True)`.
pub fn write_catalog_file(path: &Path, catalog: &Value) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    std::fs::write(path, serialize_catalog(catalog))
}

/// Number of models listed for `provider` in a built catalog.
pub fn provider_model_count(catalog: &Value, provider: &str) -> Option<usize> {
    catalog
        .get("providers")?
        .get(provider)?
        .get("models")?
        .as_array()
        .map(std::vec::Vec::len)
}

/// Upstream `main()` print half: `Wrote <path>` plus `  <provider>: N models`.
pub fn report_lines(output_path: &Path, catalog: &Value) -> Vec<String> {
    let mut lines = vec![format!("Wrote {}", output_path.display())];
    for provider in ["openrouter", "nous"] {
        let count = provider_model_count(catalog, provider).unwrap_or(0);
        lines.push(format!("  {provider}: {count} models"));
    }
    lines
}
