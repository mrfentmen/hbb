//! One-time log note when a sudo password is sent to a terminal backend other
//! than the local one.
//!
//! PARITY: `terminal_backends/sudo_password_note.py` @ a6d60ed (60 LOC).
//!
//! Every backend that runs `sudo` receives the password (stdin or askpass), so
//! programs in that backend can read it. For container, cloud sandbox, SSH and
//! plugin backends that is another environment: the password should be valid
//! only there. One WARNING per backend class per process states that advice.
//! The message never contains the password.
//!
//! Python reads attributes off an environment object. Here callers implement
//! [`SudoBackend`] on the concrete backend type, which also supplies the
//! once-key (`TypeId`). The log target is pinned to the upstream logger name
//! so filter configuration is unchanged. Terminal backend types are not
//! ported yet; this is the seam they will use when they land.

use std::any::{type_name, TypeId};
use std::collections::HashSet;
use std::sync::OnceLock;

use parking_lot::Mutex;

const NOTE_TARGET: &str = "terminal_backends.sudo_password_note";

/// Environment-facing view used by [`note_sudo_password_sent`].
pub trait SudoBackend {
    /// True for the local machine backend. Mirrors `env.is_local` (default false).
    fn is_local(&self) -> bool {
        false
    }

    /// Registered plugin backend name, already lowercased and stripped by the
    /// registry. Mirrors `env._hermes_backend_name`.
    fn backend_name(&self) -> Option<&str> {
        None
    }
}

static NOTED: OnceLock<Mutex<HashSet<TypeId>>> = OnceLock::new();

fn noted() -> &'static Mutex<HashSet<TypeId>> {
    NOTED.get_or_init(|| Mutex::new(HashSet::new()))
}

/// Name the user configured for the backend: a plugin's registered name, else
/// one derived from the backend type (`DockerEnvironment` -> `docker`,
/// `VercelSandboxEnvironment` -> `vercel_sandbox`, `SSHEnvironment` -> `ssh`).
pub fn backend_label<T: SudoBackend + 'static>(env: &T) -> String {
    if let Some(stamped) = env.backend_name().map(str::trim) {
        if !stamped.is_empty() {
            return stamped.to_string();
        }
    }

    let mut name = type_name::<T>().rsplit("::").next().unwrap_or("");
    if let Some((before, _)) = name.split_once('<') {
        name = before;
    }
    let stripped = name.strip_suffix("Environment").unwrap_or(name);
    let name = if stripped.is_empty() { name } else { stripped };

    let mut label = String::with_capacity(name.len());
    let mut prev_lower_or_digit = false;
    for ch in name.chars() {
        // Python's `(?<=[a-z0-9])(?=[A-Z])` boundary, then `.lower()`.
        if ch.is_ascii_uppercase() && prev_lower_or_digit {
            label.push('_');
        }
        label.extend(ch.to_lowercase());
        prev_lower_or_digit = ch.is_ascii_lowercase() || ch.is_ascii_digit();
    }
    label
}

/// Log the one-time WARNING the first time this process sends a sudo password
/// to a non-local backend class. No-op for the local backend, no password, or
/// a password made only of newlines. Command text and stdin are untouched.
pub fn note_sudo_password_sent<T: SudoBackend + 'static>(env: &T, sudo_stdin: Option<&str>) {
    let Some(password) = sudo_stdin else {
        return;
    };
    if password.trim_matches('\n').is_empty() || env.is_local() {
        return;
    }

    let mut noted = noted().lock();
    if !noted.insert(TypeId::of::<T>()) {
        return;
    }

    log::warn!(target: NOTE_TARGET,
        "The sudo password is sent to the {} terminal backend, where programs running in it can read it. Use a password that is only valid there, or passwordless sudo in that environment's image, rather than the password of the machine running Hermes.",
        backend_label(env)
    );
}

/// Forget which backend classes were noted. Test seam for upstream's
/// `_reset_noted_backends`.
pub fn reset_noted_backends() {
    noted().lock().clear();
}
