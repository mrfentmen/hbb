//! Encrypt or decrypt a PDF with passwords (AES-256 via pypdf).
//!
//! PARITY: `skills/productivity/pdf/scripts/pdf_secure.py` @ a6d60ed
//! (71 LOC). CLI surface: `pdf --encrypt|--decrypt -o OUTPUT`
//! with `--user-password`/`--owner-password` (encrypt) or `--password`
//! (decrypt); stdout is one JSON object
//! `{"output","action","page_count"}`; exit codes 0 ok, 2 usage or
//! missing `pypdf`, 3 state (`already encrypted` / `not encrypted`),
//! 4 wrong or missing `--password`.
//!
//! PORT SEAM: `Cargo.toml` is frozen and carries no PDF crate, so the
//! `pypdf` `PdfReader`/`PdfWriter` calls (open, `is_encrypted`,
//! `decrypt`, `append`, `encrypt(algorithm="AES-256")`, `write`) have no
//! Rust counterpart here. This module owns the pure parts — request
//! shape, exit-code/message mapping, owner-password default, action
//! selection, result JSON — and the [`SecureStore`] trait is the seam a
//! future PDF backend implements. Tests drive `decide`/`run` with a
//! `tests/`-local fake; production ships no fake.

use std::fmt;

/// Encrypt or decrypt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecureMode {
    Encrypt,
    Decrypt,
}

impl SecureMode {
    /// Wire value in [`SecureOutput`]: upstream `action` strings.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Encrypt => "encrypted",
            Self::Decrypt => "decrypted",
        }
    }
}

/// Typed CLI request. `mode` is exclusive by construction (upstream
/// `argparse` mutually-exclusive group, one required).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecureRequest {
    pub pdf: String,
    pub output: String,
    pub mode: SecureMode,
    pub user_password: Option<String>,
    pub owner_password: Option<String>,
    pub password: Option<String>,
}

impl SecureRequest {
    /// Upstream `--encrypt` arm.
    pub fn encrypt(
        pdf: impl Into<String>,
        output: impl Into<String>,
        user_password: impl Into<String>,
        owner_password: Option<String>,
    ) -> Self {
        Self {
            pdf: pdf.into(),
            output: output.into(),
            mode: SecureMode::Encrypt,
            user_password: Some(user_password.into()),
            owner_password,
            password: None,
        }
    }

    /// Upstream `--decrypt` arm.
    pub fn decrypt(
        pdf: impl Into<String>,
        output: impl Into<String>,
        password: Option<String>,
    ) -> Self {
        Self {
            pdf: pdf.into(),
            output: output.into(),
            mode: SecureMode::Decrypt,
            user_password: None,
            owner_password: None,
            password,
        }
    }

    /// Upstream `owner_password or user_password`.
    pub fn effective_owner_password(&self) -> Option<&str> {
        self.owner_password
            .as_deref()
            .or(self.user_password.as_deref())
    }
}

/// What the backend observed: `is_encrypted`, `decrypt(password)` outcome,
/// and `len(reader.pages)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PdfProbe {
    pub is_encrypted: bool,
    pub password_ok: bool,
    pub page_count: usize,
}

/// Success payload: upstream `json.dumps` object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecureOutput {
    pub output: String,
    pub action: SecureMode,
    pub page_count: usize,
}

impl SecureOutput {
    /// JSON object with upstream key order `output, action, page_count`.
    pub fn to_json_string(&self) -> String {
        serde_json::json!({
            "output": self.output,
            "action": self.action.as_str(),
            "page_count": self.page_count,
        })
        .to_string()
    }
}

/// Typed failures; `exit_code`/`stderr` match the script exactly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SecureError {
    /// `print("Error: --encrypt requires --user-password")`, exit 2.
    MissingUserPassword,
    /// `print("Error: input already encrypted; decrypt first")`, exit 3.
    AlreadyEncrypted,
    /// `print("Error: input is not encrypted")`, exit 3.
    NotEncrypted,
    /// `print("Error: wrong or missing --password")`, exit 4.
    WrongPassword,
    /// Empty `pdf`/`output` path (upstream `argparse` required-arg arm).
    Usage(String),
    /// `pypdf` not importable, exit 2. Carries the install hint.
    MissingDependency(String),
}

impl SecureError {
    /// Upstream process exit code.
    pub const fn exit_code(&self) -> i32 {
        match self {
            Self::MissingUserPassword | Self::Usage(_) | Self::MissingDependency(_) => 2,
            Self::AlreadyEncrypted | Self::NotEncrypted => 3,
            Self::WrongPassword => 4,
        }
    }

    /// Upstream stderr line.
    pub fn stderr(&self) -> String {
        match self {
            Self::MissingUserPassword => "Error: --encrypt requires --user-password".to_string(),
            Self::AlreadyEncrypted => "Error: input already encrypted; decrypt first".to_string(),
            Self::NotEncrypted => "Error: input is not encrypted".to_string(),
            Self::WrongPassword => "Error: wrong or missing --password".to_string(),
            Self::Usage(message) | Self::MissingDependency(message) => message.clone(),
        }
    }

    /// Upstream missing-`pypdf` stderr line.
    pub fn missing_pypdf() -> Self {
        Self::MissingDependency(
            "Missing dependency: 'pypdf' is not importable here; rerun with the documents interpreter $PY from the pdf skill's Prerequisites setup block".to_string(),
        )
    }
}

impl fmt::Display for SecureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.stderr())
    }
}

impl std::error::Error for SecureError {}

/// PDF backend seam: `probe` mirrors `PdfReader` + `is_encrypted` +
/// `decrypt`; `store` mirrors `append` + `encrypt(AES-256)`/`write`.
pub trait SecureStore {
    fn probe(&self, pdf: &str, password: Option<&str>) -> Result<PdfProbe, SecureError>;
    fn store(&self, req: &SecureRequest, probe: &PdfProbe) -> Result<usize, SecureError>;
}

/// Pure action selection from an observed probe.
pub fn decide(req: &SecureRequest, probe: &PdfProbe) -> Result<SecureMode, SecureError> {
    if req.pdf.is_empty() {
        return Err(SecureError::Usage("Error: missing input pdf path".to_string()));
    }
    if req.output.is_empty() {
        return Err(SecureError::Usage("Error: missing --output".to_string()));
    }
    match req.mode {
        SecureMode::Encrypt => {
            let user = req.user_password.as_deref().unwrap_or("");
            if user.is_empty() {
                return Err(SecureError::MissingUserPassword);
            }
            if probe.is_encrypted {
                return Err(SecureError::AlreadyEncrypted);
            }
            Ok(SecureMode::Encrypt)
        }
        SecureMode::Decrypt => {
            if !probe.is_encrypted {
                return Err(SecureError::NotEncrypted);
            }
            let supplied = req.password.as_deref().unwrap_or("");
            if supplied.is_empty() || !probe.password_ok {
                return Err(SecureError::WrongPassword);
            }
            Ok(SecureMode::Decrypt)
        }
    }
}

/// Probe, decide, store, summarize. Pure orchestration over the seam.
pub fn run(store: &dyn SecureStore, req: &SecureRequest) -> Result<SecureOutput, SecureError> {
    let probe = store.probe(&req.pdf, req.password.as_deref())?;
    let action = decide(req, &probe)?;
    let page_count = store.store(req, &probe)?;
    Ok(SecureOutput {
        output: req.output.clone(),
        action,
        page_count,
    })
}
