//! Parity oracles for `scripts/boundary_lint.py` @ `a6d60ed`.
//! Derived from `tests/scripts/test_boundary_lint.py`: both directions counted,
//! public imports excluded, dashboard manifests, relative imports, `TYPE_CHECKING`
//! skipped, grouped imports counted per alias, and the tally/regression rules.
//! The live-repo baseline test is excluded: it needs the upstream checkout and
//! its committed `boundary_lint_baseline.json`, unavailable here. Checks are
//! deferred to CI (agent execution disabled per RULES 0.1).

use hermes_tools::boundary_lint::{
    collect, core_to_module, key, module_dirs, module_to_core, regressions, tally, Found, Tally,
};
use std::collections::BTreeMap;
use std::path::Path;

fn write(path: &Path, text: &str) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("mkdir");
    }
    std::fs::write(path, text).expect("write");
}

#[test]
fn both_directions_are_counted_and_public_imports_are_not() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    write(&root.join("plugins/plugin_utils.py"), "");
    write(
        &root.join("plugins/platforms/foo/plugin.yaml"),
        "name: foo\n",
    );
    write(
        &root.join("plugins/platforms/foo/adapter.py"),
        "from gateway.run import GatewayRunner\nfrom agent.memory_provider import MemoryProvider\nfrom plugins.platforms.foo import helpers\n",
    );
    write(
        &root.join("tools/sender.py"),
        "from plugins.platforms.foo.adapter import FooAdapter\nfrom plugins import plugin_utils\n",
    );
    assert_eq!(
        module_to_core(root),
        vec!["plugins/platforms/foo/adapter.py:1 gateway.run.GatewayRunner"]
    );
    assert_eq!(
        core_to_module(root),
        vec!["tools/sender.py:1 plugins.platforms.foo.adapter"]
    );
}

#[test]
fn dashboard_modules_relative_imports_and_type_checking() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    write(
        &root.join("plugins/board/dashboard/manifest.json"),
        "{}\n",
    );
    write(
        &root.join("plugins/board/dashboard/plugin_api.py"),
        "from gateway.run import GatewayRunner\n",
    );
    write(
        &root.join("plugins/memory/honcho/plugin.yaml"),
        "name: honcho\n",
    );
    write(&root.join("plugins/memory/honcho/client.py"), "");
    write(
        &root.join("plugins/memory/loader.py"),
        "from .honcho import client\n",
    );
    write(
        &root.join("plugins/memory/sub/deep.py"),
        "from ..honcho import client\n",
    );
    write(
        &root.join("tools/typed.py"),
        "from typing import TYPE_CHECKING\nif TYPE_CHECKING:\n    from plugins.memory.honcho import client\n",
    );
    assert_eq!(
        module_to_core(root),
        vec!["plugins/board/dashboard/plugin_api.py:1 gateway.run.GatewayRunner"]
    );
    assert_eq!(
        core_to_module(root),
        vec![
            "plugins/memory/loader.py:1 plugins.memory.honcho",
            "plugins/memory/sub/deep.py:1 plugins.memory.honcho",
        ]
    );
}

#[test]
fn grouped_imports_count_each_module() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    for name in ["exa", "firecrawl"] {
        write(
            &root.join(format!("plugins/web/{name}/plugin.yaml")),
            &format!("name: {name}\n"),
        );
        write(&root.join(format!("plugins/web/{name}/provider.py")), "");
    }
    write(
        &root.join("tools/web.py"),
        "import plugins.web.exa, plugins.web.firecrawl\nfrom plugins.web import exa, firecrawl\nfrom plugins.web.exa.provider import A, B\n",
    );
    assert_eq!(
        core_to_module(root),
        vec![
            "tools/web.py:1 plugins.web.exa",
            "tools/web.py:1 plugins.web.firecrawl",
            "tools/web.py:2 plugins.web.exa",
            "tools/web.py:2 plugins.web.firecrawl",
            "tools/web.py:3 plugins.web.exa.provider",
        ]
    );
}

#[test]
fn only_a_rise_is_a_regression_and_it_names_the_import() {
    let baseline = Tally {
        module_to_core: BTreeMap::from([("plugins/a/x.py gateway.run.A".to_string(), 2)]),
        core_to_module: BTreeMap::from([("tools/t.py plugins.a".to_string(), 1)]),
    };
    let lower = Tally {
        module_to_core: BTreeMap::from([("plugins/a/x.py gateway.run.A".to_string(), 1)]),
        core_to_module: BTreeMap::from([("tools/t.py plugins.a".to_string(), 1)]),
    };
    assert_eq!(regressions(&lower, &baseline), Vec::<String>::new());
    let swap = Tally {
        module_to_core: BTreeMap::from([
            ("plugins/a/x.py gateway.run.A".to_string(), 1),
            ("plugins/b/y.py gateway.run._B".to_string(), 1),
        ]),
        core_to_module: BTreeMap::from([("tools/t.py plugins.a".to_string(), 1)]),
    };
    assert_eq!(
        regressions(&swap, &baseline),
        vec!["module_to_core: plugins/b/y.py gateway.run._B (1, baseline 0)"]
    );
}

#[test]
fn tally_keys_by_importing_file_and_counts_repeats() {
    let found = Found {
        module_to_core: vec![
            "plugins/a/x.py:3 gateway.run.A".to_string(),
            "plugins/a/x.py:90 gateway.run.A".to_string(),
        ],
        core_to_module: vec!["tools/t.py:1 plugins.a".to_string()],
    };
    let got = tally(&found);
    assert_eq!(
        got.module_to_core,
        BTreeMap::from([("plugins/a/x.py gateway.run.A".to_string(), 2)])
    );
    assert_eq!(
        got.core_to_module,
        BTreeMap::from([("tools/t.py plugins.a".to_string(), 1)])
    );
    assert_eq!(key("plugins/a/x.py:3 gateway.run.A"), "plugins/a/x.py gateway.run.A");
}

fn tally_of(sites: &[&str]) -> Tally {
    tally(&Found {
        module_to_core: Vec::new(),
        core_to_module: sites.iter().map(|s| s.to_string()).collect(),
    })
}

fn merge(a: &Tally, b: &Tally) -> Tally {
    let mut out = Tally::default();
    for src in [a, b] {
        for (k, v) in &src.module_to_core {
            out.module_to_core.insert(k.clone(), *v);
        }
        for (k, v) in &src.core_to_module {
            out.core_to_module
                .entry(k.clone())
                .and_modify(|e| *e = (*e).max(*v))
                .or_insert(*v);
        }
    }
    // Union, like git merging baselines whose new keys sit on different lines.
    // For distinct files the counts do not add; the max wins.
    out
}

#[test]
fn two_branches_adding_one_target_from_different_files_merge_green() {
    let x = "tools/x.py:4 plugins.a";
    let y = "tools/y.py:9 plugins.a";
    assert_eq!(
        regressions(&tally_of(&["tools/base.py:1 plugins.a", x, y]), &merge(&tally_of(&["tools/base.py:1 plugins.a", x]), &tally_of(&["tools/base.py:1 plugins.a", y]))),
        Vec::<String>::new()
    );
    let later = "tools/x.py:30 plugins.a";
    assert_eq!(
        regressions(
            &tally_of(&["tools/base.py:1 plugins.a", x, later]),
            &merge(&tally_of(&["tools/base.py:1 plugins.a", x]), &tally_of(&["tools/base.py:1 plugins.a", later])),
        ),
        vec!["core_to_module: tools/x.py plugins.a (2, baseline 1)"]
    );
}

#[test]
fn module_dirs_finds_yaml_and_dashboard_manifests() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    write(&root.join("plugins/a/plugin.yaml"), "name: a\n");
    write(&root.join("plugins/b/dashboard/manifest.json"), "{}\n");
    write(&root.join("plugins/b/dashboard/x.py"), "x = 1\n");
    let mut got = module_dirs(root)
        .expect("module_dirs")
        .iter()
        .map(|p| p.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/"))
        .collect::<Vec<_>>();
    got.sort();
    assert_eq!(got, vec!["plugins/a", "plugins/b"]);
}

#[test]
fn collect_matches_both_directions() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    write(&root.join("plugins/a/plugin.yaml"), "name: a\n");
    write(
        &root.join("plugins/a/mod.py"),
        "from gateway.run import GatewayRunner\n",
    );
    write(&root.join("tools/c.py"), "from plugins.a.mod import Thing\n");
    let found = collect(root);
    assert_eq!(found.module_to_core, module_to_core(root));
    assert_eq!(found.core_to_module, core_to_module(root));
    assert!(found.module_to_core.iter().any(|s| s.contains("gateway.run")));
    assert!(found.core_to_module.iter().any(|s| s.contains("plugins.a.mod")));
}
