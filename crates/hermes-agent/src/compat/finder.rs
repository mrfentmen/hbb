//! Serve a moved module under each of its old names as the one real module.
//!
//! PARITY: `hermes_agent/compat/finder.py` @ a6d60ed (whole module, lines
//! 1-112). Upstream tests: `tests/hermes_agent/test_compat_finder.py` (201
//! lines); every scenario is replayed in the test module below.
//!
//! # Divergence — the Python import machinery
//!
//! Upstream is a `sys.meta_path` finder: its observable behavior at the
//! Python boundary is module-object identity (`original is interim is
//! current`), `importlib.reload`, `runpy` execution, and `sys.modules`
//! binding. Rust has no import system, no module objects, and no runtime
//! module registry, so the finder's decision tree is ported 1:1 and the
//! machinery it consults is the [`ImportEnv`] seam — the explicit-adapter
//! convention of [`crate::interrupt_compat`]:
//!
//! - `importlib.machinery.PathFinder.find_spec(fullname, path)` — the
//!   ordinary filesystem finders, which never import a parent package —
//!   becomes [`ImportEnv::path_find_spec`];
//! - `importlib.util.find_spec(name)` — the full finder chain, which imports
//!   parent packages, so a parent package's own import error surfaces there —
//!   becomes [`ImportEnv::util_find_spec`].
//!
//! The upstream tests inject their fixture tree as real files on `sys.path`
//! (`monkeypatch.syspath_prepend`); the parity tests inject the same tree
//! through an in-memory [`ImportEnv`]. The Python-runtime halves of the
//! upstream assertions (module identity, `mock.patch`, `importlib.reload`,
//! `runpy`, `sys.modules`) have no Rust analog; the data those assertions
//! observe — the alias target, the canonical real spec, `origin` (`__file__`),
//! the package flag, and the current `parent` (`__package__`) — is what the
//! tests here assert. `_Alias` and `_AliasSpec` collapse into
//! [`ModuleSpec`]'s `target` and `real_spec` fields: an alias spec keeps the
//! old name the import asked for and carries the real spec of its current
//! name.
//!
//! # Divergence — map order
//!
//! Upstream `moves` is a `dict`, whose insertion order decides which entry
//! wins a derived-name collision in `_child_names` (two old names with the
//! same child under two parents that moved to one current parent).
//! [`BTreeMap`] iterates in key order, so such a collision resolves by key
//! order instead; all lookups are unaffected.
//!
//! # Divergence — `find_spec`'s `target` argument
//!
//! The upstream `find_spec(fullname, path=None, target=None)` never reads
//! `target`; the parameter is dropped here rather than carried unused, which
//! would trip the workspace's `clippy -D warnings` gate.

use std::collections::BTreeMap;

/// The current name for `name` by its longest dotted prefix that is a key of
/// `moves`.
///
/// PARITY: `current_name` (upstream lines 10-15).
pub fn current_name(name: &str, moves: &BTreeMap<String, String>) -> Option<String> {
    let parts: Vec<&str> = name.split('.').collect();
    for size in (1..=parts.len()).rev() {
        let old = parts[..size].join(".");
        if let Some(new) = moves.get(&old) {
            return Some(format!("{new}{}", &name[old.len()..]));
        }
    }
    None
}

/// The name `from <old package> import <child>` asks for when the child moved
/// apart from its package.
///
/// That form imports `<package.__name__>.<child>`: the child's name under the
/// package's CURRENT name.
///
/// PARITY: `_child_names` (upstream lines 17-28); private upstream (leading
/// underscore), and Rust privacy replaces it here.
fn child_names(moves: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    let mut derived = BTreeMap::new();
    for (old, new) in moves {
        let (parent, child) = old
            .rsplit_once('.')
            .map_or((None, old.as_str()), |(parent, child)| {
                (Some(parent), child)
            });
        // PARITY: `current_name(parent, moves) if parent else None` — an empty
        // parent (no dot, or a leading dot) never looks up.
        let moved_parent = match parent {
            Some(parent) if !parent.is_empty() => current_name(parent, moves),
            _ => None,
        };
        let name = moved_parent
            .as_ref()
            .map(|moved| format!("{moved}.{child}"));
        if let Some(name) = name {
            if name != *new && !moves.contains_key(&name) {
                derived.insert(name, new.clone());
            }
        }
    }
    derived
}

/// Python's `ImportError` and its `ModuleNotFoundError` subclass.
///
/// The distinction lives in the variants because upstream code selects on the
/// exact type (`type(raised.value) is ImportError` versus
/// `pytest.raises(ModuleNotFoundError)`) and the finder's `except
/// ModuleNotFoundError` arm catches only the subclass.
///
/// PARITY: the exceptions `finder.py` raises (upstream lines 61, 81-82, 95,
/// 111).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ImportError {
    /// A plain `ImportError` (`type(exc) is ImportError`): the strict refusal
    /// and the displaced-name refusal.
    #[error("{message}")]
    Import {
        /// The rendered message (`str(exc)`).
        message: String,
        /// Python's `ImportError.name`: the module the import was for.
        name: Option<String>,
    },
    /// `ModuleNotFoundError`, the `ImportError` subclass.
    #[error("{message}")]
    ModuleNotFound {
        /// The rendered message (`str(exc)`).
        message: String,
        /// Python's `ModuleNotFoundError.name`.
        name: Option<String>,
    },
}

impl ImportError {
    /// Python's `.name` attribute: the module the import was for.
    pub fn name(&self) -> Option<&str> {
        match self {
            ImportError::Import { name, .. } | ImportError::ModuleNotFound { name, .. } => {
                name.as_deref()
            }
        }
    }
}

/// Python's `error.name` read in the except clause; a missing name renders as
/// `None` there, which never matches a real module prefix.
fn error_name(error: &ImportError) -> &str {
    match error {
        ImportError::Import { name, .. } | ImportError::ModuleNotFound { name, .. } => {
            name.as_deref().unwrap_or("None")
        }
    }
}

/// The part of an importlib `ModuleSpec` the finder's result carries.
///
/// A plain spec (returned by [`ImportEnv`]) has `target == None`; an alias
/// spec produced by [`Finder::find_spec`] keeps the old name the import asked
/// for and carries the real spec of its current name.
///
/// PARITY: `ModuleSpec` / `_AliasSpec` / `_Alias` (upstream lines 30-50).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleSpec {
    /// `ModuleSpec.name`: the name the import asked for — the old name on an
    /// alias spec.
    pub name: String,
    /// `ModuleSpec.origin`: the real module's file. The real origin keeps
    /// `__file__` on an alias.
    pub origin: Option<String>,
    /// `ModuleSpec.submodule_search_locations is not None`: the package flag,
    /// which lets `runpy` run an old package's `__main__`.
    pub is_package: bool,
    /// `_AliasSpec.parent` (the overridden property): `runpy` executes the
    /// current code, whose relative imports need the current package — always
    /// the CURRENT parent, never the old name's.
    pub parent: Option<String>,
    /// `_Alias.target`: the current module this spec serves. `None` on a
    /// plain spec from [`ImportEnv`].
    pub target: Option<String>,
    /// `_Alias.spec`: the canonical real spec, captured when the real module
    /// is created and put back on the module by `exec_module`.
    pub real_spec: Option<Box<ModuleSpec>>,
}

/// The import machinery the upstream module reaches as importlib calls over
/// `sys.path` and `sys.modules`.
///
/// Rust has no global import state, so the environment is an explicit adapter
/// argument — the convention of [`crate::interrupt_compat`]. Production
/// callers supply the real module resolution of their embedding; tests supply
/// an in-memory module tree, which is the upstream tests'
/// `monkeypatch.syspath_prepend(tmp_path)` injection point.
///
/// PARITY: the two importlib calls `find_spec` makes (upstream lines 71, 88).
pub trait ImportEnv {
    /// `importlib.machinery.PathFinder.find_spec(fullname, path)`: the
    /// ordinary filesystem finders over the given (or default) path entries;
    /// never imports a parent package.
    fn path_find_spec(&self, fullname: &str, path: Option<&[String]>) -> Option<ModuleSpec>;

    /// `importlib.util.find_spec(name)`: the full finder chain over the whole
    /// name; imports parent packages, so a missing ancestor raises with its
    /// own name and a parent package whose `__init__` fails raises the error
    /// it raises. Returns `None` only for a module already in `sys.modules`
    /// whose `__spec__` is `None`.
    fn util_find_spec(&self, name: &str) -> Result<Option<ModuleSpec>, ImportError>;
}

/// Alias old names to current ones; with `strict`, refuse an old name and
/// name the new one.
///
/// PARITY: `Finder` (upstream lines 43-112). The attributes are public in
/// Python and stay public here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finder {
    /// `Finder.moves`: old module name -> current module name.
    pub moves: BTreeMap<String, String>,
    /// `Finder.child_names`: the derived `from <old package> import <child>`
    /// spellings ([`child_names`]). Derived once at construction, exactly as
    /// upstream: mutating `moves` afterwards does not recompute it.
    pub child_names: BTreeMap<String, String>,
    /// `Finder.strict`.
    pub strict: bool,
}

impl Finder {
    /// PARITY: `Finder(moves)` (upstream lines 47-52) — `strict` defaults to
    /// False. Python takes it as a keyword-only argument; Rust spells that
    /// [`Finder::with_strict`].
    pub fn new(moves: BTreeMap<String, String>) -> Self {
        Self::with_strict(moves, false)
    }

    /// PARITY: `Finder(moves, strict=True)`.
    pub fn with_strict(moves: BTreeMap<String, String>, strict: bool) -> Self {
        Self {
            child_names: child_names(&moves),
            moves,
            strict,
        }
    }

    /// PARITY: `Finder.find_spec` (upstream lines 54-112).
    ///
    /// Returns the alias spec serving `fullname` under its current name, or
    /// `None` when the ordinary finders handle the name (a module that is not
    /// moved, or one back at its old path).
    pub fn find_spec(
        &self,
        env: &dyn ImportEnv,
        fullname: &str,
        path: Option<&[String]>,
    ) -> Result<Option<ModuleSpec>, ImportError> {
        let mut new = current_name(fullname, &self.moves);
        if new.is_none() {
            if let Some(derived) = self.child_names.get(fullname) {
                // A derived name is a current-package spelling: a module that
                // really exists there wins.
                if env.path_find_spec(fullname, path).is_none() {
                    new = Some(derived.clone());
                }
            }
        }
        let new = match new {
            Some(new) => new,
            None => return Ok(None),
        };
        if self.strict {
            return Err(ImportError::Import {
                message: format!("{fullname} has moved: import {new}"),
                name: Some(fullname.to_owned()),
            });
        }
        let (parent, child) = fullname
            .rsplit_once('.')
            .map_or((None, fullname), |(parent, child)| (Some(parent), child));
        // PARITY: `current_name(parent, self.moves) if parent else None`.
        let moved_parent = match parent {
            Some(parent) if !parent.is_empty() => current_name(parent, &self.moves),
            _ => None,
        };
        if let Some(moved_parent) = &moved_parent {
            let displaced = format!("{moved_parent}.{child}");
            // Old and current names share one parent package object, so
            // binding the old child name would replace the real module of
            // that name on it. That table entry cannot be served; say why.
            if displaced != new && env.path_find_spec(&displaced, path).is_some() {
                return Err(ImportError::Import {
                    message: format!(
                        "{fullname} cannot be served as {new}: the shared package {moved_parent} \
                         already has a module {displaced}"
                    ),
                    name: Some(fullname.to_owned()),
                });
            }
        }
        let spec = match env.util_find_spec(&new) {
            Ok(spec) => spec,
            Err(error) => {
                // Only a ModuleNotFoundError about `new` itself — its name is
                // `new` or an ancestor of it inside the current package —
                // means "not there"; the current package exists and failed to
                // import otherwise, and that is the error to report.
                let caught = matches!(&error, ImportError::ModuleNotFound { .. })
                    && format!("{new}.").starts_with(&format!("{}.", error_name(&error)));
                if !caught {
                    return Err(error);
                }
                None
            }
        };
        let real = match spec.as_ref().map(canonical) {
            Some(real) => real,
            None => {
                // A process that outlived a return to the old layout (a
                // repaired or rolled-back update) still has this finder: the
                // module is at its old path again, and the ordinary finders
                // load it.
                if env.path_find_spec(fullname, path).is_some() {
                    return Ok(None);
                }
                return Err(ImportError::ModuleNotFound {
                    message: format!("No module named '{new}'"),
                    name: Some(new),
                });
            }
        };
        Ok(Some(alias_spec(fullname, new, real)))
    }
}

/// A concurrent alias import of the same module, between its two steps, leaves
/// its alias spec on the module; that alias's loader holds the real one.
///
/// PARITY: `_canonical` (upstream lines 30-34).
fn canonical(mut spec: &ModuleSpec) -> &ModuleSpec {
    while spec.target.is_some() {
        spec = spec
            .real_spec
            .as_deref()
            .expect("an alias spec always holds the real spec it serves");
    }
    spec
}

/// Build the alias spec serving `fullname` under its current name `new`.
///
/// PARITY: `_AliasSpec.__init__` (upstream lines 44-52): the real origin keeps
/// `__file__`, the package flag lets `runpy` run an old package's `__main__`,
/// and `parent` is the CURRENT parent.
fn alias_spec(fullname: &str, new: String, real: &ModuleSpec) -> ModuleSpec {
    ModuleSpec {
        name: fullname.to_owned(),
        origin: real.origin.clone(),
        is_package: real.is_package,
        parent: real.parent.clone(),
        target: Some(new),
        real_spec: Some(Box::new(real.clone())),
    }
}

#[cfg(test)]
mod tests {
    //! The compat finder serves an old module name as the one real module,
    //! through chained renames.
    //!
    //! PARITY: `tests/hermes_agent/test_compat_finder.py` (whole file, 201
    //! lines). The `tree` fixture builds real files under `tmp_path` and
    //! prepends it to `sys.path`; here the same tree is an in-memory [`Tree`]
    //! passed to [`Finder::find_spec`] as the [`ImportEnv`]. The
    //! Python-runtime halves of the upstream assertions (module identity,
    //! `mock.patch`, `importlib.reload`, `runpy`, `sys.modules`) have no Rust
    //! analog; the spec data they observe is asserted instead. The
    //! derived-name and chained-rename branches, which upstream reaches only
    //! through import machinery it does not exercise directly, get direct
    //! tests derived from the module's observable behavior.

    use super::*;

    /// The module paths of the upstream `tree` fixture, as labels. The
    /// in-memory table replaces `sys.path`, so origins stay relative; only
    /// their identity matters.
    const TREE: &str = "tmp_path";

    /// A module of the fixture tree: its file (`ModuleSpec.origin` /
    /// `__file__`), its package flag, its parent, and — for a package whose
    /// `__init__` fails to import — the name the raised
    /// `ModuleNotFoundError` carries (upstream: `import compat_probe` inside
    /// `__init__.py`).
    struct FixtureModule {
        origin: String,
        is_package: bool,
        parent: Option<String>,
        init_error: Option<String>,
    }

    impl FixtureModule {
        fn spec(&self, name: &str) -> ModuleSpec {
            ModuleSpec {
                name: name.to_owned(),
                origin: Some(self.origin.clone()),
                is_package: self.is_package,
                parent: self.parent.clone(),
                target: None,
                real_spec: None,
            }
        }
    }

    /// The fixture tree on `sys.path`: the ordinary finders find exactly the
    /// modules in the table. The `path` argument is unused, exactly as the
    /// upstream fixture leaves it — the tree is flat on one prepended path
    /// entry.
    struct Tree {
        modules: BTreeMap<String, FixtureModule>,
    }

    impl Tree {
        fn new(modules: BTreeMap<String, FixtureModule>) -> Self {
            Self { modules }
        }

        /// A plain module file; `origin` is the file path the upstream
        /// fixture writes under `tmp_path`.
        fn file(mut self, name: &str, origin: &str, parent: &str) -> Self {
            self.modules.insert(
                name.to_owned(),
                FixtureModule {
                    origin: format!("{TREE}/{origin}"),
                    is_package: false,
                    parent: Some(parent.to_owned()),
                    init_error: None,
                },
            );
            self
        }

        /// A package; `origin` is its `__init__.py` under `tmp_path`.
        fn package(mut self, name: &str, origin: &str, parent: Option<&str>) -> Self {
            self.modules.insert(
                name.to_owned(),
                FixtureModule {
                    origin: format!("{TREE}/{origin}/__init__.py"),
                    is_package: true,
                    parent: parent.map(str::to_owned),
                    init_error: None,
                },
            );
            self
        }

        /// A package whose `__init__` fails to import, raising
        /// `ModuleNotFoundError` with `failing` (upstream:
        /// `import compat_probe` inside `__init__.py`).
        fn failing_package(mut self, name: &str, origin: &str, failing: &str) -> Self {
            self.modules.insert(
                name.to_owned(),
                FixtureModule {
                    origin: format!("{TREE}/{origin}/__init__.py"),
                    is_package: true,
                    parent: None,
                    init_error: Some(failing.to_owned()),
                },
            );
            self
        }
    }

    impl ImportEnv for Tree {
        fn path_find_spec(&self, fullname: &str, _path: Option<&[String]>) -> Option<ModuleSpec> {
            self.modules.get(fullname).map(|m| m.spec(fullname))
        }

        /// `importlib.util.find_spec(name)`: imports the parent packages
        /// first (shortest prefix first) — a missing ancestor raises with its
        /// own name, a package whose `__init__` fails raises the error it
        /// raises, and a missing leaf of an imported parent raises naming the
        /// full name.
        fn util_find_spec(&self, name: &str) -> Result<Option<ModuleSpec>, ImportError> {
            let mut end = 0;
            while let Some(dot) = name[end..].find('.') {
                end += dot;
                let parent = &name[..end];
                end += 1;
                match self.modules.get(parent) {
                    Some(module) => {
                        if let Some(failing) = &module.init_error {
                            return Err(ImportError::ModuleNotFound {
                                message: format!("No module named '{failing}'"),
                                name: Some(failing.clone()),
                            });
                        }
                    }
                    None => {
                        return Err(ImportError::ModuleNotFound {
                            message: format!("No module named '{parent}'"),
                            name: Some(parent.to_owned()),
                        });
                    }
                }
            }
            match self.modules.get(name) {
                Some(module) => Ok(Some(module.spec(name))),
                None => Err(ImportError::ModuleNotFound {
                    message: format!("No module named '{name}'"),
                    name: Some(name.to_owned()),
                }),
            }
        }
    }

    /// `sys.meta_path` as the upstream tests install it: the compat finder
    /// first, then the ordinary finders over the fixture tree.
    struct MetaPath<'a> {
        finder: &'a Finder,
        base: &'a Tree,
    }

    impl ImportEnv for MetaPath<'_> {
        fn path_find_spec(&self, fullname: &str, path: Option<&[String]>) -> Option<ModuleSpec> {
            self.base.path_find_spec(fullname, path)
        }

        fn util_find_spec(&self, name: &str) -> Result<Option<ModuleSpec>, ImportError> {
            match self.finder.find_spec(self, name, None) {
                Ok(Some(spec)) => Ok(Some(spec)),
                Ok(None) => self.base.util_find_spec(name),
                Err(error) => Err(error),
            }
        }
    }

    /// The upstream module-level `MOVES` (test lines 17-21): phase 1 moved
    /// `compat_probe_old` under `compat_probe_tree`; phase 2 then renamed it
    /// to `cli`. The real package `compat_probe_tree` is not a key, only its
    /// child `compat_probe_tree.old` is.
    fn moves() -> BTreeMap<String, String> {
        BTreeMap::from([
            moved("compat_probe_old", "compat_probe_tree.cli"),
            moved("compat_probe_tree.old", "compat_probe_tree.cli"),
        ])
    }

    /// One `old -> new` pair of a moves table.
    fn moved(old: &str, new: &str) -> (String, String) {
        (old.to_owned(), new.to_owned())
    }

    /// The `tree` fixture: `compat_probe_tree/cli/main.py` with empty
    /// `__init__.py` files at both package levels.
    fn tree() -> Tree {
        Tree::new(BTreeMap::from([
            (
                "compat_probe_tree".to_owned(),
                FixtureModule {
                    origin: format!("{TREE}/compat_probe_tree/__init__.py"),
                    is_package: true,
                    parent: None,
                    init_error: None,
                },
            ),
            (
                "compat_probe_tree.cli".to_owned(),
                FixtureModule {
                    origin: format!("{TREE}/compat_probe_tree/cli/__init__.py"),
                    is_package: true,
                    parent: Some("compat_probe_tree".to_owned()),
                    init_error: None,
                },
            ),
            (
                "compat_probe_tree.cli.main".to_owned(),
                FixtureModule {
                    origin: format!("{TREE}/compat_probe_tree/cli/main.py"),
                    is_package: false,
                    parent: Some("compat_probe_tree.cli".to_owned()),
                    init_error: None,
                },
            ),
        ]))
    }

    /// PARITY: `test_every_old_name_is_the_real_module`.
    #[test]
    fn every_old_name_is_the_real_module() {
        let env = tree();
        let finder = Finder::new(moves());
        let original = finder
            .find_spec(&env, "compat_probe_old.main", None)
            .unwrap()
            .unwrap();
        let interim = finder
            .find_spec(&env, "compat_probe_tree.old.main", None)
            .unwrap()
            .unwrap();
        // `original is interim is current`: both old names serve the one real
        // module — the same current name and the same canonical real spec.
        assert_eq!(
            original.target.as_deref(),
            Some("compat_probe_tree.cli.main")
        );
        assert_eq!(
            interim.target.as_deref(),
            Some("compat_probe_tree.cli.main")
        );
        let current = env
            .util_find_spec("compat_probe_tree.cli.main")
            .unwrap()
            .unwrap();
        assert_eq!(original.real_spec, Some(Box::new(current.clone())));
        assert_eq!(interim.real_spec, Some(Box::new(current)));
        // The `STATE['n'] == 2`, `mock.patch`, and `importlib.reload` halves
        // of the upstream assertion are Python runtime (module objects and
        // `sys.modules`); the spec identity they observe is asserted above.
    }

    /// PARITY: `test_strict_mode_rejects_an_old_name_and_names_the_new_one`.
    #[test]
    fn strict_mode_rejects_an_old_name_and_names_the_new_one() {
        let env = tree();
        let finder = Finder::with_strict(moves(), true);
        // The import machinery resolves the package level first, so the error
        // names `compat_probe_tree.old`, not the `.main` leaf.
        let error = finder
            .find_spec(&env, "compat_probe_tree.old", None)
            .unwrap_err();
        // `type(raised.value) is ImportError` — not the subclass.
        assert!(matches!(error, ImportError::Import { .. }));
        assert_eq!(
            error.to_string(),
            "compat_probe_tree.old has moved: import compat_probe_tree.cli"
        );
        assert_eq!(error.name(), Some("compat_probe_tree.old"));
        // The current name still imports (the ordinary chain serves it).
        assert_eq!(
            finder.find_spec(&env, "compat_probe_tree.cli", None),
            Ok(None)
        );
    }

    /// PARITY: `test_concurrent_alias_imports_keep_the_real_spec`.
    #[test]
    fn concurrent_alias_imports_keep_the_real_spec() {
        let env = tree();
        let finder = Finder::new(moves());
        let current = env
            .util_find_spec("compat_probe_tree.cli.main")
            .unwrap()
            .unwrap();
        let first = finder
            .find_spec(&env, "compat_probe_old.main", None)
            .unwrap()
            .unwrap();
        let second = finder
            .find_spec(&env, "compat_probe_tree.old.main", None)
            .unwrap()
            .unwrap();
        // Two concurrent alias imports each carry the one real spec of the
        // current module; neither replaces it (`__spec__.name` stays the
        // current name after both `exec_module` calls upstream).
        assert_eq!(first.name, "compat_probe_old.main");
        assert_eq!(second.name, "compat_probe_tree.old.main");
        assert_eq!(first.real_spec.as_deref(), Some(&current));
        assert_eq!(second.real_spec.as_deref(), Some(&current));
        // `importlib.reload(current) is current` is Python runtime.
    }

    /// PARITY:
    /// `test_a_child_moved_apart_from_its_package_resolves_in_a_from_import`.
    #[test]
    fn a_child_moved_apart_from_its_package_resolves_in_a_from_import() {
        let env = tree().file(
            "compat_probe_tree.cli.renamed",
            "compat_probe_tree/cli/renamed.py",
            "compat_probe_tree.cli",
        );
        let mut table = moves();
        let (from, to) = moved("compat_probe_old.child", "compat_probe_tree.cli.renamed");
        table.insert(from, to);
        let finder = Finder::new(table);

        let child = finder
            .find_spec(&env, "compat_probe_old.child", None)
            .unwrap()
            .unwrap();
        assert_eq!(child.name, "compat_probe_old.child");
        assert_eq!(
            child.target.as_deref(),
            Some("compat_probe_tree.cli.renamed")
        );
        // `child is renamed`: the alias serves the one real renamed module.
        assert_eq!(
            child.real_spec.as_deref(),
            env.util_find_spec("compat_probe_tree.cli.renamed")
                .unwrap()
                .as_ref()
        );
    }

    /// Derived from `find_spec`'s child-names branch (upstream lines 56-59):
    /// the `from <current package> import <child>` spelling of a moved-apart
    /// child is served when no module really exists there.
    #[test]
    fn a_derived_name_is_served_when_no_module_really_exists_there() {
        let env = tree().file(
            "compat_probe_tree.cli.renamed",
            "compat_probe_tree/cli/renamed.py",
            "compat_probe_tree.cli",
        );
        let mut table = moves();
        let (from, to) = moved("compat_probe_old.child", "compat_probe_tree.cli.renamed");
        table.insert(from, to);
        let finder = Finder::new(table);
        // No `child.py` in the fixture tree: the derived spelling serves the
        // child's new name.
        let spec = finder
            .find_spec(&env, "compat_probe_tree.cli.child", None)
            .unwrap()
            .unwrap();
        assert_eq!(spec.name, "compat_probe_tree.cli.child");
        assert_eq!(
            spec.target.as_deref(),
            Some("compat_probe_tree.cli.renamed")
        );
    }

    /// Derived from `find_spec`'s child-names branch (upstream lines 57-58):
    /// a module that really exists at the derived current-package spelling
    /// wins over the alias.
    #[test]
    fn a_module_really_at_a_derived_name_wins_over_the_alias() {
        let env = tree().file(
            "compat_probe_tree.cli.child",
            "compat_probe_tree/cli/child.py",
            "compat_probe_tree.cli",
        );
        let mut table = moves();
        let (from, to) = moved("compat_probe_old.child", "compat_probe_tree.cli.renamed");
        table.insert(from, to);
        let finder = Finder::new(table);
        assert_eq!(
            finder.find_spec(&env, "compat_probe_tree.cli.child", None),
            Ok(None)
        );
    }

    /// PARITY: `test_old_name_launches_execute_the_current_code` (both
    /// `entrypoint` cases). The upstream `runpy` execution is Python runtime;
    /// the `__file__` and current-package data it observes live on the alias
    /// spec.
    #[test]
    fn old_name_launches_execute_the_current_code() {
        let env = tree().file(
            "compat_probe_tree.cli.__main__",
            "compat_probe_tree/cli/__main__.py",
            "compat_probe_tree.cli",
        );
        let finder = Finder::new(moves());

        let main = finder
            .find_spec(&env, "compat_probe_old.main", None)
            .unwrap()
            .unwrap();
        assert_eq!(
            main.origin.as_deref(),
            Some("tmp_path/compat_probe_tree/cli/main.py")
        );
        assert!(!main.is_package);
        assert_eq!(main.parent.as_deref(), Some("compat_probe_tree.cli"));

        let entry = finder
            .find_spec(&env, "compat_probe_old.__main__", None)
            .unwrap()
            .unwrap();
        assert_eq!(
            entry.origin.as_deref(),
            Some("tmp_path/compat_probe_tree/cli/__main__.py")
        );
        assert!(!entry.is_package);
        assert_eq!(entry.parent.as_deref(), Some("compat_probe_tree.cli"));
    }

    /// PARITY: `test_missing_current_module_keeps_its_import_error`.
    #[test]
    fn missing_current_module_keeps_its_import_error() {
        let env = tree();
        let mut table = moves();
        let (from, to) = moved("compat_probe_old.missing", "compat_probe_tree.cli.missing");
        table.insert(from, to);
        let finder = Finder::new(table);

        let error = finder
            .find_spec(&env, "compat_probe_old.missing", None)
            .unwrap_err();
        assert!(matches!(error, ImportError::ModuleNotFound { .. }));
        assert_eq!(error.name(), Some("compat_probe_tree.cli.missing"));
        assert_eq!(
            error.to_string(),
            "No module named 'compat_probe_tree.cli.missing'"
        );
    }

    /// PARITY: `test_a_module_back_at_its_old_path_loads_from_there`.
    #[test]
    fn a_module_back_at_its_old_path_loads_from_there() {
        // A process that started on the old layout, picked up the finder from
        // a newer tree, and then saw the tree put back: its old names must
        // load from their old files again.
        let env = Tree::new(BTreeMap::from([
            (
                "compat_probe_old".to_owned(),
                FixtureModule {
                    origin: format!("{TREE}/compat_probe_old/__init__.py"),
                    is_package: true,
                    parent: None,
                    init_error: None,
                },
            ),
            (
                "compat_probe_old.back".to_owned(),
                FixtureModule {
                    origin: format!("{TREE}/compat_probe_old/back.py"),
                    is_package: false,
                    parent: Some("compat_probe_old".to_owned()),
                    init_error: None,
                },
            ),
        ]));
        let finder = Finder::new(moves());

        // The module is at its old path again: the ordinary finders load it.
        assert_eq!(
            finder.find_spec(&env, "compat_probe_old.back", None),
            Ok(None)
        );
        // One that is nowhere: the error names the current name.
        let error = finder
            .find_spec(&env, "compat_probe_old.nowhere", None)
            .unwrap_err();
        assert_eq!(error.name(), Some("compat_probe_tree.cli.nowhere"));
    }

    /// PARITY:
    /// `test_a_current_package_that_fails_to_import_keeps_its_own_error`.
    #[test]
    fn a_current_package_that_fails_to_import_keeps_its_own_error() {
        // The current package's `__init__` does `import compat_probe`, and a
        // stale old copy sits at the old path.
        let env = tree()
            .failing_package("compat_probe_tree", "compat_probe_tree", "compat_probe")
            .package("compat_probe_old", "compat_probe_old", None)
            .file(
                "compat_probe_old.main",
                "compat_probe_old/main.py",
                "compat_probe_old",
            );
        let mut table = BTreeMap::new();
        let (from, to) = moved("compat_probe_old.main", "compat_probe_tree.cli.main");
        table.insert(from, to);
        let finder = Finder::new(table);

        // Only a missing current module falls back to its old path: the
        // current package's own import error reaches the importer, and an old
        // copy left at the old path is not loaded in its place.
        let error = finder
            .find_spec(&env, "compat_probe_old.main", None)
            .unwrap_err();
        assert!(matches!(error, ImportError::ModuleNotFound { .. }));
        assert_eq!(error.name(), Some("compat_probe"));
    }

    /// PARITY:
    /// `test_an_old_child_name_that_would_displace_a_current_module_is_refused`
    /// (both `conflict` cases). Old and current names share one package
    /// object, so an old child name bound to another module would replace the
    /// current module of that name on it: the finder refuses it and current
    /// imports stay right.
    #[test]
    fn an_old_child_name_that_would_displace_a_current_module_is_refused() {
        let env = tree()
            .package(
                "compat_probe_tree.cli.a",
                "compat_probe_tree/cli/a",
                Some("compat_probe_tree.cli"),
            )
            .file(
                "compat_probe_tree.cli.a.impl",
                "compat_probe_tree/cli/a/impl.py",
                "compat_probe_tree.cli.a",
            )
            .file(
                "compat_probe_tree.cli.b",
                "compat_probe_tree/cli/b.py",
                "compat_probe_tree.cli",
            );

        // conflict = children-swapped.
        let mut table = moves();
        let (from, to) = moved("compat_probe_old.a", "compat_probe_tree.cli.b");
        table.insert(from, to);
        let (from, to) = moved("compat_probe_old.b", "compat_probe_tree.cli.a");
        table.insert(from, to);
        let finder = Finder::new(table);
        for old in ["compat_probe_old.a", "compat_probe_old.b"] {
            let error = finder.find_spec(&env, old, None).unwrap_err();
            assert!(matches!(error, ImportError::Import { .. }));
            assert!(
                error
                    .to_string()
                    .contains("already has a module compat_probe_tree.cli."),
                "unexpected message: {error}"
            );
            assert_eq!(error.name(), Some(old));
        }
        // The current imports stay right: the derived current-package
        // spelling loses to the module that really exists there.
        assert_eq!(
            finder.find_spec(&env, "compat_probe_tree.cli.a", None),
            Ok(None)
        );

        // conflict = child-into-its-own-subpackage.
        let mut table = moves();
        let (from, to) = moved("compat_probe_old.a", "compat_probe_tree.cli.a.impl");
        table.insert(from, to);
        let finder = Finder::new(table);
        let error = finder
            .find_spec(&env, "compat_probe_old.a", None)
            .unwrap_err();
        assert!(matches!(error, ImportError::Import { .. }));
        assert!(
            error
                .to_string()
                .contains("already has a module compat_probe_tree.cli.a"),
            "unexpected message: {error}"
        );
        assert_eq!(error.name(), Some("compat_probe_old.a"));
        assert_eq!(
            finder.find_spec(&env, "compat_probe_tree.cli.a", None),
            Ok(None)
        );
    }

    /// PARITY:
    /// `test_launch_uses_the_current_package_when_a_module_moves_apart` (both
    /// `old_name` cases). The relative import in the current code resolves in
    /// the current package: the alias spec's `parent` is the CURRENT parent
    /// (`__package__` upstream), its `origin` the current module's file
    /// (`__file__`).
    #[test]
    fn launch_uses_the_current_package_when_a_module_moves_apart() {
        let env = tree();
        let current = env
            .util_find_spec("compat_probe_tree.cli.main")
            .unwrap()
            .unwrap();

        // old_name = "compat_probe_old": the dict literal re-keys the package
        // entry onto the current module.
        let mut table = BTreeMap::new();
        let (from, to) = moved("compat_probe_old", "compat_probe_tree");
        table.insert(from, to);
        let (from, to) = moved("compat_probe_old", "compat_probe_tree.cli.main");
        table.insert(from, to);
        let finder = Finder::new(table);
        let old = finder
            .find_spec(&env, "compat_probe_old", None)
            .unwrap()
            .unwrap();
        assert_eq!(old.name, "compat_probe_old");
        assert_eq!(old.target.as_deref(), Some("compat_probe_tree.cli.main"));
        assert_eq!(old.parent.as_deref(), Some("compat_probe_tree.cli"));
        assert_eq!(
            old.origin.as_deref(),
            Some("tmp_path/compat_probe_tree/cli/main.py")
        );
        assert!(!old.is_package);
        assert_eq!(old.real_spec.as_deref(), Some(&current));

        // old_name = "compat_probe_old.entry": the package rename stays, and
        // the displaced lookup ("compat_probe_tree.entry") finds no module at
        // that name, so the entry is served.
        let mut table = BTreeMap::new();
        let (from, to) = moved("compat_probe_old", "compat_probe_tree");
        table.insert(from, to);
        let (from, to) = moved("compat_probe_old.entry", "compat_probe_tree.cli.main");
        table.insert(from, to);
        let finder = Finder::new(table);
        let old = finder
            .find_spec(&env, "compat_probe_old.entry", None)
            .unwrap()
            .unwrap();
        assert_eq!(old.target.as_deref(), Some("compat_probe_tree.cli.main"));
        assert_eq!(old.parent.as_deref(), Some("compat_probe_tree.cli"));
        assert_eq!(
            old.origin.as_deref(),
            Some("tmp_path/compat_probe_tree/cli/main.py")
        );
        assert_eq!(old.real_spec.as_deref(), Some(&current));
    }

    /// Derived from `_canonical` (upstream lines 30-34) and the finder's
    /// current-name lookup: a current name that is itself an old name (the
    /// full finder chain upstream holds the compat finder too) unwraps to the
    /// one real module.
    #[test]
    fn a_chained_rename_serves_the_one_real_module() {
        let env = tree();
        let mut table = moves();
        let (from, to) = moved("compat_probe_old", "compat_probe_tree.mid");
        table.insert(from, to);
        let (from, to) = moved("compat_probe_tree.mid", "compat_probe_tree.cli.main");
        table.insert(from, to);
        let finder = Finder::new(table);
        let meta = MetaPath {
            finder: &finder,
            base: &env,
        };

        let old = finder
            .find_spec(&meta, "compat_probe_old", None)
            .unwrap()
            .unwrap();
        let current = env
            .util_find_spec("compat_probe_tree.cli.main")
            .unwrap()
            .unwrap();
        assert_eq!(old.target.as_deref(), Some("compat_probe_tree.mid"));
        // canonical: the real module of the current name, not mid's alias.
        assert_eq!(old.real_spec.as_deref(), Some(&current));
        assert_eq!(
            old.origin.as_deref(),
            Some("tmp_path/compat_probe_tree/cli/main.py")
        );
    }

    /// Derived from the except arm (upstream lines 89-93): a plain
    /// `ImportError` — not a `ModuleNotFoundError` — from the current-name
    /// lookup propagates unchanged.
    #[test]
    fn a_plain_import_error_from_the_current_name_propagates() {
        struct Failing;
        impl ImportEnv for Failing {
            fn path_find_spec(&self, _: &str, _: Option<&[String]>) -> Option<ModuleSpec> {
                None
            }
            fn util_find_spec(&self, _: &str) -> Result<Option<ModuleSpec>, ImportError> {
                Err(ImportError::Import {
                    message: "the current package exists and failed to import".to_owned(),
                    name: Some("compat_probe_tree.cli".to_owned()),
                })
            }
        }
        let mut table = moves();
        let (from, to) = moved("compat_probe_old.missing", "compat_probe_tree.cli.missing");
        table.insert(from, to);
        let finder = Finder::new(table);
        let error = finder
            .find_spec(&Failing, "compat_probe_old.missing", None)
            .unwrap_err();
        assert_eq!(error.name(), Some("compat_probe_tree.cli"));
        assert_eq!(
            error.to_string(),
            "the current package exists and failed to import"
        );
    }
}
