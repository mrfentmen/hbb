//! Which credential a memoized `/models` catalog belongs to, in process and
//! on disk.
//!
//! PARITY: `agent/model_metadata_memo_keys.py` @ a6d60ed (whole module, lines
//! 1-40). An endpoint may answer `/models` differently, or not at all
//! (401/403), depending on the key, so a catalog fetched with one credential
//! must never answer a lookup made with another.
//!
//! Seam: upstream calls `agent.credential_persistence.fingerprint_secret_value`
//! (that row's hash). Here the fingerprint arrives as a closure, so the
//! memo-key contract is testable without the persistence layer; the caller
//! wires the real fingerprint. Divergence: upstream keys an "other callable"
//! api_key by `id(api_key)` (process-unique object identity); the caller
//! supplies that identity value as [`ApiKeyRef::Minted`] — an `Arc` pointer
//! address is the natural equivalent.

/// The credential a `/models` lookup was made with.
///
/// PARITY: the `api_key` shapes upstream line 23-28 handles: `None`, a plain
/// string key, a token source with a stable `cache_identity`, or any other
/// callable (keyed by object identity).
pub enum ApiKeyRef<'a> {
    /// No key: a keyless probe.
    None,
    /// A plain string key.
    Plain(&'a str),
    /// A token source with a stable `cache_identity` (two workspaces' sources
    /// get two slots; never minted per call).
    Source { cache_identity: &'a str },
    /// Any other callable credential: `identity` is its process-unique object
    /// identity (upstream `id(api_key)`), so a keyless 401 memoized as `{}` can
    /// never answer it without a request.
    Minted { identity: u64 },
}

/// In-process memo key: the URL plus a fingerprint of the credential's
/// identity.
///
/// PARITY: `endpoint_memo_key` (upstream lines 15-28). `fingerprint` is
/// `credential_persistence.fingerprint_secret_value`; an empty slot means the
/// keyless fingerprint.
pub fn endpoint_memo_key(
    normalized: &str,
    api_key: ApiKeyRef<'_>,
    fingerprint: impl Fn(Option<&str>) -> Option<String>,
) -> MemoKey {
    match api_key {
        ApiKeyRef::None => (normalized.to_owned(), fingerprint(None).unwrap_or_default()),
        ApiKeyRef::Plain(key) => (
            normalized.to_owned(),
            fingerprint(Some(key)).unwrap_or_default(),
        ),
        ApiKeyRef::Source { cache_identity } => (
            normalized.to_owned(),
            format!(
                "source:{}",
                fingerprint(Some(cache_identity)).unwrap_or_default()
            ),
        ),
        ApiKeyRef::Minted { identity } => (
            normalized.to_owned(),
            format!("minted:{identity:x}"),
        ),
    }
}

/// Disk memo key: keyless probes keep the bare URL, keyed ones get their own
/// entry.
///
/// PARITY: `endpoint_disk_slot` (upstream lines 31-40). `None` for a minted
/// slot: its in-process identity means nothing in another process, and one
/// shared slot would answer every other source's lookup with its catalog.
pub fn endpoint_disk_slot(memo_key: &MemoKey) -> Option<String> {
    let (normalized, slot) = memo_key;
    if slot.is_empty() {
        return Some(normalized.clone());
    }
    if slot.starts_with("minted:") {
        return None;
    }
    Some(format!("{normalized} [{slot}]"))
}

/// The memo key type: `(normalized_url, fingerprint_slot)`.
pub type MemoKey = (String, String);
