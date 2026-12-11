//! Incremental sandbox log reads for the non-local process poller.
//!
//! PARITY: `terminal_backends/process_registry_env_log.py` @ a6d60ed (97
//! lines). One `execute()` per poll reads only new log bytes and reports
//! liveness in the same reply, because sandboxes rate-limit exec starts.
//!
//! Divergences at host seams only:
//! - `env.execute(command, cwd="/", timeout=5)` becomes [`EnvExecutor`], whose
//!   implementer maps a missing `output` key to an empty string.
//! - `LogDelta` is a struct, not a `NamedTuple`; `size`/`offset` are `u128`
//!   because the upstream header allows 20 ASCII digits.
//! - Exit codes are `i32` (the shell records process statuses).

/// One parsed `log_delta_command` reply. `exit_code` is `None` while the
/// process runs; once it has exited it is the recorded code, or `-1` when the
/// wrapper recorded none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogDelta {
    pub size: u128,
    pub offset: u128,
    pub exit_code: Option<i32>,
    pub delta: String,
}

/// Shell command that reads only log bytes written since `offset` and reports
/// the process status in the same exec.
///
/// Prints one header line `"<size> <offset> <status>"` then the bytes in
/// `[offset, size)`. `status` is `run` while `kill -0` on the pid file
/// succeeds, else `exit:<code>` (no digits when the exit file is missing). The
/// header comes first so log content cannot forge it. Status is read before
/// size: once the wrapper is gone its output is complete in the log. While
/// running, the window end is pulled back to a UTF-8 boundary (up to 3
/// continuation bytes held for the next poll); after an exit nothing is held
/// back.
pub fn log_delta_command(
    quoted_log_path: &str,
    offset: u128,
    quoted_pid_path: &str,
    quoted_exit_path: &str,
) -> String {
    format!(
        "if kill -0 \"$(cat {pid} 2>/dev/null)\" 2>/dev/null; then T=run; \
         else T=\"exit:$(cat {exit} 2>/dev/null | tr -dc '0-9')\"; fi; \
         O={offset}; \
         S=$({{ wc -c < {log}; }} 2>/dev/null | tr -dc '0-9'); \
         S=${{S:-0}}; \
         if [ \"$S\" -lt \"$O\" ]; then O=0; fi; \
         case \"$T\" in exit:*) ;; *) \
         N=0; P=$S; while [ \"$P\" -gt \"$O\" ] && [ \"$N\" -lt 3 ]; do \
         B=$(tail -c +$P {log} 2>/dev/null | head -c 1 | od -An -to1 | tr -dc '0-9'); \
         case \"$B\" in 2[0-7][0-7]) P=$((P-1)); N=$((N+1));; *) break;; esac; done; \
         if [ \"$N\" -gt 0 ] || [ \"$P\" -eq \"$S\" ]; then \
         B=$(tail -c +$P {log} 2>/dev/null | head -c 1 | od -An -to1 | tr -dc '0-9'); \
         case \"$B\" in 3[0-3][0-7]) L=2;; 3[4-5][0-7]) L=3;; 3[6-7][0-7]) L=4;; *) L=1;; esac; \
         if [ \"$L\" -gt $((N+1)) ]; then S=$((P-1)); fi; fi; \
         esac; \
         echo \"$S $O $T\"; \
         if [ \"$S\" -gt \"$O\" ]; then \
         tail -c +$((O+1)) {log} 2>/dev/null | head -c $((S-O)); fi",
        pid = quoted_pid_path,
        exit = quoted_exit_path,
        log = quoted_log_path,
    )
}

fn take_bounded_digits(input: &str, max: usize) -> Option<(u128, &str)> {
    let count = input.bytes().take_while(|byte| byte.is_ascii_digit()).count();
    if count == 0 || count > max {
        return None;
    }
    let (digits, rest) = input.split_at(count);
    Some((digits.parse().ok()?, rest))
}

/// Parse a `log_delta_command` reply. `None` when it has no usable header:
/// the caller drops that reply rather than act on a half-read value.
pub fn parse_log_delta_reply(raw: &str) -> Option<LogDelta> {
    let (header, delta) = raw.split_once('\n').unwrap_or((raw, ""));
    let header = header.trim();
    let (size, rest) = take_bounded_digits(header, 20)?;
    let (offset, status) = take_bounded_digits(rest.strip_prefix(' ')?, 20)?;
    let status = status.strip_prefix(' ')?;
    let exit_code = if status == "run" {
        None
    } else {
        let digits = status.strip_prefix("exit:")?;
        if digits.len() > 9 || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        Some(if digits.is_empty() {
            -1
        } else {
            digits.parse().ok()?
        })
    };
    Some(LogDelta {
        size,
        offset,
        exit_code,
        delta: delta.to_string(),
    })
}

/// The sandbox environment's `execute(command, cwd, timeout_secs)` seam.
/// `cwd` is `"/"` and `timeout_secs` is `5`, as upstream.
pub trait EnvExecutor {
    /// Output text; an empty string means "no output" (missing `output` key).
    fn execute(&self, command: &str, cwd: &str, timeout_secs: u64) -> String;
}

/// Separate liveness and exit-code reads for a reply the combined command
/// could not deliver. `None` while the process looks alive, else the recorded
/// code (`-1` if none).
pub fn fallback_exit_code<E: EnvExecutor + ?Sized>(
    env: &E,
    quoted_pid_path: &str,
    quoted_exit_path: &str,
) -> Option<i32> {
    let check = env.execute(
        &format!(
            "kill -0 \"$(cat {pid} 2>/dev/null)\" 2>/dev/null; echo $?",
            pid = quoted_pid_path
        ),
        "/",
        5,
    );
    let check_output = check.trim();
    if check_output.is_empty() {
        return None;
    }
    if check_output.lines().last().is_none_or(|line| line.trim() == "0") {
        return None;
    }
    let exit_output = env.execute(
        &format!("cat {exit} 2>/dev/null", exit = quoted_exit_path),
        "/",
        5,
    );
    Some(
        exit_output
            .trim()
            .lines()
            .last()
            .and_then(|line| line.trim().parse::<i32>().ok())
            .unwrap_or(-1),
    )
}
