//! Parity oracles for `tools/mcp/node_abi.py` @ a6d60ed.
//! Upstream tests: `tests/tools/mcp/test_mcp_node_abi.py` (POSIX remedy; the
//! module pins the POSIX shell form and skips on win32).

use hermes_tools::mcp_node_abi::{
    extract_abi_versions, extract_module_path, is_abi_failure, node_abi_error, package_of, remedy,
};
use std::path::Path;

fn managed() -> (std::path::PathBuf, &'static str, std::path::PathBuf) {
    let store = Path::new("/tmp/tools");
    (
        store.join("node-26.7.0-linux-x64/bin/node"),
        "26.7.0",
        store.join("npm-12.0.2-linux-x64/bin/npm"),
    )
}

/// Upstream `_DIES_ON_ABI` stderr shape: quoted addon path, version span,
/// `ERR_DLOPEN_FAILED`.
fn dies_on_abi(addon: &str) -> String {
    format!(
        "node:internal/modules/cjs/loader:1921\n  return process.dlopen(module, path.toNamespacedPath(filename));\n\n\
         Error: The module '{addon}'\nwas compiled against a different Node.js version using\n\
         NODE_MODULE_VERSION 127. This version of Node.js requires\nNODE_MODULE_VERSION 147. Please try \
         re-compiling or re-installing\n  code: 'ERR_DLOPEN_FAILED'\n}}\n\nNode.js v26.7.0\n"
    )
}

#[test]
fn no_markers_or_empty_stderr_is_none() {
    let (node, version, npm) = managed();
    assert!(node_abi_error("srv", "", Some((&node, version)), Some(&npm)).is_none());
    assert!(
        node_abi_error("srv", "Connection closed", Some((&node, version)), Some(&npm)).is_none()
    );
    // One marker suffices (upstream checks either marker).
    assert!(
        node_abi_error("srv", "code: 'ERR_DLOPEN_FAILED'", Some((&node, version)), Some(&npm))
            .is_some()
    );
}

#[test]
fn npx_cached_addon_names_rm_rf_and_rebuild_under_hermes_node() {
    // Upstream test_stdio_server_dying_on_a_node_abi_mismatch..., pinned
    // through node_abi_error directly (the probe/spawn ladder lives in
    // transport, not this module).
    let (node, version, npm) = managed();
    let entry = Path::new("/tmp/home/.npm/_npx/0e2eab1c");
    let addon = entry.join("node_modules/better-sqlite3/build/Release/better_sqlite3.node");

    let err = node_abi_error("sqlite", &dies_on_abi(&addon.to_string_lossy()), Some((&node, version)), Some(&npm))
        .expect("abi failure must error");
    let message = err.message();
    assert_eq!(message, &err.to_string());
    assert!(
        message.contains("NODE_MODULE_VERSION 127; Hermes's Node 26.7.0 needs 147"),
        "unexpected: {message}"
    );
    assert!(message.contains(&format!("rm -rf {}", entry.display())), "unexpected: {message}");
    assert!(
        message.contains(&format!(
            "PATH={}:\"$PATH\" {} rebuild better-sqlite3 --prefix {}",
            node.parent().unwrap().display(),
            npm.display(),
            entry.display()
        )),
        "unexpected: {message}"
    );
    // Permanent, not a retry-ladder case: the error type carries no retry hint.
    assert!(message.contains("rebuild the server under it"));
}

#[test]
fn non_npx_module_gets_rebuild_alone_with_scoped_package() {
    // Upstream test_the_remedy_never_points_the_server_at_another_node.
    let (node, version, npm) = managed();
    let pkg_root = Path::new("/usr/lib/node_modules/@acme/mcp-server");
    let stderr = format!(
        "Error: The module '{}/node_modules/sharp/build/Release/sharp-lin.node'\nwas compiled against a \
         different Node.js version using\nNODE_MODULE_VERSION 127. This version of Node.js requires\n\
         NODE_MODULE_VERSION 147.\n  code: 'ERR_DLOPEN_FAILED'\n",
        pkg_root.display()
    );

    let err = node_abi_error("imgs", &stderr, Some((&node, version)), Some(&npm)).expect("must error");
    let message = err.message();
    assert!(message.contains(&npm.to_string_lossy().into_owned()), "unexpected: {message}");
    assert!(
        message.contains(&node.parent().unwrap().to_string_lossy().into_owned()),
        "unexpected: {message}"
    );
    assert!(message.contains(" rebuild sharp --prefix "), "unexpected: {message}");
    assert!(message.contains(&pkg_root.to_string_lossy().into_owned()), "unexpected: {message}");
    assert!(!message.contains("rm -rf"), "unexpected: {message}");
    assert!(!message.contains("command:"), "unexpected: {message}");
}

#[test]
fn missing_managed_install_points_at_hermes_pm() {
    let err = node_abi_error("sqlite", &dies_on_abi("/x/y.node"), None, None).expect("must error");
    assert!(
        err.message().contains(
            "install Hermes's Node with `hermes pm install npm`, then run `hermes mcp test sqlite`"
        ),
        "unexpected: {}",
        err.message()
    );
    // Half-installed (node without npm) is the same install message.
    let (node, version, _) = managed();
    let err = node_abi_error("sqlite", &dies_on_abi("/x/y.node"), Some((&node, version)), None)
        .expect("must error");
    assert!(err.message().contains("hermes pm install npm"), "unexpected: {}", err.message());
}

#[test]
fn module_less_stderr_falls_back_to_the_shared_log() {
    let (node, version, npm) = managed();
    let err = node_abi_error(
        "srv",
        "NODE_MODULE_VERSION mismatch, see above",
        Some((&node, version)),
        Some(&npm),
    )
    .expect("must error");
    assert!(err.message().contains("see logs/mcp-stderr.log"), "unexpected: {}", err.message());
}

#[test]
fn module_without_node_modules_rebuilds_in_place() {
    // No innermost node_modules: root None -> in-place rebuild, no target.
    let (node, version, npm) = managed();
    let err = node_abi_error(
        "srv",
        "Error: '/opt/addons/x.node' was compiled: NODE_MODULE_VERSION 1 ERR_DLOPEN_FAILED",
        Some((&node, version)),
        Some(&npm),
    )
    .expect("must error");
    assert!(
        err.message().contains("in the server's package directory run"),
        "unexpected: {}",
        err.message()
    );
    // Direct unit pin of the same branch.
    let text = remedy(None, "", &node, &npm);
    assert!(text.starts_with("in the server's package directory run PATH="), "unexpected: {text}");
}

#[test]
fn extractors_mirror_upstream_searches() {
    assert!(!is_abi_failure(""));
    assert!(!is_abi_failure("Connection closed"));
    assert!(is_abi_failure("NODE_MODULE_VERSION 1"));
    assert_eq!(
        extract_module_path("Error: The module '/a/b.node'\nwas compiled"),
        Some("/a/b.node".to_string())
    );
    assert_eq!(
        extract_module_path("dlopen /c/d.node: something NODE_MODULE_VERSION"),
        Some("/c/d.node".to_string())
    );
    assert_eq!(extract_module_path("no addon here"), None);
    assert_eq!(
        extract_abi_versions("using\nNODE_MODULE_VERSION 127. X requires\nNODE_MODULE_VERSION 147"),
        Some(("127".to_string(), "147".to_string()))
    );
    assert_eq!(extract_abi_versions("no versions"), None);
}

#[test]
fn package_of_handles_scopes_and_missing_marks() {
    let (root, package) = package_of("/t/.npm/_npx/e/node_modules/better-sqlite3/build/x.node");
    assert_eq!(root.unwrap().to_string_lossy(), "/t/.npm/_npx/e");
    assert_eq!(package, "better-sqlite3");
    let (root, package) = package_of("/usr/lib/node_modules/@acme/mcp-server/node_modules/sharp/build/x.node");
    assert_eq!(root.unwrap().to_string_lossy(), "/usr/lib/node_modules/@acme/mcp-server");
    assert_eq!(package, "@acme/mcp-server");
    // Bare @scope with a file directly under it: upstream appends blindly.
    let (_, package) = package_of("/r/node_modules/@solo/x.node");
    assert_eq!(package, "@solo/x.node");
    // No node_modules at all.
    let (root, package) = package_of("/opt/addons/x.node");
    assert!(root.is_none());
    assert!(package.is_empty());
}
