//! Rebind modules a long-lived process still holds under their pre-move names.
//!
//! PARITY: `hermes_agent/compat/loaded_modules.py` @ a6d60ed (whole module,
//! 33 LOC). A process that outlived an update keeps one object per module
//! when a package moves. Such a process holds the modules it had loaded,
//! with their state, under their old names. Code it loads after the update
//! imports the current names, and a second copy of a module would not see
//! that state (a notifier registered on the gate, a table of live sessions).
//! A moved package's `__init__` calls [`rebind_loaded_modules`] before
//! anything imports its children. In a process started on the current layout
//! an old name is an alias of the current module, so nothing is rebound.
//!
//! Rust has no import machinery, so the process state upstream operates on
//! is an explicit model, mirroring what the upstream test fixtures inject
//! (they patch `sys.modules` entries and the `MOVES` table):
//!
//! - `sys.modules` is [`SysModules`], a name → module-object registry;
//!   module identity is [`ModuleId`] (Python's `is`).
//! - A module object is [`ModuleObject`]: `is_package` models
//!   `hasattr(module, "__path__")`, `initializing` models
//!   `getattr(module.__spec__, "_initializing", False)` (an absent spec
//!   defaults to false, like the `getattr` default), and `attributes` holds
//!   the child modules bound on the object (`setattr(package, "child",
//!   module)`).
//! - The moves table is [`Moves`] `{ loaded, tree }`. `loaded` is the table
//!   the process read at startup (`from hermes_agent.compat.moves import
//!   MOVES`); `tree` stands for the rows the tree the process now runs
//!   carries. Upstream obtains those by re-executing `moves.py` from disk
//!   (`runpy.run_path`) when `loaded` has no row targeting `package`; the
//!   Rust runtime never executes a Python file (the Python tree is a test
//!   oracle only), so the caller supplies `tree` and the selection rule is
//!   preserved: `loaded` when it targets `package`, `tree` otherwise.
//!
//! Divergences beyond those seams:
//!
//! - Python raises `KeyError(package)` from the `setattr` when the package
//!   object is absent; the port returns [`RebindError::PackageNotLoaded`],
//!   after the same partial mutation (`sys.modules[current]` is inserted
//!   first, as upstream does).
//! - Python dicts iterate in insertion order; the port uses `BTreeMap`.
//!   The outcome is order-independent: candidates are independent of each
//!   other and the only cross-candidate state (live `sys.modules`
//!   membership) is only ever filled by insertions.
//! - `current_name` is re-declared locally instead of imported from
//!   `compat.finder`: `hermes_agent.compat.finder` is a separate inventory
//!   key owned by another lane, and unmerged branches never import across
//!   lanes. Only the longest-dotted-prefix resolution is needed here; the
//!   finder's alias loader and spec machinery are out of scope.

use std::collections::BTreeMap;

/// The old-name → current-name table, in its two lives.
///
/// PARITY: `hermes_agent.compat.moves.MOVES` is a separate inventory key;
/// its rows are injected here, never re-declared, so the two lanes cannot
/// drift.
#[derive(Clone, Debug, Default)]
pub struct Moves {
    /// Rows the process read at startup: `from hermes_agent.compat.moves
    /// import MOVES`.
    pub loaded: BTreeMap<String, String>,
    /// Rows the tree the process now runs carries. Upstream reads them by
    /// re-executing `moves.py` from disk when `loaded` has no row targeting
    /// the package; see the module divergences for the Rust seam.
    pub tree: BTreeMap<String, String>,
}

/// Identity handle for a module object: Python module identity is object
/// identity (`is`), so a rebinding that maps two names to one [`ModuleId`]
/// is the same one object with its state.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ModuleId(usize);

/// The parts of a Python module object `rebind_loaded_modules` can observe.
#[derive(Clone, Debug, Default)]
pub struct ModuleObject {
    /// PARITY: `hasattr(module, "__path__")` — true for packages.
    pub is_package: bool,
    /// PARITY: `getattr(module.__spec__, "_initializing", False)` — true
    /// while the module body is still executing. An absent spec defaults to
    /// false, like the `getattr` default.
    pub initializing: bool,
    /// Child modules bound on this object: `setattr(module, name, child)`.
    pub attributes: BTreeMap<String, ModuleId>,
}

/// The process's module registry: the port of `sys.modules`.
#[derive(Debug, Default)]
pub struct SysModules {
    names: BTreeMap<String, ModuleId>,
    objects: Vec<ModuleObject>,
}

impl SysModules {
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a freshly loaded module under `name` (the import system's
    /// create-and-register step) and return its identity.
    pub fn insert(&mut self, name: &str, module: ModuleObject) -> ModuleId {
        let id = ModuleId(self.objects.len());
        self.objects.push(module);
        self.names.insert(name.to_string(), id);
        id
    }

    /// `sys.modules[name] = module`: bind an already-created object under a
    /// name (a forwarding file's own rebinding, and the binding
    /// [`rebind_loaded_modules`] performs).
    pub fn bind(&mut self, name: &str, id: ModuleId) {
        self.names.insert(name.to_string(), id);
    }

    /// The object registered under `name`, if any.
    pub fn id_of(&self, name: &str) -> Option<ModuleId> {
        self.names.get(name).copied()
    }

    /// The module object for an identity handle.
    pub fn object(&self, id: ModuleId) -> &ModuleObject {
        &self.objects[id.0]
    }
}

/// PARITY: the `setattr(sys.modules[package], ...)` failure path — upstream
/// raises `KeyError` when the package object is not loaded.
#[derive(Debug, Eq, PartialEq, thiserror::Error)]
#[error("rebind_loaded_modules({0}): the package object is not in sys.modules")]
pub enum RebindError {
    PackageNotLoaded(String),
}

/// Bind each module this process loaded under an old name to its current
/// name in `package`.
///
/// PARITY: `rebind_loaded_modules` (upstream lines 19-33).
pub fn rebind_loaded_modules(
    sys_modules: &mut SysModules,
    package: &str,
    moves: &Moves,
) -> Result<(), RebindError> {
    let package_prefix = format!("{package}.");
    // PARITY: a process that read the table before the package moved falls
    // back to the rows the tree it now runs carries.
    let selected = if moves
        .loaded
        .values()
        .any(|new| new == package || new.starts_with(&package_prefix))
    {
        &moves.loaded
    } else {
        &moves.tree
    };
    // PARITY: old names whose whole package moved to `package`.
    let moved_packages: Vec<String> = selected
        .iter()
        .filter(|(_, new)| new.as_str() == package)
        .map(|(old, _)| format!("{old}."))
        .collect();
    // PARITY: `list(sys.modules)` — the candidates are a snapshot; the
    // membership checks below are live.
    let candidates: Vec<String> = sys_modules
        .names
        .keys()
        .filter(|name| {
            selected.contains_key(name.as_str())
                || moved_packages
                    .iter()
                    .any(|prefix| name.starts_with(prefix.as_str()))
        })
        .cloned()
        .collect();
    for name in candidates {
        let Some(&id) = sys_modules.names.get(&name) else {
            continue;
        };
        let current = current_name(&name, selected).unwrap_or(name);
        // An old-path file that is forwarding here right now is still being
        // loaded: it is not a module the process held. A package object
        // keeps its old search path, so only its modules are rebound.
        let module = sys_modules.object(id);
        let held = !module.is_package && !module.initializing;
        // Python's `rpartition(".")[0]` is "" for a top-level name, which
        // cannot equal a non-empty `package`; treat a missing dot the same.
        let Some((parent, child)) = current.rsplit_once('.') else {
            continue;
        };
        if held && parent == package && !sys_modules.names.contains_key(&current) {
            sys_modules.bind(&current, id);
            let Some(&package_id) = sys_modules.names.get(package) else {
                return Err(RebindError::PackageNotLoaded(package.to_string()));
            };
            sys_modules.objects[package_id.0]
                .attributes
                .insert(child.to_string(), id);
        }
    }
    Ok(())
}

/// The current name for `name` by its longest dotted prefix that is a key of
/// `moves`.
///
/// PARITY: `hermes_agent.compat.finder.current_name` @ a6d60ed, re-declared
/// as a local seam — see the module divergences.
fn current_name(name: &str, moves: &BTreeMap<String, String>) -> Option<String> {
    let parts: Vec<&str> = name.split('.').collect();
    for size in (1..=parts.len()).rev() {
        let old = parts[..size].join(".");
        if let Some(new) = moves.get(&old) {
            return Some(format!("{new}{}", &name[old.len()..]));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// PARITY: the fixture rows of `test_compat_loaded_modules.py`, injected
    /// through `mock.patch.dict(MOVES, {...})` upstream.
    fn probe_moves() -> BTreeMap<String, String> {
        BTreeMap::from([
            (
                "rebind_probe_old_gate".to_string(),
                "rebind_probe_current.gate".to_string(),
            ),
            (
                "rebind_probe_tools.desktop".to_string(),
                "rebind_probe_bots.desktop".to_string(),
            ),
        ])
    }

    fn package() -> ModuleObject {
        ModuleObject {
            is_package: true,
            ..ModuleObject::default()
        }
    }

    fn add(sys: &mut SysModules, name: &str) -> ModuleId {
        sys.insert(name, ModuleObject::default())
    }

    fn rebind(sys: &mut SysModules, package: &str, table: &Moves) {
        rebind_loaded_modules(sys, package, table).unwrap();
    }

    #[test]
    fn code_loaded_after_the_move_gets_the_module_the_process_already_holds() {
        let mut sys = SysModules::new();
        let held = add(&mut sys, "rebind_probe_old_gate");
        let package_id = sys.insert("rebind_probe_current", package());

        let table = Moves {
            loaded: probe_moves(),
            tree: BTreeMap::new(),
        };
        rebind(&mut sys, "rebind_probe_current", &table);

        // `gate is held` and `import_module("rebind_probe_current.gate") is
        // held`: the current name resolves to the one object the process
        // already held, so its state (upstream
        // `gate.CALLBACKS == {"session": "notifier"}`) survives without a
        // second copy.
        assert_eq!(sys.id_of("rebind_probe_current.gate"), Some(held));
        // `rebind_probe_current.gate is held`: the attribute on the package
        // object is the same object.
        assert_eq!(sys.object(package_id).attributes.get("gate"), Some(&held));
    }

    #[test]
    fn an_old_path_file_that_forwards_ends_as_the_current_module() {
        let mut sys = SysModules::new();
        // The forwarding file is mid-execution: still initializing, not held.
        let forwarding_module = ModuleObject {
            initializing: true,
            ..ModuleObject::default()
        };
        let forwarding = sys.insert("rebind_probe_old_gate", forwarding_module);
        let package_id = sys.insert("rebind_probe_current", package());

        let table = Moves {
            loaded: probe_moves(),
            tree: BTreeMap::new(),
        };
        rebind(&mut sys, "rebind_probe_current", &table);

        // The initializing stub is not a module the process held: the
        // current name stays free for the real module the import is about
        // to load.
        assert_eq!(sys.id_of("rebind_probe_current.gate"), None);
        assert!(sys.object(package_id).attributes.is_empty());

        // The forwarding file then imports the real gate (which the import
        // system registers under its current name) and replaces itself with
        // it.
        let gate = add(&mut sys, "rebind_probe_current.gate");
        sys.bind("rebind_probe_old_gate", gate);

        // `by_old_name is gate`, under the current name, not the forwarding
        // stub (`gate.__name__ == "rebind_probe_current.gate"`, fresh
        // `CALLBACKS`).
        assert_ne!(forwarding, gate);
        assert_eq!(sys.id_of("rebind_probe_old_gate"), Some(gate));
        assert_eq!(sys.id_of("rebind_probe_current.gate"), Some(gate));
    }

    #[test]
    fn a_package_that_moved_whole_keeps_its_loaded_modules_and_finds_its_new_ones() {
        let mut sys = SysModules::new();
        sys.insert("rebind_probe_tools", package());
        let old_desktop = sys.insert("rebind_probe_tools.desktop", package());
        let runtime = add(&mut sys, "rebind_probe_tools.desktop.runtime");
        sys.insert("rebind_probe_bots", package());

        let table = Moves {
            loaded: probe_moves(),
            tree: BTreeMap::new(),
        };

        // Importing `rebind_probe_bots` runs its init, which rebinds for a
        // package no row targets: nothing changes.
        rebind(&mut sys, "rebind_probe_bots", &table);
        assert_eq!(sys.id_of("rebind_probe_bots.desktop.runtime"), None);

        // Importing `rebind_probe_bots.desktop` registers that package, and
        // its init rebinds the modules held under the old whole-package
        // name.
        let new_desktop = sys.insert("rebind_probe_bots.desktop", package());
        rebind(&mut sys, "rebind_probe_bots.desktop", &table);

        // `added_by_the_update.runtime is held`: the fresh resources
        // module's `from rebind_probe_bots.desktop import runtime` resolves
        // the held object, whose state (upstream
        // `PUBLISHED == {"display": ":7"}`) survives.
        assert_eq!(
            sys.id_of("rebind_probe_bots.desktop.runtime"),
            Some(runtime)
        );
        assert_eq!(
            sys.object(new_desktop).attributes.get("runtime"),
            Some(&runtime)
        );
        // The package object itself keeps its old name: only its modules
        // are rebound.
        assert_eq!(sys.id_of("rebind_probe_tools.desktop"), Some(old_desktop));
        assert_ne!(old_desktop, new_desktop);

        // A second pass finds every current name registered: no rebinding,
        // no duplicate attribute entries.
        rebind(&mut sys, "rebind_probe_bots.desktop", &table);
        assert_eq!(sys.object(new_desktop).attributes.len(), 1);
        assert_eq!(
            sys.id_of("rebind_probe_bots.desktop.runtime"),
            Some(runtime)
        );
    }

    #[test]
    fn a_process_whose_table_predates_the_move_reads_the_rows_from_the_tree() {
        // Upstream patches MOVES down to rows that do not target `browser`,
        // simulating a process started before the browser move; the rows the
        // tree carries are the full table. Reduced here to the rows that
        // decide the outcome: rows outside them affect neither selection nor
        // candidates.
        let loaded = BTreeMap::from([
            ("tools.ansi_strip".to_string(), "utils.text".to_string()),
            ("tools.approval".to_string(), "approval.gate".to_string()),
        ]);
        let tree = BTreeMap::from([
            ("tools.ansi_strip".to_string(), "utils.text".to_string()),
            ("tools.approval".to_string(), "approval.gate".to_string()),
            (
                "tools.browser_session".to_string(),
                "browser.session".to_string(),
            ),
        ]);

        let mut sys = SysModules::new();
        let held = add(&mut sys, "tools.browser_session");
        let browser = sys.insert("browser", package());

        let table = Moves { loaded, tree };
        rebind(&mut sys, "browser", &table);

        // `current is held` with the state it carried upstream
        // (`OPEN_SESSIONS == {"task": "ws://127.0.0.1:9222"}`): one object.
        assert_eq!(sys.id_of("browser.session"), Some(held));
        assert_eq!(sys.object(browser).attributes.get("session"), Some(&held));
    }

    #[test]
    fn binding_into_an_absent_package_object_reports_the_missing_package() {
        // Derived from upstream's observable failure: the
        // `setattr(sys.modules[package], ...)` raises KeyError when the
        // package object is absent, after the current name was already
        // inserted.
        let mut sys = SysModules::new();
        let held = add(&mut sys, "rebind_probe_old_gate");

        let table = Moves {
            loaded: probe_moves(),
            tree: BTreeMap::new(),
        };
        let error = rebind_loaded_modules(&mut sys, "rebind_probe_current", &table).unwrap_err();

        assert_eq!(
            error,
            RebindError::PackageNotLoaded("rebind_probe_current".to_string())
        );
        // Partial mutation as upstream: the current name is bound before the
        // attribute bind fails.
        assert_eq!(sys.id_of("rebind_probe_current.gate"), Some(held));
    }

    #[test]
    fn a_current_layout_process_rebinds_nothing() {
        // "In a process started on the current layout an old name is an
        // alias of the current module, so nothing is rebound": current names
        // are values of the table, never keys, and never candidates.
        let mut sys = SysModules::new();
        let gate = add(&mut sys, "approval.gate");
        let approval = sys.insert("approval", package());

        let mut loaded = BTreeMap::new();
        loaded.insert("tools.approval".to_string(), "approval.gate".to_string());
        let table = Moves {
            loaded,
            tree: BTreeMap::new(),
        };
        rebind(&mut sys, "approval", &table);

        assert_eq!(sys.id_of("approval.gate"), Some(gate));
        assert!(sys.object(approval).attributes.is_empty());
    }
}
