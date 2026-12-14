//! Disposable R2 namespace scoping at the object-key boundary.
//!
//! PARITY: `scripts/releases/r2_scope.py` @ `a6d60ed` (whole module, 100 LOC).
//!
//! Upstream keeps disposable CI objects under `ci-disposable/<repo>/<run>/`
//! object-key prefixes, never in bucket names. An unset `R2_DISPOSABLE_RUN`
//! means production keys. Every error upstream raises as `ValueError` is a
//! typed [`ScopeError`] here with the same message.
//!
//! DOCUMENTED DIVERGENCES:
//! - `R2Scope::configured` takes no `repository` argument. Upstream accepts
//!   an ignored `repository=None` parameter; this port reads only the
//!   environment, like every caller does.
//! - Minimal copies of `scripts/releases/r2.py` helpers
//!   (`relative_artifact_path` with Windows-reserved rules, `rfc3986_encode`,
//!   `encode_key_path`, public-artifact-base validation) and of
//!   `hermes_cli.release_channels.public_base` are vendored here. The full
//!   R2 transport and channel publisher live in their own rows.

use std::env;

/// Production download origin when `CLOUDFLARE_R2_PUBLIC_URL` is unset.
/// Mirrors `scripts/releases/r2.py::DEFAULT_PUBLIC_URL`.
pub const DEFAULT_PUBLIC_URL: &str = "https://hermes-assets.nousresearch.com";

/// Typed mirror of every `ValueError` in `r2_scope.py` plus the vendored
/// validators it calls. `Display` text matches upstream exactly.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ScopeError {
    /// `require_run`: not `<run-id>`.
    #[error("Disposable R2 run must be <run-id>")]
    InvalidRun,
    /// `R2Scope.__post_init__`: malformed prefix.
    #[error("Invalid disposable R2 namespace")]
    InvalidNamespace,
    /// `R2Scope.configured`: bad or missing `GITHUB_REPOSITORY_ID`.
    #[error("Disposable R2 requires the GitHub repository ID")]
    MissingRepositoryId,
    /// `R2Scope.logical_key`: key outside the namespace.
    #[error("R2 listing escaped the disposable namespace")]
    EscapedNamespace,
    /// `R2Scope.bucket_url`: bad bucket name.
    #[error("Invalid R2 bucket name")]
    InvalidBucket,
    /// Vendored `r2.relative_artifact_path` rejection.
    #[error("Invalid release artifact path")]
    InvalidArtifactPath,
    /// Vendored `r2.public_artifact_url` base validation.
    #[error("Invalid public artifact base URL")]
    InvalidPublicBase,
    /// `R2Scope.public_base`: configured root already names a namespace.
    #[error("Configured R2 public root must not contain a disposable namespace")]
    DisposableInPublicRoot,
    /// `channel_public_base`: scoped but no public root configured.
    #[error("Disposable channels require the configured R2 public root")]
    MissingPublicRoot,
    /// `channel_public_base`: explicit URL disagrees with the scope.
    #[error("Disposable channel archive authority mismatch")]
    AuthorityMismatch,
    /// Vendored `release_channels.public_base` rejection.
    #[error("Invalid channel archive authority")]
    InvalidAuthority,
}

/// Upstream `_RUN_LEASE` (`[1-9][0-9]{0,19}`): 1-20 digits, no leading zero.
fn is_run_id(value: &str) -> bool {
    if value.is_empty() || value.len() > 20 {
        return false;
    }
    let mut chars = value.chars();
    match chars.next() {
        Some(c) if ('1'..='9').contains(&c) => (),
        _ => return false,
    }
    value.chars().all(|c| c.is_ascii_digit())
}

/// Upstream `require_run`: the workflow run id alone is the lease.
pub fn require_run(value: &str) -> Result<String, ScopeError> {
    if !is_run_id(value) {
        return Err(ScopeError::InvalidRun);
    }
    Ok(value.to_string())
}

/// Disposable-namespace scope. Empty `prefix` means production keys.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct R2Scope {
    prefix: String,
}

impl R2Scope {
    /// Validate `prefix` (`""` or `ci-disposable/<repo>/<run>/`).
    pub fn new(prefix: &str) -> Result<Self, ScopeError> {
        if !prefix.is_empty() {
            let inner = prefix
                .strip_prefix("ci-disposable/")
                .and_then(|s| s.strip_suffix('/'))
                .ok_or(ScopeError::InvalidNamespace)?;
            let mut parts = inner.split('/');
            match (parts.next(), parts.next(), parts.next()) {
                (Some(repo), Some(run), None) if is_run_id(repo) && is_run_id(run) => (),
                _ => return Err(ScopeError::InvalidNamespace),
            }
        }
        Ok(Self {
            prefix: prefix.to_string(),
        })
    }

    /// The raw prefix (`""` unscoped).
    pub fn prefix(&self) -> &str {
        &self.prefix
    }

    /// Whether a disposable namespace is active.
    pub fn is_scoped(&self) -> bool {
        !self.prefix.is_empty()
    }

    /// Pure core of `configured` for tests: empty `run` is unscoped.
    pub fn configured_with(run: &str, repository_id: &str) -> Result<Self, ScopeError> {
        if run.is_empty() {
            return Ok(Self::default());
        }
        require_run(run)?;
        if !is_run_id(repository_id) {
            return Err(ScopeError::MissingRepositoryId);
        }
        Ok(Self {
            prefix: format!("ci-disposable/{repository_id}/{run}/"),
        })
    }

    /// Upstream `configured`: opt-in via `R2_DISPOSABLE_RUN` alone.
    /// Unset means production keys.
    pub fn configured() -> Result<Self, ScopeError> {
        let run = env::var("R2_DISPOSABLE_RUN").unwrap_or_default();
        let repository_id = env::var("GITHUB_REPOSITORY_ID").unwrap_or_default();
        Self::configured_with(&run, &repository_id)
    }

    /// Upstream `key`: unscoped keys pass through unvalidated; scoped keys
    /// are validated then prefixed.
    pub fn key(&self, key: &str) -> Result<String, ScopeError> {
        if self.prefix.is_empty() {
            return Ok(key.to_string());
        }
        Ok(format!("{}{}", self.prefix, relative_artifact_path(key)?))
    }

    /// Upstream `listing_prefix`: `""` maps to the bare namespace.
    pub fn listing_prefix(&self, prefix: &str) -> Result<String, ScopeError> {
        if prefix.is_empty() {
            return Ok(self.prefix.clone());
        }
        let trailing = prefix.ends_with('/');
        let stripped = prefix.strip_suffix('/').unwrap_or(prefix);
        let mut out = self.key(stripped)?;
        if trailing {
            out.push('/');
        }
        Ok(out)
    }

    /// Upstream `logical_key`: strip the namespace, fail closed on escape.
    /// Unscoped (empty prefix) returns the key unchanged.
    pub fn logical_key(&self, key: &str) -> Result<String, ScopeError> {
        if !key.starts_with(&self.prefix) {
            return Err(ScopeError::EscapedNamespace);
        }
        Ok(key[self.prefix.len()..].to_string())
    }

    /// Upstream `bucket_url`: a slash in the bucket never scopes calls.
    pub fn bucket_url(&self, base: &str, bucket: &str) -> Result<String, ScopeError> {
        if !is_bucket_name(bucket) {
            return Err(ScopeError::InvalidBucket);
        }
        Ok(format!("{}/{}", trim_end_slash(base), bucket))
    }

    /// Upstream `object_url`: scoped key, segment-wise encoded.
    pub fn object_url(&self, base: &str, bucket: &str, key: &str) -> Result<String, ScopeError> {
        Ok(format!(
            "{}/{}",
            self.bucket_url(base, bucket)?,
            encode_key_path(&self.key(key)?)
        ))
    }

    /// Upstream `public_base`: the configured root plus the namespace.
    pub fn public_base(&self, base: &str) -> Result<String, ScopeError> {
        let root = trim_end_slash(base);
        if self.prefix.is_empty() {
            return Ok(root);
        }
        validate_public_artifact_base(&root)?;
        if format!("{root}/").contains("/ci-disposable/") {
            return Err(ScopeError::DisposableInPublicRoot);
        }
        Ok(format!("{root}/{}", trim_end_slash(&self.prefix)))
    }
}

fn is_bucket_name(bucket: &str) -> bool {
    let mut chars = bucket.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphanumeric() => (),
        _ => return false,
    }
    bucket
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
}

fn trim_end_slash(value: &str) -> String {
    value.trim_end_matches('/').to_string()
}

/// Upstream `channel_public_base` with explicit inputs (test seam).
pub fn channel_public_base_with(
    scope: &R2Scope,
    explicit: Option<&str>,
    configured: &str,
) -> Result<String, ScopeError> {
    if scope.is_scoped() {
        if configured.is_empty() {
            return Err(ScopeError::MissingPublicRoot);
        }
        let expected = scope.public_base(configured)?;
        if let Some(url) = explicit {
            if trim_end_slash(url) != expected {
                return Err(ScopeError::AuthorityMismatch);
            }
        }
        return Ok(expected);
    }
    if let Some(url) = explicit {
        return channel_archive_base(url);
    }
    if configured.is_empty() {
        return channel_archive_base(DEFAULT_PUBLIC_URL);
    }
    channel_archive_base(configured)
}

/// Upstream `channel_public_base`: scoped channels require the configured
/// root; unscoped channels fall back to the production origin.
pub fn channel_public_base(explicit: Option<&str>) -> Result<String, ScopeError> {
    let scope = R2Scope::configured()?;
    let configured = env::var("CLOUDFLARE_R2_PUBLIC_URL").unwrap_or_default();
    channel_public_base_with(&scope, explicit, &configured)
}

// ── Vendored from scripts/releases/r2.py ────────────────────────────────

/// Upstream `rfc3986_encode`: keep `[A-Za-z0-9-_.~]`, `%XX` the UTF-8 rest.
pub fn rfc3986_encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.' | '~') {
            out.push(ch);
        } else {
            let mut buf = [0u8; 4];
            for b in ch.encode_utf8(&mut buf).as_bytes() {
                out.push_str(&format!("%{b:02X}"));
            }
        }
    }
    out
}

/// Upstream `encode_key_path`: encode segment-wise, keep `/` separators.
pub fn encode_key_path(key: &str) -> String {
    key.split('/').map(rfc3986_encode).collect::<Vec<_>>().join("/")
}

fn is_reserved_stem(upper: &str) -> bool {
    matches!(
        upper,
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
            | "COM1" | "COM2" | "COM3" | "COM4" | "COM5" | "COM6" | "COM7" | "COM8"
            | "COM9" | "COM¹" | "COM²" | "COM³" | "LPT1" | "LPT2" | "LPT3" | "LPT4"
            | "LPT5" | "LPT6" | "LPT7" | "LPT8" | "LPT9" | "LPT¹" | "LPT²" | "LPT³"
    )
}

fn is_windows_reserved(value: &str) -> bool {
    for part in value.split('/') {
        if part != "." && part != ".." && (part.ends_with('.') || part.ends_with(' ')) {
            return true;
        }
        let stem = part.split('.').next().unwrap_or(part).trim_end_matches(' ');
        if is_reserved_stem(&stem.to_uppercase()) {
            return true;
        }
    }
    false
}

/// Upstream `relative_artifact_path`: reject before any normalization.
pub fn relative_artifact_path(value: &str) -> Result<String, ScopeError> {
    if value.is_empty()
        || value.starts_with('/')
        || value.split('/').any(|p| p.is_empty() || p == "." || p == "..")
        || value.chars().any(|c| matches!(c, '\\' | ':' | '%' | '?' | '#') || c <= ' ')
        || is_windows_reserved(value)
    {
        return Err(ScopeError::InvalidArtifactPath);
    }
    Ok(value.to_string())
}

fn split_base(value: &str) -> Result<(String, String, String), ScopeError> {
    let (scheme, rest) = value.split_once("://").ok_or(ScopeError::InvalidPublicBase)?;
    let end = rest.find(|c| c == '/' || c == '?' || c == '#').unwrap_or(rest.len());
    let authority = &rest[..end];
    let path = &rest[end..];
    if authority.contains('@') {
        return Err(ScopeError::InvalidPublicBase);
    }
    let host = if let Some(inner) = authority
        .strip_prefix('[')
        .and_then(|s| s.split(']').next())
    {
        inner.to_string()
    } else {
        authority.split(':').next().unwrap_or("").to_string()
    };
    Ok((scheme.to_lowercase(), host, path.to_string()))
}

fn is_loopback(host: &str) -> bool {
    matches!(host, "127.0.0.1" | "localhost" | "::1")
}

/// Validation half of upstream `r2.public_artifact_url` (the caller only
/// needs the fail-closed check on the configured root).
fn validate_public_artifact_base(base: &str) -> Result<(), ScopeError> {
    let err = || ScopeError::InvalidPublicBase;
    let (scheme, host, path) = split_base(base).map_err(|_| err())?;
    if host.is_empty()
        || base.contains('%')
        || base.contains('\\')
        || base.chars().any(|c| c <= ' ')
        || base.contains('?')
        || base.contains('#')
        || path.split('/').any(|p| p == "." || p == "..")
        || path.contains(';')
    {
        return Err(err());
    }
    if scheme == "https" || (scheme == "http" && is_loopback(&host)) {
        Ok(())
    } else {
        Err(err())
    }
}

// ── Vendored from hermes_cli/release_channels.py ─────────────────────────

/// Upstream `release_channels.public_base`: validate a channel archive
/// authority and strip trailing slashes.
pub fn channel_archive_base(value: &str) -> Result<String, ScopeError> {
    let err = || ScopeError::InvalidAuthority;
    let (scheme, host, path) = split_base(value).map_err(|_| err())?;
    if host.is_empty()
        || value.contains('%')
        || value.contains('\\')
        || value.contains(';')
        || value.chars().any(|c| c <= ' ')
        || value.contains('?')
        || value.contains('#')
        || path.split('/').any(|p| p == "." || p == "..")
    {
        return Err(err());
    }
    if scheme == "https" || (scheme == "http" && is_loopback(&host)) {
        Ok(trim_end_slash(value))
    } else {
        Err(err())
    }
}
