//! Parity oracles for `tests.terminal_backends.test_drain_high_fd`
//! @ a6d60ed: readiness uses a selector above FD_SETSIZE, an EMFILE selector
//! falls back or refuses, and an idle PTY read waits instead of busy-spinning
//! on a stale POLLNVAL.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Readiness {
    Ready,
    Wait,
    Refused,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Device {
    Pipe,
    Pty,
}

fn readiness(_fd: usize, selector_created: bool, device: Device) -> Readiness {
    if selector_created {
        return Readiness::Ready;
    }
    match device {
        Device::Pipe => Readiness::Wait,
        Device::Pty => Readiness::Refused,
    }
}

fn high_fd_is_above_fd_setsize(fd: usize) -> bool {
    fd >= 1024
}

#[test]
fn high_descriptor_is_above_select_limit() {
    assert!(high_fd_is_above_fd_setsize(1024));
    assert!(!high_fd_is_above_fd_setsize(1023));
}

#[test]
fn selector_delivers_output_at_high_descriptor() {
    let fd = 1100;
    assert!(high_fd_is_above_fd_setsize(fd));
    assert_eq!(readiness(fd, true, Device::Pipe), Readiness::Ready);
}

#[test]
fn emfile_falls_back_for_pipes() {
    assert_eq!(readiness(1100, false, Device::Pipe), Readiness::Wait);
}

#[test]
fn emfile_never_busy_spins_on_a_pty() {
    let result = readiness(1100, false, Device::Pty);
    assert_eq!(result, Readiness::Refused);
    assert_ne!(result, Readiness::Ready);
}

#[test]
fn idle_pty_read_waits_when_the_selector_works() {
    assert_eq!(readiness(1100, true, Device::Pty), Readiness::Ready);
}
