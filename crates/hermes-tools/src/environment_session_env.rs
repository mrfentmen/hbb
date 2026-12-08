//! Bash session-snapshot script builders for the persistent terminal backend.
//!
//! PARITY: `terminal_backends/environment_session_env.py` @ a6d60ed (369
//! lines). Pure string builders: the CWD marker, the `export -p` dump that
//! strips per-session vars, the `init_session` bootstrap, and the per-command
//! wrapper. No module state lives here; callers supply quoting and markers.
//!
//! Divergences, all at seams the Python callers own:
//! - Python keyword defaults become [`WrapOptions`] / [`BootstrapOptions`];
//!   the generated shell text is unchanged. Upstream's bootstrap also takes
//!   `secret_src` / `secret_restore` but never reads them; omitted here.
//! - `_any_case` uses a small scanner instead of `re.sub`; bracket classes and
//!   letter-case expansion are identical for the upstream glob lists.
//! - `str` is UTF-8, so the 4 KiB marker search window is measured in bytes
//!   (rounded to a char boundary) rather than Python code points.

/// Upstream `_SNAPSHOT_EXCLUDED_ENV_REGEX`: the Python-side contract for the
/// bridged per-session vars the dump must never persist.
pub const SNAPSHOT_EXCLUDED_ENV_REGEX: &str = concat!(
    "^declare -x (HERMES_SESSION_|HERMES_UI_SESSION_ID|HERMES_CRON_AUTO_DELIVER_|",
    "HERMES_CRON_SESSION|HERMES_DELEGATED_CHILD_CONTEXT|",
    "HERMES_RPC_|HERMES_KERNEL_DIR)"
);

/// `mktemp` template suffix used by both dump sites.
pub const SNAP_TMP_SUFFIX: &str = ".tmp.XXXXXXXXXX";
/// Shell variable holding the allocated temp path.
pub const SNAP_TMP: &str = "\"$__hermes_snap_tmp\"";

/// Names whose value is a credential by convention.
pub const SECRET_SHAPED_NAME_GLOBS: &[&str] = &[
    "*_TOKEN",
    "*_TOKENS",
    "TOKEN",
    "*AUTHTOKEN",
    "*_KEY",
    "KEY",
    "*APIKEY",
    "*PRIVATEKEY",
    "*_KEY_ID",
    "*_ACCESS_KEY*",
    "*_CLIENT_ID",
    "*_SECRET",
    "*_SECRET_*",
    "SECRET",
    "*PASSWORD",
    "*_PASSWD",
    "PASSWD",
    "*_PASS",
    "PASS",
    "*_PWD",
    "*_AUTH",
    "*_BEARER",
    "*_DSN",
    "*_CREDENTIAL*",
    "*_CREDS*",
    "*COOKIE*",
    "*_WEBHOOK*",
];
/// Only these names have their VALUE checked for `user:pass@`.
pub const URL_SHAPED_NAME_GLOBS: &[&str] =
    &["*URL*", "*URI*", "*_DSN*", "*PROXY*", "*DATABASE*", "*CONN*", "*_HOST*"];
/// Cheap `compgen -X` superset; the exact lists are applied per name after it.
pub const CANDIDATE_NAME_GLOBS: &[&str] = &[
    "*TOKEN*",
    "*KEY*",
    "*SECRET*",
    "*PASS*",
    "*PWD*",
    "*AUTH*",
    "*BEARER*",
    "*DSN*",
    "*CRED*",
    "*COOKIE*",
    "*WEBHOOK*",
    "*_CLIENT_ID",
    "*UR[LI]*",
    "*PROXY*",
    "*DATABASE*",
    "*CONN*",
    "*_HOST*",
];

/// Upstream `_secret_fd_token`.
pub fn secret_fd_token(session_id: &str) -> String {
    format!("__HERMES_SFD_{session_id}__")
}

/// Upstream `_secret_gen_token`: swapped for a fresh dump generation at spawn.
pub fn secret_gen_token(session_id: &str) -> String {
    format!("__HERMES_SGEN_{session_id}__")
}

/// Upstream `_secret_src_token`: swapped for the fd of the opened snapshot.
pub fn secret_src_token(session_id: &str) -> String {
    format!("__HERMES_SSRC_{session_id}__")
}

/// Upstream `_secret_restore_token`: swapped for the fd of the secret pipe.
pub fn secret_restore_token(session_id: &str) -> String {
    format!("__HERMES_SRST_{session_id}__")
}

/// Upstream `_cwd_marker`.
pub fn cwd_marker(session_id: &str) -> String {
    format!("__HERMES_CWD_{session_id}__")
}

/// Upstream `_cwd_fallback_marker`.
pub fn cwd_fallback_marker(session_id: &str) -> String {
    format!("__HERMES_CWDFB_{session_id}__")
}

/// Upstream `_pipe_marker`.
pub fn pipe_marker(session_id: &str) -> String {
    format!("__HERMES_PIPE_{session_id}__")
}

/// Upstream `_cd_with_fallback`: walk to the nearest existing ancestor, then
/// `$HOME`, then `/`, and print the fallback marker. Without a fallback
/// marker (an explicit workdir) a missing directory is refused with 126.
pub fn cd_with_fallback(quoted_cwd: &str, fallback_marker: &str) -> String {
    if fallback_marker.is_empty() {
        return format!("builtin cd -- {quoted_cwd} || exit 126");
    }
    format!(
        concat!(
            "builtin cd -- {cwd} 2>/dev/null || {{ __hermes_d={cwd}\n",
            "while [ -n \"$__hermes_d\" ] && ! builtin cd -- \"$__hermes_d\" 2>/dev/null; do\n",
            "  case $__hermes_d in /*/*|[!/]*/*) __hermes_d=${{__hermes_d%/*}};; /?*) __hermes_d=/;; *) __hermes_d=;; esac\n",
            "done\n",
            "[ -n \"$__hermes_d\" ] || builtin cd -- \"$HOME\" 2>/dev/null || builtin cd / || exit 126\n",
            "printf '\\n{marker}%s{marker}\\n' \"$(pwd -P)\"; }}"
        ),
        cwd = quoted_cwd,
        marker = fallback_marker,
    )
}

/// Upstream `_pipe_marker_printf`: emit `PIPESTATUS` on its own line.
pub fn pipe_marker_printf(marker: &str) -> String {
    format!("printf '\\n{marker}%s{marker}\\n' \"${{__hermes_ps[*]-}}\"")
}

/// Upstream `_eval_capturing_pipestatus`: keep the last pipeline's statuses as
/// side data while `$?` remains the shell's own exit code.
pub fn eval_capturing_pipestatus(escaped: &str) -> String {
    format!(
        "eval '{escaped}\n\n__hermes_rc=$? __hermes_ps=(\"${{PIPESTATUS[@]}}\"); (exit $__hermes_rc) && :'"
    )
}

/// Upstream `_can_capture_pipestatus`: an unterminated heredoc or trailing
/// backslash would swallow/join the capture line, so run those unchanged.
pub fn can_capture_pipestatus(command: &str) -> bool {
    !command.contains("<<") && !command.ends_with('\\')
}

/// Upstream `_cwd_marker_printf`.
pub fn cwd_marker_printf(marker: &str) -> String {
    format!("printf '\\n{marker}%s{marker}\\n' \"$(pwd -P)\"")
}

/// Upstream `_any_case`: `*glob*` with every letter as a `[Xx]` class; bracket
/// expressions keep their letters but gain both cases (bash 3.2's `compgen -X`
/// ignores `nocasematch`).
pub fn any_case(glob: &str) -> String {
    let mut out = String::with_capacity(glob.len() * 2);
    let mut chars = glob.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '[' => {
                let mut content = String::new();
                let mut closed = false;
                for c in chars.by_ref() {
                    if c == ']' {
                        closed = true;
                        break;
                    }
                    content.push(c);
                }
                if !closed {
                    out.push('[');
                    out.push_str(&any_case(&content));
                    break;
                }
                out.push('[');
                let mut seen: Vec<char> = Vec::new();
                for c in content.chars() {
                    for variant in [c.to_ascii_uppercase(), c.to_ascii_lowercase()] {
                        if !seen.contains(&variant) {
                            seen.push(variant);
                        }
                    }
                }
                for variant in seen {
                    out.push(variant);
                }
                out.push(']');
            }
            c if c.is_ascii_alphabetic() => {
                out.push('[');
                out.push(c.to_ascii_uppercase());
                out.push(c.to_ascii_lowercase());
                out.push(']');
            }
            c => out.push(c),
        }
    }
    out
}

/// Upstream `_SHELL_ENV_NAME_RE` (`^[A-Za-z_][A-Za-z0-9_]*$`), applied to
/// caller-supplied secret names before they become shell syntax.
fn is_shell_env_name(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Upstream `_secret_handoff_snippet`: NUL-delimited `NAME=<declare -p NAME>`
/// records to fd *secret_fd*, then an empty record; the values never reach the
/// on-disk snapshot. A failed write drops the value and withholds the closing
/// record (fail closed).
pub fn secret_handoff_snippet(secret_fd: &str, secret_names: &[&str], generation: &str) -> String {
    let mut names: Vec<&str> = secret_names
        .iter()
        .copied()
        .filter(|name| is_shell_env_name(name))
        .collect();
    names.sort_unstable();
    names.dedup();
    let secret = SECRET_SHAPED_NAME_GLOBS
        .iter()
        .copied()
        .chain(names.iter().copied())
        .collect::<Vec<_>>()
        .join("|");
    let url = URL_SHAPED_NAME_GLOBS.join("|");
    let mut candidates: Vec<String> = CANDIDATE_NAME_GLOBS
        .iter()
        .map(|glob| any_case(glob))
        .collect();
    candidates.extend(names.iter().map(|name| (*name).to_owned()));
    let candidates = candidates.join("|");
    format!(
        concat!(
            "builtin set +e; builtin trap '' PIPE; builtin shopt -s extglob; ",
            "__hermes_ifs=${{IFS-}}; IFS=$'\\n'; __hermes_bad=; ",
            "builtin printf '__hermes_sgen=%s\\n' {generation}; ",
            "__hermes_c=$(builtin compgen -A export -X '!@({candidates})'); builtin shopt -s nocasematch; ",
            "for __hermes_v in $__hermes_c; do ",
            "case \"$__hermes_v\" in {secret}) ;; {url}) ",
            "case \"${{!__hermes_v-}}\" in *://*:*@*) ;; *) continue ;; esac ;; *) continue ;; esac; ",
            "{{ builtin printf '%s=' \"$__hermes_v\" && builtin declare -p \"$__hermes_v\" && builtin printf '\\0'; }} ",
            ">&{fd} 2>/dev/null || __hermes_bad=1; ",
            "builtin export -n \"$__hermes_v\"; builtin unset \"$__hermes_v\" 2>/dev/null; done; ",
            "[ -z \"$__hermes_bad\" ] && builtin printf '\\0' >&{fd} 2>/dev/null; ",
            "IFS=$__hermes_ifs; builtin unset __hermes_v __hermes_c __hermes_ifs __hermes_bad; "
        ),
        generation = generation,
        candidates = candidates,
        secret = secret,
        url = url,
        fd = secret_fd,
    )
}

/// Upstream `_secret_restore_lines`: `read -d ''` + `eval`, never
/// `source /dev/fd/N` (bash 3.2 sources nothing from a pipe).
pub fn secret_restore_lines(restore_fd: &str) -> String {
    format!(
        concat!(
            "IFS= builtin read -r -d '' __hermes_d <&{fd} || :; builtin eval \"${{__hermes_d-}}\"; ",
            "builtin unset __hermes_d __hermes_sgen"
        ),
        fd = restore_fd,
    )
}

/// Python `shlex.quote` (posix): quote only when the string contains a char
/// outside `[A-Za-z0-9_@%+=:,./-]`.
fn shell_quote(value: &str) -> String {
    if value.is_empty() {
        return "''".to_owned();
    }
    if value
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"_@%+=:,./-".contains(&b))
    {
        return value.to_owned();
    }
    format!("'{}'", value.replace('\'', "'\"'\"'"))
}

/// Upstream `_export_dump_excluding_session_vars`: unset the bridged session
/// vars in a subshell BEFORE `export -p` so multi-line values cannot smuggle
/// continuation lines into the snapshot, then redirect the dump with `>|` to
/// *tmp_path* (mktemp's existing file, which `set -C` would refuse with `>`).
pub fn export_dump_excluding_session_vars(
    tmp_path: &str,
    excluded_names: &[&str],
    secret_fd: &str,
    secret_names: &[&str],
    secret_gen: &str,
) -> String {
    let mut safe: Vec<&str> = excluded_names
        .iter()
        .copied()
        .filter(|name| !name.is_empty())
        .collect();
    safe.sort_unstable();
    safe.dedup();
    let extra: String = safe
        .iter()
        .map(|name| format!(" {}", shell_quote(name)))
        .collect();
    let handoff = if secret_fd.is_empty() {
        String::new()
    } else {
        secret_handoff_snippet(secret_fd, secret_names, secret_gen)
    };
    format!(
        concat!(
            "{{ ( unset ${{!HERMES_SESSION_*}} ${{!HERMES_CRON_AUTO_DELIVER_*}} ",
            "AI_AGENT HERMES_AGENT ",
            "HERMES_DELEGATED_CHILD_CONTEXT HERMES_CRON_SESSION ",
            "${{!HERMES_RPC_*}} HERMES_KERNEL_DIR ",
            "HERMES_UI_SESSION_ID{extra} 2>/dev/null; ",
            "builtin export -n SHELLOPTS BASHOPTS 2>/dev/null; ",
            "{handoff}export -p; ) || true; }} ",
            ">| {path}"
        ),
        extra = extra,
        handoff = handoff,
        path = tmp_path,
    )
}

/// Keyword arguments of upstream `_snapshot_bootstrap_script`.
#[derive(Default)]
pub struct BootstrapOptions<'a> {
    pub quoted_cwd: &'a str,
    pub quoted_snap: &'a str,
    pub snap_tmp_template: &'a str,
    pub excluded_names: &'a [&'a str],
    pub cwd_marker: &'a str,
    pub secret_fd: &'a str,
    pub secret_names: &'a [&'a str],
    pub secret_gen: &'a str,
}

/// Upstream `_snapshot_bootstrap_script`: assemble the snapshot in a
/// `mktemp` file, then `mv` it over the final path so a concurrent `source`
/// never reads a half-written file.
pub fn snapshot_bootstrap_script(opts: &BootstrapOptions<'_>) -> String {
    let dump = export_dump_excluding_session_vars(
        SNAP_TMP,
        opts.excluded_names,
        opts.secret_fd,
        opts.secret_names,
        opts.secret_gen,
    );
    format!(
        concat!(
            "umask 077\n",
            "__hermes_snap_tmp=$(mktemp {template}) || exit 1\n",
            "{dump}\n",
            "__hermes_fns=$(declare -F | awk '{{print $3}}' | grep -vE '^_[^_]') || true\n",
            "[ -n \"$__hermes_fns\" ] && declare -f $__hermes_fns >> {tmp} 2>/dev/null || true\n",
            "alias -p >> {tmp}\n",
            "echo 'shopt -s expand_aliases' >> {tmp}\n",
            "echo 'set +e' >> {tmp}\n",
            "echo 'set +u' >> {tmp}\n",
            "mv -f {tmp} {snap} || rm -f {tmp}\n",
            "builtin cd -- {cwd} 2>/dev/null || true\n",
            "{marker}\n"
        ),
        template = opts.snap_tmp_template,
        dump = dump,
        tmp = SNAP_TMP,
        snap = opts.quoted_snap,
        cwd = opts.quoted_cwd,
        marker = cwd_marker_printf(opts.cwd_marker),
    )
}

/// Upstream `_passthrough_save_restore`: save profile-scoped passthrough vars
/// before the snapshot is sourced and restore (or unset) them afterwards.
/// Values stay in environment memory and never enter the command string.
pub fn passthrough_save_restore(names: &[&str]) -> (Vec<String>, Vec<String>) {
    let mut save = Vec::new();
    let mut restore = Vec::new();
    for name in names {
        let marker = format!("_HERMES_RUNTIME_PASSTHROUGH_{name}");
        let present = format!("{marker}_PRESENT");
        let value = format!("{marker}_VALUE");
        save.push(format!("{present}=${{{name}+x}}"));
        save.push(format!("{value}=${{{name}-}}"));
        restore.push(format!(
            "if [ \"${present}\" = x ]; then export {name}=\"${value}\"; else unset {name}; fi"
        ));
        restore.push(format!("unset {present} {value}"));
    }
    (save, restore)
}

/// Keyword arguments of upstream `_wrap_command_script`. `persist_env`
/// defaults to `true`, as in Python; every other default is empty/false.
pub struct WrapOptions<'a> {
    pub quoted_cwd: &'a str,
    pub quoted_snap: &'a str,
    pub snap_tmp_template: &'a str,
    pub passthrough_names: &'a [&'a str],
    pub snapshot_ready: bool,
    pub cwd_marker: &'a str,
    pub pipe_marker: &'a str,
    pub persist_env: bool,
    pub seed_snaps: &'a [&'a str],
    pub cwd_fallback_marker: &'a str,
    pub secret_fd: &'a str,
    pub secret_names: &'a [&'a str],
    pub secret_gen: &'a str,
    pub secret_src: &'a str,
    pub secret_restore: &'a str,
}

impl Default for WrapOptions<'_> {
    fn default() -> Self {
        Self {
            quoted_cwd: "",
            quoted_snap: "",
            snap_tmp_template: "",
            passthrough_names: &[],
            snapshot_ready: false,
            cwd_marker: "",
            pipe_marker: "",
            persist_env: true,
            seed_snaps: &[],
            cwd_fallback_marker: "",
            secret_fd: "",
            secret_names: &[],
            secret_gen: "",
            secret_src: "",
            secret_restore: "",
        }
    }
}

/// Upstream `_wrap_command_script`: source the snapshot, cd, run the command,
/// re-dump the environment atomically, emit the CWD marker, exit with the
/// command's code. With `persist_env = false` the re-dump is skipped.
pub fn wrap_command_script(command: &str, opts: &WrapOptions<'_>) -> String {
    let escaped = command.replace('\'', "'\\''");
    let capture = !opts.pipe_marker.is_empty() && can_capture_pipestatus(command);
    let (save, restore) = passthrough_save_restore(opts.passthrough_names);
    let mut parts = save;
    if opts.snapshot_ready && !opts.secret_src.is_empty() {
        parts.push(format!("source /dev/fd/{} >/dev/null 2>&1 || true", opts.secret_src));
        parts.push(secret_restore_lines(opts.secret_restore));
    } else if opts.snapshot_ready && !opts.seed_snaps.is_empty() {
        parts.push(format!(
            "for __hermes_s in {} {}; do if [ -f \"$__hermes_s\" ]; then source \"$__hermes_s\" >/dev/null 2>&1 || true; break; fi; done",
            opts.quoted_snap,
            opts.seed_snaps.join(" "),
        ));
    } else if opts.snapshot_ready {
        parts.push(format!("source {} >/dev/null 2>&1 || true", opts.quoted_snap));
    }
    parts.extend(restore);
    let run = if capture {
        eval_capturing_pipestatus(&escaped)
    } else {
        format!("eval '{escaped}'")
    };
    let run_line = if opts.secret_fd.is_empty() {
        run
    } else {
        let closers = if opts.snapshot_ready && !opts.secret_src.is_empty() {
            format!(" {}>&- {}<&-", opts.secret_src, opts.secret_restore)
        } else {
            String::new()
        };
        format!("{run} {}&-{closers}", opts.secret_fd)
    };
    parts.push(
        "export AI_AGENT=\"${AI_AGENT:-hermes-agent}\" HERMES_AGENT=\"${HERMES_AGENT:-true}\""
            .to_owned(),
    );
    parts.push("export GIT_PAGER=\"${GIT_PAGER:-cat}\" PAGER=\"${PAGER:-cat}\"".to_owned());
    parts.push(cd_with_fallback(opts.quoted_cwd, opts.cwd_fallback_marker));
    parts.push(run_line);
    parts.push("__hermes_ec=$?".to_owned());
    parts.push("umask 077".to_owned());
    if opts.snapshot_ready && opts.persist_env {
        let dump = export_dump_excluding_session_vars(
            SNAP_TMP,
            opts.passthrough_names,
            opts.secret_fd,
            opts.secret_names,
            opts.secret_gen,
        );
        parts.push(format!(
            "__hermes_snap_tmp=$(mktemp {template}) && {{ {dump} && mv -f {tmp} {snap}; }} 2>/dev/null || rm -f {tmp} 2>/dev/null || true",
            template = opts.snap_tmp_template,
            dump = dump,
            tmp = SNAP_TMP,
            snap = opts.quoted_snap,
        ));
    }
    if capture {
        parts.push(pipe_marker_printf(opts.pipe_marker));
    }
    parts.push(cwd_marker_printf(opts.cwd_marker));
    parts.push("exit $__hermes_ec".to_owned());
    parts.join("\n")
}

/// Upstream `_split_cwd_marker`: locate the last `marker<path>marker` pair and
/// return `(path_or_None, output_without_marker_line)`, or `None` when no
/// complete pair exists. The stripped span starts at the injected leading
/// newline and ends after the marker line's newline.
pub fn split_cwd_marker(output: &str, marker: &str) -> Option<(Option<String>, String)> {
    if marker.is_empty() {
        return None;
    }
    let last = output.rfind(marker)?;
    let mut start = last.saturating_sub(4096);
    while start > 0 && !output.is_char_boundary(start) {
        start -= 1;
    }
    let first = start + output.get(start..last)?.rfind(marker)?;
    let path = &output[first + marker.len()..last];
    let path = if path.is_empty() {
        None
    } else {
        Some(path.to_owned())
    };
    let line_start = output[..first].rfind('\n').unwrap_or(first);
    let after = last + marker.len();
    let line_end = output[after..]
        .find('\n')
        .map(|offset| after + offset + 1)
        .unwrap_or(output.len());
    let stripped = format!("{}{}", &output[..line_start], &output[line_end..]);
    Some((path, stripped))
}
