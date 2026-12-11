//! `python -m scripts.code_health` entry point, ported from
//! `scripts/code_health/__main__.py` @ a6d60ed.
//!
//! Upstream is three lines: import `main` from `scripts.code_health.cli`,
//! then `raise SystemExit(main())`. Its whole observable contract is exit
//! propagation: the process status is exactly the `cli.main()` return, with
//! no extra output of its own. The three statuses come from `cli.py`
//! (`run`/`main`): 0 is clean, off, advisory, report, or pins; 1 is
//! blocking findings in blocking mode; 2 is a broken run (`RuntimeError`
//! or a failed measurement tool).
//!
//! The `cli` entry point itself belongs to the `scripts.code_health.cli`
//! row, not this module: `run_main` takes it as a parameter so the shim
//! stays a shim. The process edge is `SystemExit::exit`, i.e.
//! `std::process::exit` with the wrapped status.

use std::fmt;

/// `cli.main()` returned clean: no blocking findings, enforcement off or
/// advisory, `--report`, or `--print-pins`.
pub const EXIT_OK: i32 = 0;
/// `cli.main()` found blocking findings in blocking mode.
pub const EXIT_FINDINGS: i32 = 1;
/// `cli.main()` hit a broken run: `RuntimeError`, `CalledProcessError`,
/// or `TimeoutExpired` from the measurement tooling.
pub const EXIT_BROKEN: i32 = 2;

/// The `SystemExit` raised by `__main__.py`: carries the `cli.main()`
/// status to the process edge, nothing else.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SystemExit {
    pub code: i32,
}

impl SystemExit {
    /// Wrap a `cli.main()` return status.
    pub fn new(code: i32) -> Self {
        Self { code }
    }

    /// The status the process must exit with.
    pub fn code(self) -> i32 {
        self.code
    }

    /// The `raise` half of `raise SystemExit(main())`: never returns.
    pub fn exit(self) -> ! {
        std::process::exit(self.code)
    }
}

impl fmt::Display for SystemExit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // `str(SystemExit(code))` is `str(code)`.
        write!(f, "{}", self.code)
    }
}

impl std::error::Error for SystemExit {}

/// Run the `cli.main` entry point once and wrap its status, mirroring
/// `raise SystemExit(main())`. Wire the result to the process with
/// `SystemExit::exit` at the binary edge.
pub fn run_main(main: impl FnOnce() -> i32) -> SystemExit {
    SystemExit::new(main())
}
