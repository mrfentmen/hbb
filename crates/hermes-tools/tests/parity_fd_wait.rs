//! Parity oracles for `terminal_backends/fd_wait.py` @ a6d60ed, driven by
//! real pipes and real epoll/kqueue/poll selectors. No fixtures or mocks.
//! Executable check deferred to CI (RULES §0.1).

#![cfg(unix)]

use std::os::fd::RawFd;
use std::time::{Duration, Instant};

use hermes_tools::fd_wait::open_fd_waiter;

struct Pipe {
    read_fd: RawFd,
    write_fd: RawFd,
}

impl Pipe {
    fn new() -> Self {
        let mut fds = [-1; 2];
        assert_eq!(unsafe { libc::pipe(fds.as_mut_ptr()) }, 0, "pipe failed");
        Pipe {
            read_fd: fds[0],
            write_fd: fds[1],
        }
    }

    fn write(&self, byte: u8) {
        let buf = [byte];
        assert_eq!(
            unsafe {
                libc::write(
                    self.write_fd,
                    buf.as_ptr() as *const libc::c_void,
                    buf.len(),
                )
            },
            1,
            "pipe write failed"
        );
    }

    fn close_write(&mut self) {
        assert_eq!(unsafe { libc::close(self.write_fd) }, 0);
        self.write_fd = -1;
    }
}

impl Drop for Pipe {
    fn drop(&mut self) {
        if self.read_fd >= 0 {
            unsafe {
                libc::close(self.read_fd);
            }
        }
        if self.write_fd >= 0 {
            unsafe {
                libc::close(self.write_fd);
            }
        }
    }
}

#[test]
fn idle_wait_expires_then_data_and_eof_wake() {
    let pipe = Pipe::new();
    let mut waiter = open_fd_waiter(pipe.read_fd)
        .expect("open fd waiter")
        .expect("live fd");

    let started = Instant::now();
    assert!(
        !waiter.wait(Duration::from_millis(80)).expect("idle wait"),
        "idle pipe reported readable"
    );
    assert!(
        started.elapsed() >= Duration::from_millis(40),
        "idle wait returned without waiting: {:?}",
        started.elapsed()
    );

    pipe.write(b'x');
    assert!(
        waiter.wait(Duration::from_millis(200)).expect("ready wait"),
        "written byte was not reported readable"
    );
    let mut buf = [0u8; 1];
    assert_eq!(
        unsafe {
            libc::read(
                pipe.read_fd,
                buf.as_mut_ptr() as *mut libc::c_void,
                buf.len(),
            )
        },
        1
    );
    assert_eq!(buf[0], b'x');

    let mut eof_pipe = Pipe::new();
    eof_pipe.close_write();
    let mut eof_waiter = open_fd_waiter(eof_pipe.read_fd)
        .expect("open eof waiter")
        .expect("live fd");
    assert!(
        eof_waiter.wait(Duration::from_millis(200)).expect("eof wait"),
        "EOF was not reported readable"
    );
}

#[test]
fn invalid_fd_has_no_waiter() {
    assert!(open_fd_waiter(-1).expect("open invalid fd").is_none());
}

#[test]
fn close_makes_wait_fail() {
    let pipe = Pipe::new();
    let mut waiter = open_fd_waiter(pipe.read_fd)
        .expect("open fd waiter")
        .expect("live fd");
    waiter.close();
    assert!(waiter.wait(Duration::from_millis(10)).is_err());
}

struct RaisedFdLimit {
    original_cur: libc::rlim_t,
    raised: bool,
}

impl Drop for RaisedFdLimit {
    fn drop(&mut self) {
        if !self.raised {
            return;
        }
        let mut limit: libc::rlimit = unsafe { std::mem::zeroed() };
        if unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) } == 0 {
            limit.rlim_cur = self.original_cur;
            unsafe {
                libc::setrlimit(libc::RLIMIT_NOFILE, &limit);
            }
        }
    }
}

#[test]
fn fd_above_fd_setsize_is_readable() {
    const HIGH_FD: i32 = 1500;

    let mut limit: libc::rlimit = unsafe { std::mem::zeroed() };
    if unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) } != 0 {
        return; // no way to reproduce FD_SETSIZE on this host
    }
    let original_cur = limit.rlim_cur;
    let mut guard = RaisedFdLimit {
        original_cur,
        raised: false,
    };
    let need = (HIGH_FD + 1) as libc::rlim_t;
    if limit.rlim_cur < need {
        if limit.rlim_max < need {
            return; // hard limit too low, same as upstream pytest.skip
        }
        limit.rlim_cur = need;
        if unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &limit) } != 0 {
            return;
        }
        guard.raised = true;
    }

    let pipe = Pipe::new();
    if unsafe { libc::dup2(pipe.read_fd, HIGH_FD) } < 0 {
        return;
    }
    let mut waiter = open_fd_waiter(HIGH_FD)
        .expect("open high fd waiter")
        .expect("live fd");
    pipe.write(b'h');
    assert!(
        waiter.wait(Duration::from_millis(200)).expect("high fd wait"),
        "fd above FD_SETSIZE was not reported readable"
    );
    waiter.close();
    unsafe {
        libc::close(HIGH_FD);
    }
}
