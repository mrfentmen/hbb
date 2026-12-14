//! Parity oracles for `tools/image_generation_managed.py` @ a6d60ed.
//! Observable contract from `tests/tools/test_image_generation_managed.py`
//! plus the `managed_route` dispatch table in the module docstring.

use hermes_tools::image_generation_managed::{
    managed_backend_for_model, managed_image_catalog, managed_route, CatalogEntry, FAL,
    FAL_MODEL_IDS, KREA, KREA_MODEL_IDS, KREA_PLUGIN, PORTAL, PORTAL_PLUGIN, ManagedBackend,
    ManagedCatalogSource, PluginRow, DEFAULT_MODEL,
};
use indexmap::IndexMap;

fn row(id: &str) -> PluginRow {
    PluginRow {
        id: id.to_string(),
        fields: Default::default(),
    }
}

struct Fixture {
    fal: Vec<PluginRow>,
    krea: Vec<PluginRow>,
    portal: Vec<PluginRow>,
}

impl ManagedCatalogSource for Fixture {
    fn fal_entries(&self) -> Vec<PluginRow> {
        self.fal.clone()
    }
    fn default_model(&self) -> &str {
        DEFAULT_MODEL
    }
    fn plugin_rows(&self, plugin: &str) -> Vec<PluginRow> {
        match plugin {
            KREA_PLUGIN => self.krea.clone(),
            PORTAL_PLUGIN => self.portal.clone(),
            _ => vec![],
        }
    }
}

fn full_source() -> Fixture {
    Fixture {
        fal: FAL_MODEL_IDS.iter().map(|id| row(id)).collect(),
        krea: KREA_MODEL_IDS.iter().map(|id| row(id)).collect(),
        portal: vec![
            row("microsoft/mai-image-2.5-pro"),
            row("krea/krea-2-medium"),
            row("google/gemini-3-pro-image"),
            row("vendor/portal-only"),
        ],
    }
}

#[test]
fn every_fal_and_krea_model_resolves_to_its_own_gateway_and_the_rest_to_portal() {
    // tests/tools/test_image_generation_managed.py:10-14.
    assert_eq!(managed_backend_for_model(None), ManagedBackend::Fal);
    assert_eq!(managed_backend_for_model(Some("")), ManagedBackend::Fal);
    assert_eq!(managed_backend_for_model(Some("   ")), ManagedBackend::Fal);
    for id in FAL_MODEL_IDS {
        assert_eq!(
            managed_backend_for_model(Some(id)),
            ManagedBackend::Fal,
            "{id}"
        );
    }
    for id in KREA_MODEL_IDS {
        assert_eq!(
            managed_backend_for_model(Some(id)),
            ManagedBackend::Krea,
            "{id}"
        );
    }
    assert_eq!(
        managed_backend_for_model(Some("vendor/some-portal-only-model")),
        ManagedBackend::Portal
    );
}

#[test]
fn backend_wire_values_match_upstream_constants() {
    assert_eq!(ManagedBackend::Fal.as_str(), FAL);
    assert_eq!(ManagedBackend::Krea.as_str(), KREA);
    assert_eq!(ManagedBackend::Portal.as_str(), PORTAL);
    assert_eq!(ManagedBackend::Fal.to_string(), "fal");
    assert_eq!(DEFAULT_MODEL, "fal-ai/flux-2/klein/9b");
    assert!(FAL_MODEL_IDS.contains(&DEFAULT_MODEL));
}

#[test]
fn union_catalog_lists_each_model_once() {
    // tests/tools/test_image_generation_managed.py:17-36.
    let (catalog, default) = managed_image_catalog(&full_source(), true, true);
    assert_eq!(default, DEFAULT_MODEL);
    let portal: Vec<&str> = catalog
        .values()
        .filter(|e| e.backend == ManagedBackend::Portal)
        .map(|e| e.id.as_str())
        .collect();
    assert_eq!(portal, vec!["vendor/portal-only"]);
    assert_eq!(
        catalog["microsoft/mai-image-2.5-pro"].backend,
        ManagedBackend::Fal
    );
    for id in KREA_MODEL_IDS {
        assert_eq!(catalog[*id].backend, ManagedBackend::Krea, "{id}");
    }
    assert!(!catalog.keys().any(|id| id.starts_with("fal-ai/krea/")));
}

#[test]
fn catalog_excludes_gated_gateways_when_not_included() {
    let (no_krea, _) = managed_image_catalog(&full_source(), false, true);
    assert!(!KREA_MODEL_IDS.iter().any(|id| no_krea.contains_key(*id)));
    assert!(no_krea.contains_key("vendor/portal-only"));
    let (no_portal, _) = managed_image_catalog(&full_source(), true, false);
    assert!(!no_portal.contains_key("vendor/portal-only"));
    assert!(KREA_MODEL_IDS.iter().all(|id| no_portal.contains_key(*id)));
}

#[test]
fn catalog_keeps_picker_order_fal_then_krea_then_portal() {
    let (catalog, _) = managed_image_catalog(&full_source(), true, true);
    let keys: Vec<&str> = catalog.keys().map(String::as_str).collect();
    let first_krea = keys
        .iter()
        .position(|k| KREA_MODEL_IDS.contains(k))
        .expect("krea rows present");
    let portal_at = keys
        .iter()
        .position(|k| *k == "vendor/portal-only")
        .expect("portal row present");
    assert!(first_krea > 0 && portal_at > first_krea);
    assert_eq!(keys[0], FAL_MODEL_IDS[0]);
}

#[test]
fn managed_route_sends_byo_providers_nowhere_and_defaults_portal_to_fal() {
    // Module docstring: None when a direct/BYO provider owns the request; a
    // Portal id reaches the Portal only under an explicit `nous` pick.
    assert_eq!(managed_route(None, None), Some(ManagedBackend::Fal));
    assert_eq!(managed_route(Some(""), Some("")), Some(ManagedBackend::Fal));
    assert_eq!(
        managed_route(None, Some("krea-2-medium")),
        Some(ManagedBackend::Krea)
    );
    assert_eq!(
        managed_route(None, Some("vendor/some-portal-only-model")),
        Some(ManagedBackend::Fal)
    );
    assert_eq!(
        managed_route(Some("nous"), Some("vendor/some-portal-only-model")),
        Some(ManagedBackend::Portal)
    );
    assert_eq!(
        managed_route(Some("nous"), Some("fal-ai/flux-2-pro")),
        Some(ManagedBackend::Fal)
    );
    assert_eq!(
        managed_route(Some("nous"), Some("krea-2-large")),
        Some(ManagedBackend::Krea)
    );
    assert_eq!(
        managed_route(Some("  nous  "), Some("vendor/some-portal-only-model")),
        Some(ManagedBackend::Portal)
    );
    assert_eq!(managed_route(Some("openai"), Some("fal-ai/flux-2-pro")), None);
    assert_eq!(
        managed_route(Some("openai"), Some("vendor/some-portal-only-model")),
        None
    );
}

#[test]
fn catalog_entry_carries_id_backend_and_passthrough_fields() {
    let mut fields = serde_json::Map::new();
    fields.insert(
        "display".to_string(),
        serde_json::Value::String("Vendor Only".to_string()),
    );
    let source = Fixture {
        fal: vec![],
        krea: vec![],
        portal: vec![PluginRow {
            id: "vendor/portal-only".to_string(),
            fields: fields.clone(),
        }],
    };
    let (catalog, _): (IndexMap<String, CatalogEntry>, String) =
        managed_image_catalog(&source, true, true);
    let entry = &catalog["vendor/portal-only"];
    assert_eq!(entry.backend, ManagedBackend::Portal);
    assert_eq!(entry.fields, fields);
}
