//! Ambient session-accounting context for auxiliary LLM calls.
//!
//! PARITY: `agent/aux_accounting.py` @ a6d60ed (whole module, lines 1-174).
//!
//! Aux calls (vision, compression, title generation, web_extract,
//! session_search, ...) go through the auxiliary client, which has no session
//! handle, so without this module their usage would be discarded. The agent
//! loop publishes its store handle and session id here (mirroring
//! [`crate::portal_tags`]) and the aux client records usage at its single
//! response-validation chokepoint. Upstream uses a `ContextVar`, so concurrent
//! agents are isolated and the value propagates to worker threads via
//! `tools.context` and to asyncio tasks automatically.
//!
//! DOCUMENTED DIVERGENCES:
//!
//! - `ContextVar` becomes a `thread_local!` slot, the same mapping
//!   [`crate::portal_tags`] uses: each worker thread starts with a fresh
//!   context, and the per-test-thread isolation the libtest harness gives
//!   matches the isolated-Python-`Context` test setup. Propagation onto worker
//!   threads stays with the future `runtime_session_store::call_off_event_loop`
//!   port; sinks run inline until then (PENDING SEAM).
//! - `writer_interface` (from `agent.agent_init_session`) is folded into
//!   [`set_accounting_context`]: the persistence handle wins when present and
//!   writable, otherwise the store records. A read-only handle is no writer,
//!   so the store beside it records. The read-only bit travels on
//!   [`AuxUsageSink::is_read_only`].
//! - `normalize_usage`, `with_served_service_tier`, and `estimate_usage_cost`
//!   live in the unported `agent.usage_pricing`. Callers pass the canonical
//!   buckets ([`CanonicalUsage`]) and a cost closure standing in for
//!   `estimate_usage_cost`; the closure signals failure with `None`, where
//!   Python raises and upstream logs-and-continues with no estimate. The exact
//!   `(model, provider, base_url, api_key)` the closure receives is the
//!   observable contract (upstream asserts the kwarg dict).
//! - `main_endpoint_pricing_key`'s config/backend reads (`load_config`,
//!   `main_endpoint_key_for`, `_runtime_main_value`, including the swallowed
//!   `ConfigBackendUnavailable`) belong to the unported config/runtime owners.
//!   Callers pass their resolved answer as
//!   [`AuxCallRoute::main_endpoint_key`]; `None` covers a credential-source
//!   owned endpoint and an unreadable config.
//! - `ServingCredential.of`'s duck typing (`_api_key_provider`,
//!   callable `.api_key`, `isinstance(api_key, str)`) becomes explicit flags
//!   on [`ServingCredential::of_client`]. A non-string, non-callable key
//!   (upstream: whole credential is `None`) is `api_key: None` here.
//! - Upstream swallows even record-path errors (best-effort accounting must
//!   never break an aux call). Rust sinks are infallible by signature, so
//!   there is nothing to swallow; a panicking sink propagates.
//! - [`record_aux_usage`] returns whether a row was recorded, a small
//!   Rust-visibility addition so the best-effort contract (no-op outside a
//!   turn, for excluded tasks, or without usage) is directly assertible.
//! - `ServingCredential` hides its key from `Debug` (upstream `repr=False`,
//!   and `str` falls back to `repr` there). No `Display` is provided.

use std::cell::RefCell;
use std::fmt;
use std::sync::Arc;

/// PARITY: `_EXCLUDED_TASKS` (upstream lines 25). MoA advisor/aggregator usage
/// is already folded into the main-loop delta; recording it here would
/// double-count.
const EXCLUDED_TASKS: &[&str] = &["moa_reference", "moa_aggregator"];

/// Whether `task` is excluded from aux recording (the MoA double-count guard).
///
/// PARITY: `task in _EXCLUDED_TASKS` (upstream line 122).
pub fn is_excluded_task(task: &str) -> bool {
    EXCLUDED_TASKS.contains(&task)
}

/// The credential an aux attempt that succeeded authenticated with, bound to
/// the URL it went to.
///
/// PARITY: `ServingCredential` (upstream lines 28-52). `api_key` is the
/// client's static key, or `None` when a credential source (key command,
/// Entra ID) served it: pricing never mints a token of its own.
/// Accounting-only; never persisted, and never shown in `Debug`.
pub struct ServingCredential {
    /// PARITY: `base_url` (upstream line 36).
    pub base_url: String,
    /// PARITY: `api_key` (upstream line 37, `repr=False`). Readable in code
    /// (upstream tests read it) but absent from `Debug`.
    pub api_key: Option<String>,
}

impl ServingCredential {
    /// Build directly (the dataclass init). Prefer [`ServingCredential::of_client`].
    pub fn new(base_url: &str, api_key: Option<&str>) -> Self {
        Self {
            base_url: base_url.to_string(),
            api_key: api_key.map(str::to_string),
        }
    }

    /// The *client's* credential: `None` without a URL or a readable key.
    ///
    /// PARITY: `ServingCredential.of` (upstream lines 38-49).
    /// `api_key_is_callable` is a wrapper client keeping a token source in
    /// `.api_key` (native Anthropic); `has_token_provider` is the SDK parking
    /// a token source in `_api_key_provider` (and writing each minted token
    /// into `.api_key`). Either yields a keyless credential rather than
    /// minting a token or sending a saved key. A string key is stripped, and
    /// an empty one becomes a keyless credential.
    pub fn of_client(
        base_url: &str,
        api_key: Option<&str>,
        api_key_is_callable: bool,
        has_token_provider: bool,
    ) -> Option<Self> {
        if base_url.is_empty() {
            return None;
        }
        if has_token_provider || api_key_is_callable {
            return Some(Self {
                base_url: base_url.to_string(),
                api_key: None,
            });
        }
        match api_key {
            Some(key) => {
                let trimmed = key.trim();
                Some(Self {
                    base_url: base_url.to_string(),
                    api_key: if trimmed.is_empty() {
                        None
                    } else {
                        Some(trimmed.to_string())
                    },
                })
            }
            None => None,
        }
    }

    /// Whether this credential went to `base_url` (trailing-slash
    /// insensitive, like the pricing lookup's host match).
    ///
    /// PARITY: `ServingCredential.serves` (upstream lines 51-52).
    pub fn serves(&self, base_url: Option<&str>) -> bool {
        match base_url {
            Some(url) if !url.is_empty() => {
                self.base_url.trim_end_matches('/') == url.trim_end_matches('/')
            }
            _ => false,
        }
    }
}

impl fmt::Debug for ServingCredential {
    /// PARITY: `field(repr=False)` plus the upstream test asserting the key
    /// appears in neither `repr` nor `str`. Only the URL prints.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ServingCredential")
            .field("base_url", &self.base_url)
            .finish_non_exhaustive()
    }
}

/// Canonical token buckets for one aux response.
///
/// PARITY: the `CanonicalUsage` fields `record_aux_usage` reads (upstream
/// lines 66-78, via `normalize_usage` + `with_served_service_tier`): the five
/// buckets that decide emptiness and fill the row. Normalization itself stays
/// with the future `usage_pricing` port.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct CanonicalUsage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
    pub reasoning_tokens: u64,
}

impl CanonicalUsage {
    /// Whether every bucket is zero (upstream line 136-140: no row then).
    pub fn is_empty(&self) -> bool {
        self.input_tokens == 0
            && self.output_tokens == 0
            && self.cache_read_tokens == 0
            && self.cache_write_tokens == 0
            && self.reasoning_tokens == 0
    }
}

/// One aux usage row, field-for-field what both upstream write paths carry.
///
/// PARITY: the `store.usage.record_auxiliary_usage(..., tokens=TokenCounts(
/// ...), estimated_cost_usd=...)` call and the `session_db.
/// record_auxiliary_usage(..., input_tokens=..., ..., estimated_cost_usd=...)`
/// call (upstream lines 155-172). Both carry the same fields; only the call
/// shape differs (`TokenCounts` struct vs flattened kwargs), so one record
/// type serves both sinks. `api_call_count` is absent: the store layer
/// hard-codes it to 1.
#[derive(Debug, Clone, PartialEq)]
pub struct AuxUsageRecord {
    pub session_id: String,
    pub task: String,
    pub model: String,
    pub billing_provider: Option<String>,
    pub billing_base_url: Option<String>,
    pub usage: CanonicalUsage,
    pub estimated_cost_usd: Option<f64>,
}

/// A winning usage writer: the store's own `record_auxiliary_usage` or the
/// writer handle standing beside it.
///
/// PARITY: `session_db` / `store.usage` (upstream lines 125, 155-172). The
/// trait erases which one won [`set_accounting_context`]'s
/// `writer_interface` selection; both write the same row. Read-only handles
/// report `true` so selection falls back to the store.
pub trait AuxUsageSink: Send + Sync + 'static {
    /// Write one aux usage row (best-effort upstream; infallible here).
    fn record_auxiliary_usage(&self, record: AuxUsageRecord);
    /// Whether this handle is read-only and must not win selection.
    ///
    /// PARITY: `persistence.read_only` in `writer_interface` (from
    /// `agent.agent_init_session`, upstream line 31).
    fn is_read_only(&self) -> bool {
        false
    }
}

/// The ambient accounting context: the winning sink plus the session id.
///
/// PARITY: the `(session_db, store, session_id)` triple in `_accounting`
/// (upstream lines 21, 64). The store-vs-handle choice is already resolved:
/// `sink` is the `writer_interface` winner.
#[derive(Clone)]
pub struct AuxAccountingContext {
    /// PARITY: `session_id` (upstream line 64).
    pub session_id: String,
    /// PARITY: `writer_interface(persistence, session_db)` when it is a
    /// writer, else `session_db` (upstream line 64).
    pub sink: Arc<dyn AuxUsageSink>,
}

thread_local! {
    /// PARITY: `_accounting: ContextVar[...]` (upstream line 21). A
    /// `ContextVar` is per-context and a Rust `thread_local!` is per-thread;
    /// each worker starts with a fresh context upstream, so the ambient
    /// accounting is invisible to other threads in both models.
    static ACCOUNTING: RefCell<Option<AuxAccountingContext>> = const { RefCell::new(None) };
}

/// Publish the active session's accounting handles; returns the token for
/// [`reset_accounting_context`].
///
/// PARITY: `set_accounting_context` (upstream lines 55-64). `None` handles
/// (no store / no session id) clear the context. Usage records through the
/// writer handle `persistence` when it stands beside `store` (present and not
/// read-only), else on `store` — the `writer_interface` rule.
pub fn set_accounting_context(
    store: Option<Arc<dyn AuxUsageSink>>,
    session_id: Option<&str>,
    persistence: Option<Arc<dyn AuxUsageSink>>,
) -> Option<AuxAccountingContext> {
    let context = match (store, session_id) {
        (Some(store), Some(session_id)) if !session_id.is_empty() => {
            let sink = match persistence {
                Some(handle) if !handle.is_read_only() => handle,
                _ => store,
            };
            Some(AuxAccountingContext {
                session_id: session_id.to_string(),
                sink,
            })
        }
        _ => None,
    };
    ACCOUNTING.with(|slot| std::mem::replace(&mut *slot.borrow_mut(), context))
}

/// Restore the previous accounting context (pair with
/// [`set_accounting_context`]).
///
/// PARITY: `reset_accounting_context` (upstream lines 67-72). Upstream falls
/// back to clearing on a foreign token; Rust tokens are same-thread by
/// construction, so the restore always applies and the fallback branch is
/// unreachable.
pub fn reset_accounting_context(token: Option<AuxAccountingContext>) {
    ACCOUNTING.with(|slot| *slot.borrow_mut() = token);
}

/// Return the ambient accounting session id, or `None` outside a turn.
pub fn accounting_session_id() -> Option<String> {
    ACCOUNTING.with(|slot| slot.borrow().as_ref().map(|context| context.session_id.clone()))
}

/// The key for the pricing lookup of `base_url`.
///
/// PARITY: `_pricing_api_key` (upstream lines 75-85). The serving attempt's
/// credential when it went to `base_url` (its static key, or none for a
/// credential source). Otherwise the runtime's key for the main endpoint —
/// passed in as `main_endpoint_key` (see module docs): `None` unless that URL
/// is the configured main endpoint with a saved key.
pub fn pricing_api_key(
    base_url: Option<&str>,
    serving: Option<&ServingCredential>,
    main_endpoint_key: Option<&str>,
) -> Option<String> {
    if let Some(serving) = serving {
        if serving.serves(base_url) {
            return serving.api_key.clone();
        }
    }
    main_endpoint_key
        .filter(|key| !key.is_empty())
        .map(str::to_string)
}

/// The aux response fields accounting reads.
///
/// PARITY: `response.model` (accurate after aux provider fallback, upstream
/// line 118) and `response.usage` (upstream line 128). The service-tier fold
/// (`with_served_service_tier`, upstream line 134) is the caller's: it
/// belongs to the future `usage_pricing` port and arrives inside `usage`.
pub struct AuxResponse {
    /// `None` or empty records as `"unknown"` (upstream line 141).
    pub model: Option<String>,
    /// Already-normalized buckets; `None` records nothing.
    pub usage: Option<CanonicalUsage>,
}

/// The originally-resolved route plus the resolved main-endpoint key.
///
/// PARITY: `provider`/`base_url` reflect the resolved route while the model
/// is read from the response itself (upstream lines 118-119, incl. #23270);
/// `serving` is the credential that served the call, for the pricing lookup
/// only (upstream lines 119, 144-145). Fallback-path calls omit route hints
/// (`None`); the row keeps the model with an empty route.
pub struct AuxCallRoute<'a> {
    pub provider: Option<&'a str>,
    pub base_url: Option<&'a str>,
    pub serving: Option<&'a ServingCredential>,
    /// The resolved `main_endpoint_pricing_key(base_url)` answer (see module
    /// docs); `None` for another host, a credential-source-owned endpoint,
    /// or unreadable config.
    pub main_endpoint_key: Option<&'a str>,
}

/// Record an auxiliary response's token usage against the ambient session.
///
/// PARITY: `record_aux_usage` (upstream lines 109-174). Strictly best-effort:
/// no-ops outside an agent turn, for main-loop-accounted tasks
/// (`moa_reference`, `moa_aggregator`), or without usage (missing or
/// all-zero). The cost estimate runs through `estimate_cost` with exactly the
/// `(model, usage, provider, base_url, api_key)` upstream passes to
/// `estimate_usage_cost`; a `None` answer (upstream: any raise) still records
/// the row without a cost. Returns whether a row was recorded.
pub fn record_aux_usage(
    response: AuxResponse,
    task: Option<&str>,
    route: AuxCallRoute<'_>,
    estimate_cost: &dyn Fn(
        &str,
        &CanonicalUsage,
        Option<&str>,
        Option<&str>,
        Option<&str>,
    ) -> Option<f64>,
) -> bool {
    let task = match task {
        Some(task) if !task.is_empty() && !is_excluded_task(task) => task,
        _ => return false,
    };
    let context = ACCOUNTING.with(|slot| slot.borrow().clone());
    let context = match context {
        Some(context) => context,
        None => return false,
    };
    let usage = match response.usage {
        Some(usage) if !usage.is_empty() => usage,
        _ => return false,
    };
    let model = match response.model {
        Some(model) if !model.is_empty() => model,
        _ => "unknown".to_string(),
    };
    let api_key = pricing_api_key(route.base_url, route.serving, route.main_endpoint_key);
    let estimated_cost_usd = estimate_cost(
        &model,
        &usage,
        route.provider,
        route.base_url,
        api_key.as_deref(),
    );
    context.sink.record_auxiliary_usage(AuxUsageRecord {
        session_id: context.session_id.clone(),
        task: task.to_string(),
        model,
        billing_provider: route.provider.map(str::to_string),
        billing_base_url: route.base_url.map(str::to_string),
        usage,
        estimated_cost_usd,
    });
    true
}
