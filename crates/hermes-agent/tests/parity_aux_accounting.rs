// Tier: unit — mirrors tests/agent/test_aux_accounting_pricing.py and the
// `TestAmbientAccountingContext` class in
// tests/persistence_sqlite/conversation_store/test_aux_usage_accounting.py
// for `agent/aux_accounting.py`.
//
// The unported leaves are explicit inputs: `usage_pricing.normalize_usage` /
// `with_served_service_tier` arrive as the `CanonicalUsage` buckets, the
// `estimate_usage_cost` call arrives as the `estimate_cost` closure (which
// captures exactly the `(model, provider, base_url, api_key)` the upstream
// kwargs assert), and the config-backend reads behind
// `main_endpoint_pricing_key` arrive as `AuxCallRoute::main_endpoint_key`
// (`None` = unreadable config, including the `ConfigBackendUnavailable`
// outage upstream swallows). The libtest harness runs each `#[test]` on its
// own thread, so every test starts from the same clean ambient context an
// isolated Python `Context` provides.

use hermes_agent::aux_accounting::{
    accounting_session_id, is_excluded_task, pricing_api_key, record_aux_usage,
    reset_accounting_context, set_accounting_context, AuxAccountingContext, AuxCallRoute,
    AuxResponse, AuxUsageRecord, AuxUsageSink, CanonicalUsage, ServingCredential,
};
use parking_lot::Mutex;
use std::sync::Arc;

#[derive(Default)]
struct RecordingSink {
    records: Mutex<Vec<AuxUsageRecord>>,
    read_only: bool,
}

impl RecordingSink {
    fn writable() -> Arc<Self> {
        Arc::new(Self {
            records: Mutex::new(Vec::new()),
            read_only: false,
        })
    }

    fn reader() -> Arc<Self> {
        Arc::new(Self {
            records: Mutex::new(Vec::new()),
            read_only: true,
        })
    }

    fn records(&self) -> Vec<AuxUsageRecord> {
        self.records.lock().clone()
    }
}

impl AuxUsageSink for RecordingSink {
    fn record_auxiliary_usage(&self, record: AuxUsageRecord) {
        self.records.lock().push(record);
    }

    fn is_read_only(&self) -> bool {
        self.read_only
    }
}

fn install(
    store: &Arc<RecordingSink>,
    session_id: Option<&str>,
    persistence: Option<Arc<RecordingSink>>,
) -> Option<AuxAccountingContext> {
    set_accounting_context(
        Some(store.clone() as Arc<dyn AuxUsageSink>),
        session_id,
        persistence.map(|handle| handle as Arc<dyn AuxUsageSink>),
    )
}

fn usage(input: u64, output: u64) -> CanonicalUsage {
    CanonicalUsage {
        input_tokens: input,
        output_tokens: output,
        ..CanonicalUsage::default()
    }
}

fn response(model: &str, usage: CanonicalUsage) -> AuxResponse {
    AuxResponse {
        model: Some(model.to_string()),
        usage: Some(usage),
    }
}

fn route<'a>(
    provider: Option<&'a str>,
    base_url: Option<&'a str>,
    serving: Option<&'a ServingCredential>,
    main_endpoint_key: Option<&'a str>,
) -> AuxCallRoute<'a> {
    AuxCallRoute {
        provider,
        base_url,
        serving,
        main_endpoint_key,
    }
}

fn no_cost(
    _model: &str,
    _usage: &CanonicalUsage,
    _provider: Option<&str>,
    _base_url: Option<&str>,
    _api_key: Option<&str>,
) -> Option<f64> {
    None
}

// Mirrors `test_a_serving_credential_never_shows_its_key_in_repr`: the static
// key is readable in code but appears in neither Debug nor (absent) Display.
#[test]
fn serving_credential_hides_its_key_from_debug() {
    let credential = ServingCredential::of_client(
        "http://127.0.0.1:47970/v1",
        Some("serving-key-2222"),
        false,
        false,
    )
    .expect("static-key client yields a credential");
    assert_eq!(credential.api_key.as_deref(), Some("serving-key-2222"));
    let debug = format!("{credential:?}");
    assert!(!debug.contains("serving-key-2222"));
    assert!(debug.contains("http://127.0.0.1:47970/v1"));
}

// Mirrors `ServingCredential.of`: no URL, no credential.
#[test]
fn credential_is_none_without_a_url() {
    assert!(
        ServingCredential::of_client("", Some("key"), false, false).is_none()
    );
}

// Mirrors
// `test_aux_pricing_mints_nothing_for_a_credential_source_client` and
// `test_aux_pricing_mints_nothing_for_a_wrapper_client_holding_a_token_source`:
// a token source (SDK `_api_key_provider`, or a wrapper holding it in
// `.api_key`) serves keyless rather than minting or sending a saved key.
#[test]
fn credential_is_keyless_for_a_token_source() {
    for (api_key_is_callable, has_token_provider) in [(false, true), (true, false)] {
        let credential = ServingCredential::of_client(
            "http://127.0.0.1:47970/v1",
            Some("minted-token-4444"),
            api_key_is_callable,
            has_token_provider,
        )
        .expect("token-source client still yields a credential");
        assert_eq!(credential.api_key, None);
    }
}

// A non-string, non-callable key is no readable key: the whole credential is
// `None` (upstream `of` returns `None` past the `isinstance(api_key, str)`).
#[test]
fn credential_is_none_without_a_readable_key() {
    assert!(
        ServingCredential::of_client("http://127.0.0.1:47970/v1", None, false, false).is_none()
    );
}

// An empty string key strips to a keyless credential (upstream
// `api_key.strip() or None`), not to no credential.
#[test]
fn credential_keeps_an_empty_key_as_keyless() {
    let credential =
        ServingCredential::of_client("http://127.0.0.1:47970/v1", Some("  "), false, false)
            .expect("empty string is still a string key");
    assert_eq!(credential.api_key, None);
}

// Mirrors the `serves` trailing-slash contract: the same URL with or without
// `/` matches; another host or an empty lookup does not.
#[test]
fn credential_serves_only_its_own_url() {
    let credential = ServingCredential::new("http://127.0.0.1:47970/v1/", Some("k"));
    assert!(credential.serves(Some("http://127.0.0.1:47970/v1")));
    assert!(credential.serves(Some("http://127.0.0.1:47970/v1/")));
    assert!(!credential.serves(Some("http://127.0.0.2:8080/v1")));
    assert!(!credential.serves(None));
    assert!(!credential.serves(Some("")));
}

// Mirrors `test_aux_cost_survives_config_reload_failure` and
// `test_aux_cost_survives_an_unavailable_config_backend`: with config
// unreadable (`main_endpoint_key: None`, including the `ConfigBackendUnavailable`
// outage), the estimator is still called keyless and the row still records.
#[test]
fn cost_lookup_without_a_key_still_records_the_row() {
    let store = RecordingSink::writable();
    let token = install(&store, Some("session-1"), None);
    let calls = Mutex::new(Vec::new());
    let recorded = record_aux_usage(
        response("local-model", usage(10, 3)),
        Some("title_generation"),
        route(Some("custom"), Some("http://127.0.0.1:47970/v1"), None, None),
        &|model, _usage, provider, base_url, api_key| {
            calls.lock().push((
                model.to_string(),
                provider.map(str::to_string),
                base_url.map(str::to_string),
                api_key.map(str::to_string),
            ));
            Some(0.125)
        },
    );
    reset_accounting_context(token);

    assert!(recorded);
    assert_eq!(
        calls.lock().clone(),
        vec![(
            "local-model".to_string(),
            Some("custom".to_string()),
            Some("http://127.0.0.1:47970/v1".to_string()),
            None,
        )],
    );
    let rows = store.records();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].estimated_cost_usd, Some(0.125));
}

// Mirrors the unknown-cost path: when the estimator has no price (upstream
// `amount_usd is None`, e.g. the keyless lookup above priced nothing), the
// row records with no cost instead of dropping.
#[test]
fn unknown_cost_records_the_row_without_a_cost() {
    let store = RecordingSink::writable();
    let token = install(&store, Some("s"), None);
    let recorded = record_aux_usage(
        response("m", usage(1, 1)),
        Some("title_generation"),
        route(Some("custom"), Some("http://127.0.0.1:47970/v1"), None, None),
        &no_cost,
    );
    reset_accounting_context(token);

    assert!(recorded);
    let rows = store.records();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].estimated_cost_usd, None);
}

// Mirrors `test_sync_aux_pricing_uses_the_key_that_served_the_call` (and its
// async and retry twins): the serving client's static key prices the call,
// and the saved key never reaches the lookup. The record itself carries no
// key material.
#[test]
fn pricing_uses_the_key_that_served_the_call() {
    let serving = ServingCredential::of_client(
        "http://127.0.0.1:47970/v1/",
        Some("serving-key-2222"),
        false,
        false,
    )
    .expect("static-key client yields a credential");
    let store = RecordingSink::writable();
    let token = install(&store, Some("session-1"), None);
    let keys = Mutex::new(Vec::new());
    let recorded = record_aux_usage(
        response("qwen-lab", usage(10, 3)),
        Some("title_generation"),
        route(
            Some("custom"),
            Some("http://127.0.0.1:47970/v1"),
            Some(&serving),
            Some("saved-key-1111"),
        ),
        &|_model, _usage, _provider, _base_url, api_key| {
            keys.lock().push(api_key.map(str::to_string));
            Some(0.125)
        },
    );
    reset_accounting_context(token);

    assert!(recorded);
    assert_eq!(keys.lock().clone(), vec![Some("serving-key-2222".to_string())]);
    let rows = store.records();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].estimated_cost_usd, Some(0.125));
    assert!(!format!("{rows:?}").contains("serving-key-2222"));
    assert!(!format!("{rows:?}").contains("saved-key-1111"));
}

// Mirrors `test_a_serving_credential_lends_its_key_only_to_its_own_url` and
// `test_the_published_pricing_key_is_the_main_endpoints_own_and_only_for_its_url`:
// a credential for another host does not lend its key, so the saved
// main-endpoint key prices this URL.
#[test]
fn serving_credential_lends_its_key_only_to_its_own_url() {
    let other = ServingCredential::new("http://127.0.0.2:8080/v1", Some("other-key-3333"));
    assert_eq!(
        pricing_api_key(
            Some("http://127.0.0.1:47970/v1"),
            Some(&other),
            Some("saved-key-1111"),
        ),
        Some("saved-key-1111".to_string()),
    );
    assert_eq!(
        pricing_api_key(Some("http://127.0.0.1:47970/v1"), None, Some("saved-key-1111")),
        Some("saved-key-1111".to_string()),
    );
    assert_eq!(
        pricing_api_key(Some("http://127.0.0.2:8080/v1"), None, Some("saved-key-1111")),
        Some("saved-key-1111".to_string()),
    );
}

// A credential-source serving (keyless) yields a keyless lookup even when a
// saved key exists for the URL: nothing mintable, nothing sent.
#[test]
fn token_source_serving_prices_keyless() {
    let serving = ServingCredential::of_client(
        "http://127.0.0.1:47970/v1",
        Some("minted-token-4444"),
        false,
        true,
    )
    .expect("token-source client still yields a credential");
    assert_eq!(
        pricing_api_key(
            Some("http://127.0.0.1:47970/v1"),
            Some(&serving),
            Some("saved-key-1111"),
        ),
        None,
    );
}

// Mirrors `TestAmbientAccountingContext.test_record_aux_usage_writes_through_context`:
// task, model (read from the response, accurate after fallback), route, and
// token buckets land on the row.
#[test]
fn record_aux_usage_writes_through_the_context() {
    let store = RecordingSink::writable();
    let token = install(&store, Some("s1"), None);
    let recorded = record_aux_usage(
        response("aux-m", usage(100, 20)),
        Some("vision"),
        route(Some("gemini"), None, None, None),
        &no_cost,
    );
    reset_accounting_context(token);

    assert!(recorded);
    let rows = store.records();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0],
        AuxUsageRecord {
            session_id: "s1".to_string(),
            task: "vision".to_string(),
            model: "aux-m".to_string(),
            billing_provider: Some("gemini".to_string()),
            billing_base_url: None,
            usage: usage(100, 20),
            estimated_cost_usd: None,
        },
    );
}

// Mirrors `test_writer_handle_records_the_row_the_store_records`: a writer
// handle beside the store carries the write, the store is never called, and
// the row equals the one the store itself records for the same response
// (upstream compares modulo volatile timestamps; here the whole row matches).
#[test]
fn writer_handle_beside_the_store_carries_the_write() {
    let detailed = CanonicalUsage {
        input_tokens: 100,
        output_tokens: 20,
        cache_read_tokens: 30,
        cache_write_tokens: 0,
        reasoning_tokens: 7,
    };
    let via_store = RecordingSink::writable();
    let token = install(&via_store, Some("via-store"), None);
    record_aux_usage(
        response("aux-m", detailed.clone()),
        Some("vision"),
        route(
            Some("gemini"),
            Some("https://g.invalid/v1"),
            None,
            None,
        ),
        &|_, _, _, _, _| Some(0.0125),
    );
    reset_accounting_context(token);

    let store = RecordingSink::writable();
    let handle = RecordingSink::writable();
    let token = install(&store, Some("via-handle"), Some(handle.clone()));
    record_aux_usage(
        response("aux-m", detailed.clone()),
        Some("vision"),
        route(
            Some("gemini"),
            Some("https://g.invalid/v1"),
            None,
            None,
        ),
        &|_, _, _, _, _| Some(0.0125),
    );
    reset_accounting_context(token);

    assert!(store.records().is_empty());
    let by_handle = handle.records();
    assert_eq!(by_handle.len(), 1);
    let by_store = via_store.records();
    assert_eq!(by_store.len(), 1);
    assert_eq!(
        AuxUsageRecord {
            session_id: "via-handle".to_string(),
            ..by_handle[0].clone()
        },
        AuxUsageRecord {
            session_id: "via-handle".to_string(),
            ..by_store[0].clone()
        },
    );
    assert_eq!(
        (
            by_handle[0].task.as_str(),
            by_handle[0].billing_base_url.as_deref(),
        ),
        ("vision", Some("https://g.invalid/v1")),
    );
    assert_eq!(
        (
            by_handle[0].usage.cache_read_tokens,
            by_handle[0].usage.reasoning_tokens,
        ),
        (30, 7),
    );
    assert_eq!(by_handle[0].estimated_cost_usd, Some(0.0125));
}

// Mirrors `test_reader_handle_leaves_the_write_on_the_store`: a read-only
// handle is no writer, so the store beside it records the usage.
#[test]
fn reader_handle_leaves_the_write_on_the_store() {
    let store = RecordingSink::writable();
    let reader = RecordingSink::reader();
    let token = install(&store, Some("s1"), Some(reader.clone()));
    let recorded = record_aux_usage(
        response("aux-m", usage(100, 20)),
        Some("vision"),
        route(Some("gemini"), None, None, None),
        &no_cost,
    );
    reset_accounting_context(token);

    assert!(recorded);
    assert!(reader.records().is_empty());
    assert_eq!(store.records().len(), 1);
    assert_eq!(store.records()[0].model, "aux-m");
}

// Mirrors `test_moa_tasks_excluded`: MoA advisor/aggregator usage is already
// folded into the main-loop delta, so neither records (and the estimator is
// never consulted).
#[test]
fn moa_tasks_are_excluded() {
    assert!(is_excluded_task("moa_reference"));
    assert!(is_excluded_task("moa_aggregator"));
    assert!(!is_excluded_task("vision"));

    let store = RecordingSink::writable();
    let token = install(&store, Some("s1"), None);
    let calls = Mutex::new(0);
    for task in ["moa_reference", "moa_aggregator"] {
        assert!(!record_aux_usage(
            response("aux-m", usage(100, 20)),
            Some(task),
            route(Some("gemini"), None, None, None),
            &|_, _, _, _, _| {
                *calls.lock() += 1;
                None
            },
        ));
    }
    reset_accounting_context(token);

    assert!(store.records().is_empty());
    assert_eq!(*calls.lock(), 0);
}

// Best-effort accounting never breaks an aux call: outside a turn, or without
// usage (missing or all-zero), or without a task, nothing records and the
// estimator is never consulted.
#[test]
fn recording_no_ops_outside_a_turn_or_without_usage_or_task() {
    let calls = Mutex::new(0);
    let estimate = &|_, _, _, _, _| {
        *calls.lock() += 1;
        None
    };

    // Outside an agent turn: no context, no record.
    assert!(!record_aux_usage(
        response("aux-m", usage(10, 3)),
        Some("title_generation"),
        route(Some("custom"), Some("http://127.0.0.1:47970/v1"), None, None),
        estimate,
    ));

    let store = RecordingSink::writable();
    let token = install(&store, Some("s1"), None);
    // No task, or an empty one: the store layer would refuse it too.
    assert!(!record_aux_usage(
        response("aux-m", usage(10, 3)),
        None,
        route(Some("gemini"), None, None, None),
        estimate,
    ));
    assert!(!record_aux_usage(
        response("aux-m", usage(10, 3)),
        Some(""),
        route(Some("gemini"), None, None, None),
        estimate,
    ));
    // No usage object, or all buckets zero: nothing to record.
    assert!(!record_aux_usage(
        AuxResponse {
            model: Some("aux-m".to_string()),
            usage: None,
        },
        Some("vision"),
        route(Some("gemini"), None, None, None),
        estimate,
    ));
    assert!(!record_aux_usage(
        response("aux-m", CanonicalUsage::default()),
        Some("vision"),
        route(Some("gemini"), None, None, None),
        estimate,
    ));
    reset_accounting_context(token);

    assert!(store.records().is_empty());
    assert_eq!(*calls.lock(), 0);
}

// Upstream `str(getattr(response, "model", "") or "") or "unknown"`: a
// missing or empty model records as `"unknown"`, keeping the row.
#[test]
fn missing_model_records_as_unknown() {
    let store = RecordingSink::writable();
    let token = install(&store, Some("s1"), None);
    for model in [None, Some(String::new())] {
        assert!(record_aux_usage(
            AuxResponse {
                model,
                usage: Some(usage(5, 1)),
            },
            Some("compression"),
            route(None, None, None, None),
            &no_cost,
        ));
    }
    reset_accounting_context(token);

    let rows = store.records();
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|row| row.model == "unknown"));
    // Fallback-path calls omit the route hints; the row keeps an empty route.
    assert!(rows.iter().all(|row| row.billing_provider.is_none()));
}

// `None` handles (no store / no session id) clear the context, mirroring
// `session_db is None or not session_id`; `reset` restores the previous one.
#[test]
fn empty_handles_clear_and_reset_restores() {
    let store = RecordingSink::writable();
    let previous = install(&store, Some("s1"), None);
    assert!(previous.is_none());
    assert_eq!(accounting_session_id(), Some("s1".to_string()));

    let cleared = set_accounting_context(None, Some("s1"), None);
    assert!(cleared.is_some());
    assert_eq!(accounting_session_id(), None);

    let cleared = install(&store, Some(""), None);
    assert!(cleared.is_none());
    assert_eq!(accounting_session_id(), None);

    reset_accounting_context(cleared);
    assert_eq!(accounting_session_id(), None);
    reset_accounting_context(Some(AuxAccountingContext {
        session_id: "s1".to_string(),
        sink: store.clone() as Arc<dyn AuxUsageSink>,
    }));
    assert_eq!(accounting_session_id(), Some("s1".to_string()));
    reset_accounting_context(previous);
    assert_eq!(accounting_session_id(), None);
}
