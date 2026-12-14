//! Rust namespace for `tools/connectors/gateway/__init__.py` @ `a6d60ed`.
//!
//! PARITY: upstream is a 33-line docstring-only package facade. It imports
//! nothing at package load, so `wire`, `errors`, `names`, `config`, `merge`,
//! `client` and `bridge` stay independent siblings and core reaches them only
//! through `tools.connectors.dispatch`. There is no `__all__` and no runtime
//! behavior in the facade itself.
//!
//! Rust has no import-time side effects. This facade publishes the documented
//! module manifest and resolves a module's job at call time. It re-exports
//! none of the siblings, registers no tool, and builds no schema.
//!
//! DIVERGENCE: Python enforces the layering by review; here it is data in the
//! manifest, not a compiler-enforced module boundary.

/// Upstream gateway modules in docstring order, each with its documented job.
pub const MODULES: &[(&str, &str)] = &[
    (
        "wire",
        "leaf pydantic v2 models for the four gateway routes plus route path constants; no pydantic model escapes wire/client; everything above sees plain dicts and frozen dataclasses",
    ),
    (
        "errors",
        "stdlib-only ToolGatewayError family, the ONE gateway error-envelope parser, and the single producer of the connection-required payload shown to the model",
    ),
    (
        "names",
        "stdlib-only connectors__<connector>__<tool> name codec; parsing never raises, so a malformed name is a per-entry error and sibling calls still run",
    ),
    (
        "config",
        "tools.connectors config gate; availability fails closed on the config flag AND the managed Nous tools entitlement",
    ),
    (
        "merge",
        "PURE partition/splice/render with no I/O and no exceptions; position in the original calls[] array is the only correlation key, the wire index field is never trusted",
    ),
    ("client", "the HTTP client for connector routes"),
    (
        "bridge",
        "the only module core imports; every entry point is TOTAL and catches its own exceptions because the bridge branch bypasses the registry catch-wrap; approval is settled by core before the call, so denied entries never reach it",
    ),
];

/// Documented job of a sibling module, or `None` for an unlisted name.
pub fn module_purpose(name: &str) -> Option<&'static str> {
    MODULES
        .iter()
        .find(|(module, _)| *module == name)
        .map(|(_, purpose)| *purpose)
}
