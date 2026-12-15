//! `hermes-config`: `HERMES_HOME`, profiles, `config.yaml`, `.env`,
//! and auth presence for `hbb`.
//!
//! Week-one contract (`research/option-b/week-one.md`):
//!
//! ```text
//! HermesHome, Profile, Config, resolve_home, load, masked_view
//! ```
//!
//! - [`resolve_home`] / [`resolve_home_for`]: root from `$HERMES_HOME`
//!   else `$HOME/.hermes`; profile from an explicit name, the sticky
//!   `<root>/active_profile` file, or the default profile at the root.
//! - [`load`]: parse the profile's `config.yaml`. Unknown keys are
//!   tolerated and preserved on write; a missing file is an empty
//!   config, not an error.
//! - [`DotEnv`]: parse the profile's `.env` file. Process env wins
//!   over `.env` (SPEC §8.2); see [`lookup_env`]. Values are never
//!   logged.
//! - [`auth_file_present`]: whether `<root>/auth.json` exists.
//!   Presence only; the file is never read — its shape is not
//!   documented in the research files.
//! - [`masked_view`]: the config as YAML with every secret value
//!   replaced by `****`.
//! - [`Config::save`]: write back with timestamped backup, atomic
//!   replace, and confirmation for destructive changes; see
//!   [`write::save_text`].
//!
//! Defaults are minimal: only the values observed on the live install
//! and recorded in `research/notes.md` (`agent.max_turns` 150,
//! `terminal.backend` `local`) are used as fallbacks. No other schema
//! is invented; see [`Config`].
//!
//! This crate uses only `anyhow` from the workspace (no YAML crate is
//! available offline). The YAML subset parser lives in [`yaml`] and
//! documents its divergences there. There is no cargo/rustc in this VM,
//! so `cargo fmt`, `cargo clippy`, and `cargo test` have **not** been
//! run here; that is recorded in `agents/lyra-progress.md` (kept
//! outside the repo) and must be run on a machine with a toolchain
//! before this branch is considered verified.

pub mod home;
pub mod load;
pub mod mask;
pub mod write;
pub mod yaml;

pub use home::{resolve_home, resolve_home_for, HermesHome, Profile};
pub use load::{
    auth_file_present, env_file_present, load, lookup_env, parse_dotenv, Config, DotEnv,
};
pub use mask::{masked_view, MASK};
pub use write::{atomic_write, backup_file, restore_backup, save_text};
