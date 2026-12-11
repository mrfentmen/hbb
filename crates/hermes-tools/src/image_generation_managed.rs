//! Managed ("Nous Subscription") image generation: one picker row, one model catalog.
//!
//! PARITY: `tools/image_generation_managed.py` @ a6d60ed (102 LOC, ported 1:1
//! for the observable surfaces).
//!
//! Three gateways sit behind the single stored `image_gen.provider: nous`
//! selection; the stored `image_gen.model` decides which one serves a request:
//! FAL (every id in the in-tree [`FAL_MODEL_IDS`] catalog), Krea (the native
//! `krea-*` ids), or the Portal (Nous chat-completions image models,
//! anything else).
//!
//! SEAMS (documented, all fail the same direction as the upstream
//! `except Exception: return []` / live-import paths):
//! - [`FAL_MODEL_IDS`], [`KREA_MODEL_IDS`], and [`DEFAULT_MODEL`] are pinned
//!   from `tools/image_generation_catalog.py` and `plugins/image_gen/krea`
//!   @ a6d60ed. Their canonical homes are those modules when they land as
//!   ports; until then this copy is the managed-row source of truth.
//! - [`ManagedCatalogSource`] stands in for the live imports (`FAL_MODELS`
//!   metadata, `_get_plugin_provider("krea" | "nous")`). A production source
//!   returns `[]` for a plugin exactly when upstream `_plugin_rows` would
//!   (provider missing or raising). Metadata fields pass through untouched;
//!   only `backend` is assigned here.
//! - `IndexMap` preserves the upstream dict insertion order (FAL, then native
//!   Krea, then Portal), so iteration order matches the picker.
//!
//! `str::trim` strips the same Unicode whitespace as Python `str.strip`, so
//! blank/whitespace-only config values read as unset exactly like upstream.

use indexmap::IndexMap;
use serde_json::{Map, Value};

use crate::tool_backend_helpers::NOUS_MANAGED_PROVIDER;

/// Gateway serving FAL-managed models.
pub const FAL: &str = "fal";
/// Gateway serving native Krea models.
pub const KREA: &str = "krea";
/// Gateway serving Nous Portal chat-completions image models.
pub const PORTAL: &str = "portal";

/// Registered plugin name serving native Krea rows.
pub const KREA_PLUGIN: &str = "krea";
/// Registered plugin name serving Portal rows.
pub const PORTAL_PLUGIN: &str = "nous";

/// Krea-on-FAL entries bill through FAL but must not appear in the picker.
pub const FAL_KREA_PREFIX: &str = "fal-ai/krea/";

/// Portal ids that duplicate another catalog entry. FAL wins; Krea 2 goes
/// through its native gateway, never FAL or the Portal. Only cross-id
/// duplicates live here — identical ids collapse by key.
pub const PORTAL_DUPLICATE_OF: &[(&str, &str)] = &[
    ("openai/gpt-image-2", "fal-ai/gpt-image-2"),
    ("google/gemini-3-pro-image", "fal-ai/nano-banana-pro"),
    ("google/gemini-3.1-flash-image", "fal-ai/nano-banana-2"),
    ("google/gemini-3.1-flash-lite-image", "google/nano-banana-2-lite"),
    ("krea/krea-2-medium", "krea-2-medium"),
    ("krea/krea-2-medium-turbo", "krea-2-medium-turbo"),
    ("krea/krea-2-large", "krea-2-large"),
    ("krea/krea-3", "krea-3"),
];

/// Keys of upstream `FAL_MODELS` @ a6d60ed (canonical home: the
/// `image_generation_catalog` port when it lands).
pub const FAL_MODEL_IDS: &[&str] = &[
    "fal-ai/flux-2/klein/9b",
    "fal-ai/flux-2-pro",
    "fal-ai/z-image/turbo",
    "fal-ai/nano-banana-pro",
    "fal-ai/nano-banana-2",
    "fal-ai/gpt-image-1.5",
    "fal-ai/gpt-image-2",
    "fal-ai/ideogram/v3",
    "fal-ai/recraft/v4/pro/text-to-image",
    "fal-ai/qwen-image",
    "fal-ai/krea/v2/medium/text-to-image",
    "fal-ai/krea/v2/large/text-to-image",
    "bytedance/seedream/v5/pro/text-to-image",
    "bytedance/seedream/v5/lite/text-to-image",
    "ideogram/v4/instant",
    "ideogram/v4/fast",
    "alibaba/qwen-image-3/text-to-image",
    "microsoft/mai-image-2.5-pro",
    "google/nano-banana-2-lite",
    "fal-ai/recraft/v4.1/text-to-image",
    "xai/grok-imagine-image/v2.0/text-to-image",
    "fal-ai/kling-image/v3/text-to-image",
    "meta/muse-image/text-to-image",
];

/// Upstream `KREA_MODEL_IDS` @ a6d60ed (canonical home: the krea plugin port).
pub const KREA_MODEL_IDS: &[&str] = &[
    "krea-3",
    "krea-2-medium",
    "krea-2-large",
    "krea-2-medium-turbo",
];

/// Upstream `DEFAULT_MODEL` from `tools/image_generation_catalog.py` @ a6d60ed.
pub const DEFAULT_MODEL: &str = "fal-ai/flux-2/klein/9b";

/// Which managed gateway serves a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManagedBackend {
    Fal,
    Krea,
    Portal,
}

impl ManagedBackend {
    /// Wire value: `"fal"`, `"krea"`, or `"portal"`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Fal => FAL,
            Self::Krea => KREA,
            Self::Portal => PORTAL,
        }
    }
}

impl std::fmt::Display for ManagedBackend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One catalog row: plugin metadata plus the gateway assigned here.
#[derive(Debug, Clone, PartialEq)]
pub struct PluginRow {
    pub id: String,
    pub fields: Map<String, Value>,
}

/// One managed-picker entry: the row id, its gateway, and passthrough metadata.
#[derive(Debug, Clone, PartialEq)]
pub struct CatalogEntry {
    pub id: String,
    pub backend: ManagedBackend,
    pub fields: Map<String, Value>,
}

/// Live-data seam: FAL catalog entries, the default model, and plugin rows.
/// A production source returns `[]` for an unavailable plugin, mirroring the
/// upstream `_plugin_rows` fallback.
pub trait ManagedCatalogSource {
    fn fal_entries(&self) -> Vec<PluginRow>;
    fn default_model(&self) -> &str;
    fn plugin_rows(&self, plugin: &str) -> Vec<PluginRow>;
}

/// Blank, whitespace-only, or absent reads as unset (upstream strips raw
/// config values; non-strings are unrepresentable here).
fn normalize(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|v| !v.is_empty())
}

/// Gateway serving `model_id` under the managed selection (unset → FAL).
pub fn managed_backend_for_model(model_id: Option<&str>) -> ManagedBackend {
    let candidate = normalize(model_id).unwrap_or("");
    if candidate.is_empty() || FAL_MODEL_IDS.contains(&candidate) {
        ManagedBackend::Fal
    } else if KREA_MODEL_IDS.contains(&candidate) {
        ManagedBackend::Krea
    } else {
        ManagedBackend::Portal
    }
}

/// Gateway a request is dispatched to for the stored provider/model pair.
/// `None` when a direct/BYO provider owns the request. A Portal id reaches
/// the Portal only under an explicit `nous` pick; with the provider unset it
/// stays on the in-tree FAL path.
pub fn managed_route(
    provider: Option<&str>,
    model_id: Option<&str>,
) -> Option<ManagedBackend> {
    let provider = normalize(provider);
    if provider.is_some_and(|p| p != NOUS_MANAGED_PROVIDER) {
        return None;
    }
    let backend = managed_backend_for_model(model_id);
    if backend == ManagedBackend::Portal && provider != Some(NOUS_MANAGED_PROVIDER) {
        return Some(ManagedBackend::Fal);
    }
    Some(backend)
}

/// `(model_id → entry, default_model)` for the managed row's model picker.
/// FAL catalog first (minus Krea-on-FAL entries), then native Krea, then
/// Portal models that are not another entry in disguise.
pub fn managed_image_catalog(
    source: &dyn ManagedCatalogSource,
    include_krea: bool,
    include_portal: bool,
) -> (IndexMap<String, CatalogEntry>, String) {
    let mut catalog: IndexMap<String, CatalogEntry> = IndexMap::new();
    for row in source.fal_entries() {
        if row.id.starts_with(FAL_KREA_PREFIX) {
            continue;
        }
        let PluginRow { id, fields } = row;
        catalog.insert(
            id.clone(),
            CatalogEntry {
                id,
                backend: ManagedBackend::Fal,
                fields,
            },
        );
    }
    if include_krea {
        for row in source.plugin_rows(KREA_PLUGIN) {
            let PluginRow { id, fields } = row;
            catalog.insert(
                id.clone(),
                CatalogEntry {
                    id,
                    backend: ManagedBackend::Krea,
                    fields,
                },
            );
        }
    }
    if include_portal {
        for row in source.plugin_rows(PORTAL_PLUGIN) {
            if catalog.contains_key(&row.id) {
                continue;
            }
            if PORTAL_DUPLICATE_OF
                .iter()
                .find(|(portal, _)| *portal == row.id)
                .is_some_and(|(_, target)| catalog.contains_key(*target))
            {
                continue;
            }
            let PluginRow { id, fields } = row;
            catalog.insert(
                id.clone(),
                CatalogEntry {
                    id,
                    backend: ManagedBackend::Portal,
                    fields,
                },
            );
        }
    }
    (catalog, source.default_model().to_string())
}
