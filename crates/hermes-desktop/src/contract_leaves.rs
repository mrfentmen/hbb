//! Pure Desktop contract leaves (P6).
//!
//! PARITY: these modules port the *pure* subset of `apps/desktop` and
//! `apps/shared` @ a6d60ed. React hooks, browser-only side effects, and
//! re-export shims stay in the webview and are not represented here.
//!
//! Every function in this file is a direct translation of a TypeScript
//! function or constant with no browser/Electron dependency. Cases that
//! depend on JS runtime objects (`ArrayBuffer`, `Uint8Array`, `Blob`) cross
//! the seam as byte slices and are documented at the function.

pub mod window_size_types {
    //! PARITY: `apps/desktop/electron/window-size-types.ts` @ a6d60ed.

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum WindowSizeMode {
        Normal,
        Onboarding,
    }

    impl WindowSizeMode {
        pub fn as_str(self) -> &'static str {
            match self {
                Self::Normal => "normal",
                Self::Onboarding => "onboarding",
            }
        }

        pub fn parse(value: &str) -> Option<Self> {
            match value {
                "normal" => Some(Self::Normal),
                "onboarding" => Some(Self::Onboarding),
                _ => None,
            }
        }
    }
}

pub mod drop_affordance {
    //! PARITY: `apps/desktop/src/app/chat/composer/drop-affordance.ts` @ a6d60ed.

    pub const COMPOSER_DROP_FADE_CLASS: &str = "transition-opacity duration-150 ease-out";
    pub const COMPOSER_DROP_ACTIVE_CLASS: &str = "opacity-60";
}

pub mod interpolation {
    //! PARITY: `apps/shared/src/interpolation.ts` @ a6d60ed.
    //!
    //! The TS module exports one global regex and a predicate. Rust keeps the
    //! regex source as a constant and implements the predicate directly, which
    //! also makes the JS "dot does not match newline" rule explicit.

    pub const INTERPOLATION_RE: &str = r"\{!(.+?)\}";

    /// `/\{!.+?\}/.test(s)` — at least one non-newline character between the
    /// delimiters, with no newline crossing.
    pub fn has_interpolation(value: &str) -> bool {
        let mut cursor = 0;
        while let Some(open) = value[cursor..].find("{!") {
            let inner_start = cursor + open + 2;
            let Some(close) = value[inner_start..].find('}') else {
                return false;
            };
            let inner = &value[inner_start..inner_start + close];
            if !inner.is_empty() && !inner.contains('\n') {
                return true;
            }
            cursor = inner_start;
        }
        false
    }
}

pub mod thread_types {
    //! PARITY: `apps/desktop/src/components/assistant-ui/thread/types.ts` @ a6d60ed.

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct RestoreMessageTarget {
        pub text: String,
        /// TS `number | null`; the renderer only uses an integer ordinal.
        pub user_ordinal: Option<i64>,
    }
}

pub mod onboarding_phase {
    //! PARITY: `apps/desktop/src/store/onboarding-phase.ts` @ a6d60ed.

    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
    pub enum OnboardingPhase {
        #[default]
        Idle,
        Shown,
        Done,
        Failed,
        Skipped,
    }

    impl OnboardingPhase {
        pub fn as_str(self) -> &'static str {
            match self {
                Self::Idle => "idle",
                Self::Shown => "shown",
                Self::Done => "done",
                Self::Failed => "failed",
                Self::Skipped => "skipped",
            }
        }

        pub fn parse(value: &str) -> Option<Self> {
            match value {
                "idle" => Some(Self::Idle),
                "shown" => Some(Self::Shown),
                "done" => Some(Self::Done),
                "failed" => Some(Self::Failed),
                "skipped" => Some(Self::Skipped),
                _ => None,
            }
        }
    }
}

pub mod roster_source_status {
    //! PARITY: `apps/desktop/electron/roster-source-status.ts` @ a6d60ed.

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct RosterSource {
        /// TS `string[] | null`.
        pub profiles: Option<Vec<String>>,
        pub error: Option<String>,
        pub needs_sign_in: bool,
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct RosterSourceStatus {
        pub reachable: bool,
        /// Only present when the upstream object spread a truthy `error`.
        pub error: Option<String>,
        /// Only true when upstream's `needsSignIn` was truthy.
        pub needs_sign_in: bool,
    }

    pub fn roster_source_status(source: &RosterSource) -> RosterSourceStatus {
        let reachable = source.profiles.is_some()
            && source
                .error
                .as_deref()
                .map(|error| error.is_empty() || error == "connect-on-demand")
                .unwrap_or(true);
        RosterSourceStatus {
            reachable,
            error: source.error.clone().filter(|error| !error.is_empty()),
            needs_sign_in: source.needs_sign_in,
        }
    }
}

pub mod embed_size {
    //! PARITY: `apps/desktop/src/components/assistant-ui/embeds/embed-size.ts` @ a6d60ed.

    pub const EMBED_MAX_H: &str = "33dvh";
    pub const EMBED_DEFAULT_H: u32 = 320;
}

pub mod embed_types {
    //! PARITY: `apps/desktop/src/components/assistant-ui/embeds/types.ts` @ a6d60ed.

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct RichFenceProps {
        pub code: String,
        /// TS optional boolean: `None` is `undefined`, `Some(false)` is an
        /// explicit not-streaming value. Renderers only test truthiness.
        pub streaming: Option<bool>,
    }
}

pub mod profile_id {
    //! PARITY: `apps/shared/src/profile-id.ts` @ a6d60ed.
    //!
    //! TS exports the regex; Rust exposes both the source and the predicate so
    //! callers cannot drift on the anchoring rule. Trailing-newline handling is
    //! deliberately stricter here: every Rust caller trims before validating.

    pub const PROFILE_ID_ARG_RE: &str = r"^[a-z0-9][a-z0-9_-]{0,63}$";

    pub fn is_valid_profile_id(value: &str) -> bool {
        let bytes = value.as_bytes();
        (1..=64).contains(&bytes.len())
            && (bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit())
            && bytes[1..]
                .iter()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'_' || *byte == b'-')
    }
}

pub mod version_label {
    //! PARITY: `apps/desktop/src/lib/version-label.ts` @ a6d60ed.

    /// `version.replace(/^v/, '').replace(/(\+\d+)\.g[0-9a-f]+(?:\.dirty)?$/i, '$1')`
    pub fn short_version(version: &str) -> String {
        let without_v = version.strip_prefix('v').unwrap_or(version);
        let Some(plus) = without_v.rfind('+') else {
            return without_v.to_string();
        };
        let tail = &without_v[plus + 1..];
        let Some(dot) = tail.find('.') else {
            return without_v.to_string();
        };
        let digits = &tail[..dot];
        if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
            return without_v.to_string();
        }
        let rest = &tail[dot..];
        let rest = if rest.to_ascii_lowercase().ends_with(".dirty") {
            &rest[..rest.len() - ".dirty".len()]
        } else {
            rest
        };
        let Some(sha) = rest.strip_prefix(".g").or_else(|| rest.strip_prefix(".G")) else {
            return without_v.to_string();
        };
        if sha.is_empty() || !sha.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return without_v.to_string();
        }
        format!("{}+{}", &without_v[..plus], digits)
    }
}

pub mod docs {
    //! PARITY: `apps/desktop/src/lib/docs.ts` @ a6d60ed.

    pub const DESKTOP_DOCS_URL: &str =
        "https://hermes-agent.nousresearch.com/docs/user-guide/desktop";
}

pub mod base64 {
    //! PARITY: `apps/desktop/src/lib/base64.ts` @ a6d60ed (`bytesToBase64`).
    //!
    //! `ArrayBuffer` and `Uint8Array` both cross the seam as `&[u8]`; the
    //! browser-only `blobToDataUrl` stays with the webview.

    use ::base64::engine::general_purpose::STANDARD;
    use ::base64::Engine as _;

    pub fn bytes_to_base64(bytes: &[u8]) -> String {
        STANDARD.encode(bytes)
    }
}
