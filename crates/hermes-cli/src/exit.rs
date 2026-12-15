//! Typed CLI errors and their stable exit codes (SPEC §14.3).
//!
//! Every failure the CLI can report maps to exactly one code:
//!
//! | Code | Meaning |
//! |---:|---|
//! | 0 | success |
//! | 1 | command failed / partial turn / budget exhausted |
//! | 2 | usage error or unsupported option |
//! | 3 | session owner lost while queued |
//! | 75 | transient provider failure where documented |
//! | 130 | interrupted |
//!
//! Usage errors from clap itself exit 2 by clap's own handling, which
//! matches this table; `--help` and `--version` exit 0.
//!
//! Only the variants this package constructs exist yet. The remaining SPEC
//! codes get their variants from the package that first constructs them:
//! R2 adds `TransientProvider` (75) and `Interrupted` (130); the queued
//! session owner-lost case (3) arrives with the session runtime.

use std::fmt;
use std::process::ExitCode;

/// A failure the CLI reports to the user, with its exit code attached.
#[derive(Debug)]
pub enum HbbError {
    /// Usage error or unsupported option (exit code 2).
    Usage(String),
    /// Command failed (exit code 1).
    Failed(String),
}

impl HbbError {
    /// The process exit code for this error (SPEC §14.3).
    pub fn code(&self) -> u8 {
        match self {
            HbbError::Usage(_) => 2,
            HbbError::Failed(_) => 1,
        }
    }

    /// The [`ExitCode`] for this error.
    pub fn exit_code(&self) -> ExitCode {
        ExitCode::from(self.code())
    }

    /// The message printed to stderr. Never contains a secret: callers must
    /// not put config values, keys, or tokens into an error.
    pub fn message(&self) -> &str {
        match self {
            HbbError::Usage(msg) | HbbError::Failed(msg) => msg,
        }
    }
}

impl fmt::Display for HbbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for HbbError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exit_codes_match_spec_14_3() {
        assert_eq!(HbbError::Failed("x".into()).code(), 1);
        assert_eq!(HbbError::Usage("x".into()).code(), 2);
    }
}
