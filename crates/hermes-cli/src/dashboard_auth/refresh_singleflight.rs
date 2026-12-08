//! Single-flight + short replay cache for rotating refresh tokens.
//!
//! PARITY: `hermes_cli/dashboard_auth/refresh_singleflight.py` @ a6d60ed
//! (whole module, 136 lines). Rotating refresh tokens with reuse detection
//! make replaying an already-rotated RT fatal, so parallel bursts (desktop +
//! browser on wake) must let exactly ONE request reach the provider and hand
//! the rotated session to the rest.
//!
//! Keying: the flight/cache key is `(provider identity, sha256(token))` — a
//! provider hint only orders discovery, it must neither split one rotating
//! credential's lock nor let an unrelated provider reuse its result. Raw
//! refresh tokens are never keys. Provider identity is the `Arc` pointer
//! (replacement, including same-name scoped registrations, invalidates
//! identity; the cache entry holds an `Arc` clone so the address cannot be
//! recycled while the entry is live).
//!
//! Only successes and dead-token failures are cached. A success is cached
//! only when the provider reports `refresh_reuse_detection` (default true);
//! a used refresh token that stays valid must never be served a rotation
//! that a logout has since revoked. [`forget`] follows the rotation chain in
//! both directions and bumps the generation of in-flight refreshes so a
//! result that started before logout cannot be cached afterwards.
//! `ProviderError` and panics are never cached. Synchronous and
//! network-bound: async callers run it in a threadpool upstream; here
//! callers pass a sync closure (the provider's blocking refresh path).

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

use super::base::{DashboardAuthProvider, ProviderError, Session};
use super::request_utils::{scan_session_providers, ScanOutcome};

/// Success TTL: covers the window between the winning response and the
/// siblings' arrival (a waking laptop can spread its burst over many
/// seconds).
///
/// PARITY: `_SUCCESS_TTL` (upstream line 33).
pub const SUCCESS_TTL: Duration = Duration::from_secs(30);
/// Failure TTL: only absorbs a retry storm against a token the provider
/// has already declared dead.
///
/// PARITY: `_FAILURE_TTL` (upstream line 34).
pub const FAILURE_TTL: Duration = Duration::from_secs(5);
/// Global cap on cache entries.
///
/// PARITY: `_MAX_ENTRIES` (upstream line 35).
pub const MAX_ENTRIES: usize = 256;

type ProviderId = usize;
type TokenDigest = [u8; 32];

#[derive(Clone)]
struct CacheEntry {
    expires: Instant,
    // The provider itself: replacement (including same-name scoped
    // registrations) invalidates identity. Holding one `Arc` clone pins the
    // allocation, so a fresh provider can never recycle the address behind a
    // live cache key (upstream's `id()` rationale).
    #[allow(dead_code)]
    provider: Arc<dyn DashboardAuthProvider>,
    /// `None` = the provider declared this token dead.
    session: Option<Session>,
}

/// Per-key flight: one owner runs the provider call while joiners wait.
struct Flight {
    /// True while a caller owns the provider call.
    owned: Mutex<bool>,
    finished: Condvar,
    /// Bumped by [`forget`] for this login: a refresh that started before
    /// its logout must not cache.
    generation: AtomicU64,
    /// Callers currently holding this flight (removed at zero).
    users: AtomicUsize,
}

fn new_flight() -> Arc<Flight> {
    Arc::new(Flight {
        owned: Mutex::new(false),
        finished: Condvar::new(),
        generation: AtomicU64::new(0),
        users: AtomicUsize::new(0),
    })
}

type FlightKey = (ProviderId, TokenDigest);

#[derive(Default)]
struct State {
    cache: HashMap<FlightKey, CacheEntry>,
    flights: HashMap<FlightKey, Arc<Flight>>,
}

static STATE: OnceLock<Mutex<State>> = OnceLock::new();

fn state() -> &'static Mutex<State> {
    STATE.get_or_init(|| Mutex::new(State::default()))
}

fn provider_id(provider: &Arc<dyn DashboardAuthProvider>) -> ProviderId {
    Arc::as_ptr(provider) as *const () as usize
}

fn token_digest(token: &str) -> TokenDigest {
    Sha256::digest(token.as_bytes()).into()
}

/// Drop expired entries, then evict earliest-expiry first past the cap.
///
/// PARITY: `_prune` (upstream lines 52-56).
fn prune_locked(state: &mut State, now: Instant) {
    state.cache.retain(|_, entry| entry.expires > now);
    while state.cache.len() > MAX_ENTRIES {
        let oldest = state
            .cache
            .iter()
            .min_by_key(|(_, entry)| entry.expires)
            .map(|(key, _)| *key);
        match oldest {
            Some(key) => {
                state.cache.remove(&key);
            }
            None => break,
        }
    }
}

/// Drop every replayable result of the login `refresh_token` belongs to
/// (logout), following the rotation chain both ways.
///
/// PARITY: `forget` (upstream lines 39-64).
pub fn forget(refresh_token: &str) {
    let mut linked: HashSet<TokenDigest> = HashSet::from([token_digest(refresh_token)]);
    let mut state = state().lock().unwrap_or_else(|e| e.into_inner());
    loop {
        let mut changed = false;
        let keys: Vec<FlightKey> = state.cache.keys().copied().collect();
        for key in keys {
            let Some(entry) = state.cache.get(&key) else {
                continue;
            };
            let issued = entry
                .session
                .as_ref()
                .filter(|session| !session.refresh_token.is_empty())
                .map(|session| token_digest(&session.refresh_token));
            let linked_issued = issued.is_some_and(|digest| linked.contains(&digest));
            if linked.contains(&key.1) || linked_issued {
                state.cache.remove(&key);
                linked.insert(key.1);
                if let Some(digest) = issued {
                    linked.insert(digest);
                }
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    // Only this login's flights: another login's burst keeps sharing its one
    // rotation. The generation is an atomic so this cannot deadlock against a
    // worker that is holding the flight gate across the provider call.
    for (key, flight) in state.flights.iter() {
        if linked.contains(&key.1) {
            flight.generation.fetch_add(1, Ordering::SeqCst);
        }
    }
}

/// Release one flight user; remove the flight when the last caller leaves.
fn release_locked(state: &mut State, key: &FlightKey, flight: &Arc<Flight>) {
    if flight.users.fetch_sub(1, Ordering::SeqCst) == 1 {
        let same = state
            .flights
            .get(key)
            .is_some_and(|slot| Arc::ptr_eq(slot, flight));
        if same {
            state.flights.remove(key);
        }
    }
}

/// Refresh one provider under the single-flight for `(provider, token)`.
///
/// Returns the session (`None` = dead token). Concurrent callers for the
/// same key wait for the owner, then take the cached result; a result the
/// owner did not cache (unreachable, panic, or a provider with
/// `refresh_reuse_detection = false`) lets the next waiter run its own
/// provider call, exactly like upstream's per-caller cache check under
/// `flight.lock`.
///
/// PARITY: `_refresh_provider` (upstream lines 59-83).
pub fn refresh_provider_coalesced(
    provider: &Arc<dyn DashboardAuthProvider>,
    token: &str,
    call: impl FnOnce() -> Result<Session, RefreshCallError>,
) -> Result<Option<Session>, ProviderError> {
    let key = (provider_id(provider), token_digest(token));
    loop {
        let flight = {
            let mut state = state().lock().unwrap_or_else(|e| e.into_inner());
            prune_locked(&mut state, Instant::now());
            let flight = state
                .flights
                .entry(key)
                .or_insert_with(new_flight)
                .clone();
            flight.users.fetch_add(1, Ordering::SeqCst);
            flight
        };
        // Fast path: a completed flight already cached the answer.
        {
            let mut state = state().lock().unwrap_or_else(|e| e.into_inner());
            prune_locked(&mut state, Instant::now());
            if let Some(entry) = state.cache.get(&key) {
                if entry.expires > Instant::now() {
                    let session = entry.session.clone();
                    release_locked(&mut state, &key, &flight);
                    return Ok(session);
                }
            }
        }
        let mut guard = flight
            .owned
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if *guard {
            while *guard {
                guard = flight
                    .finished
                    .wait(guard)
                    .unwrap_or_else(|e| e.into_inner());
            }
            drop(guard);
            // Either the winner cached a result (next fast path returns it)
            // or it did not, and this caller gets its own provider call.
            let mut state = state().lock().unwrap_or_else(|e| e.into_inner());
            release_locked(&mut state, &key, &flight);
            continue;
        }
        *guard = true;
        let generation = flight.generation.load(Ordering::SeqCst);
        drop(guard);

        let outcome: Result<Option<Session>, ProviderError> = match catch_refresh(call) {
            Ok(session) => {
                store_locked(
                    &key,
                    provider,
                    Some(session.clone()),
                    SUCCESS_TTL,
                    generation,
                    &flight,
                );
                Ok(Some(session))
            }
            Err(RefreshCallError::Expired) => {
                store_locked(
                    &key,
                    provider,
                    None,
                    FAILURE_TTL,
                    generation,
                    &flight,
                );
                Ok(None)
            }
            Err(RefreshCallError::Unreachable(err)) => Err(err),
            Err(RefreshCallError::Panic) => Err(ProviderError(
                "refresh provider panicked; not cached".to_string(),
            )),
        };

        {
            let mut state = state().lock().unwrap_or_else(|e| e.into_inner());
            release_locked(&mut state, &key, &flight);
        }
        let mut guard = flight
            .owned
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *guard = false;
        flight.finished.notify_all();
        return outcome;
    }
}

/// Cache `session` unless [`forget`] bumped the flight generation during the
/// call. A success is skipped when the provider disables reuse detection; a
/// dead-token failure is always cached.
fn store_locked(
    key: &FlightKey,
    provider: &Arc<dyn DashboardAuthProvider>,
    session: Option<Session>,
    ttl: Duration,
    generation: u64,
    flight: &Arc<Flight>,
) {
    if flight.generation.load(Ordering::SeqCst) != generation {
        return;
    }
    if session.is_some() && !provider.refresh_reuse_detection() {
        return;
    }
    let mut state = state().lock().unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    state.cache.insert(
        *key,
        CacheEntry {
            expires: now + ttl,
            provider: Arc::clone(provider),
            session,
        },
    );
    prune_locked(&mut state, now);
}

fn catch_refresh(
    call: impl FnOnce() -> Result<Session, RefreshCallError>,
) -> Result<Session, RefreshCallError> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(call)) {
        Ok(result) => result,
        Err(_) => Err(RefreshCallError::Panic),
    }
}

/// Errors from the blocking provider refresh call.
pub enum RefreshCallError {
    /// The provider declared the token dead (cached briefly).
    Expired,
    /// Backing store unreachable (never cached).
    Unreachable(ProviderError),
    /// A panicking provider (never cached; the flight still completes).
    Panic,
}

/// Rotate `token` through the provider stack with per-provider single-flight.
///
/// `(Session, provider_name)` or `None` when every provider rejects the
/// token; `Err(ProviderError)` propagates when nothing rotated and one
/// provider was unreachable (callers keep their 503-not-relogin handling).
///
/// PARITY: `refresh_session_coalesced` (upstream lines 108-136).
pub fn refresh_session_coalesced(
    token: &str,
    provider_hint: Option<&str>,
    rejected: &mut Vec<String>,
    refresh: &impl Fn(&Arc<dyn DashboardAuthProvider>, &str) -> Result<Session, RefreshCallError>,
) -> Result<Option<(Session, String)>, ProviderError> {
    scan_session_providers(provider_hint, |provider| {
        match refresh_provider_coalesced(provider, token, || refresh(provider, token)) {
            Ok(Some(session)) => {
                let name = provider.name().to_string();
                ScanOutcome::Done((session, name))
            }
            Ok(None) => {
                rejected.push(provider.name().to_string());
                ScanOutcome::Next
            }
            Err(_) => ScanOutcome::Unreachable,
        }
    })
}

/// Test-only: drop all flights and cache entries.
pub fn reset_for_tests() {
    let mut state = state().lock().unwrap_or_else(|e| e.into_inner());
    state.cache.clear();
    state.flights.clear();
}
