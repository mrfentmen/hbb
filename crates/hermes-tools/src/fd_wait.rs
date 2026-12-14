//! POSIX fd-readiness helper ported from `terminal_backends/fd_wait.py`
//! (@ a6d60ed, 58 LOC).
//!
//! `select()` cannot watch an fd at or above FD_SETSIZE (1024), so a
//! long-lived process loses output from a pipe whose fd crossed that line.
//! An epoll/kqueue selector has no such ceiling. `poll()` is the fallback:
//! unlike epoll/kqueue it needs no fd of its own, so it still works when the
//! process hits its fd limit. On macOS a PTY master is a character device and
//! `poll()` reports it POLLNVAL (readable at once), which would spin a read
//! loop; `open_fd_waiter` raises there instead of returning that fallback.
//!
//! On other POSIX targets `poll()` is the default selector, matching Python's
//! `DefaultSelector` fallback when no epoll/kqueue is available.

#![cfg(unix)]

use std::io;
use std::os::fd::RawFd;
use std::time::{Duration, Instant};

/// Readability wait on one fd. Owns its selector (epoll/kqueue are fds
/// themselves): create once per reader and `close()` when the reader is done.
pub struct FdWaiter {
    fd: RawFd,
    selector: Selector,
}

enum Selector {
    /// `poll()` needs no fd of its own. Any reported event, including
    /// POLLHUP/POLLERR/POLLNVAL, counts as ready (as in Python's selectors).
    Poll,
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    Native(RawFd),
    Closed,
}

impl FdWaiter {
    /// True as soon as the fd is readable (EOF and hangup included), false
    /// when `timeout` elapses idle.
    pub fn wait(&self, timeout: Duration) -> io::Result<bool> {
        match self.selector {
            Selector::Poll => retry_on_eintr(timeout, |ms| {
                let mut poll_fd = libc::pollfd {
                    fd: self.fd,
                    events: libc::POLLIN,
                    revents: 0,
                };
                unsafe { libc::poll(&mut poll_fd, 1, ms) }
            }),
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            Selector::Native(selector_fd) => native_wait(selector_fd, timeout),
            Selector::Closed => Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "selector is closed",
            )),
        }
    }

    /// Release the selector. The fd being watched is not owned here.
    pub fn close(&mut self) {
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        {
            if let Selector::Native(selector_fd) = self.selector {
                unsafe {
                    libc::close(selector_fd);
                }
            }
        }
        self.selector = Selector::Closed;
    }
}

impl Drop for FdWaiter {
    fn drop(&mut self) {
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        {
            if let Selector::Native(selector_fd) = self.selector {
                unsafe {
                    libc::close(selector_fd);
                }
            }
        }
    }
}

/// Return a waiter for `fd`, or None only when the fd is invalid. Returns an
/// error when no safe wait exists (a macOS character device without a
/// selector, where poll would report ready at once).
pub fn open_fd_waiter(fd: RawFd) -> io::Result<Option<FdWaiter>> {
    match create_default(fd) {
        Ok(waiter) => Ok(Some(waiter)),
        Err(err) => {
            // Registering a closed fd is EBADF here; Python reports
            // ValueError for an out-of-range fd and maps both to None.
            if err.raw_os_error() == Some(libc::EBADF) {
                return Ok(None);
            }
            #[cfg(target_os = "macos")]
            if is_char_device(fd) {
                return Err(err);
            }
            Ok(Some(FdWaiter {
                fd,
                selector: Selector::Poll,
            }))
        }
    }
}

#[cfg(target_os = "linux")]
fn create_default(fd: RawFd) -> io::Result<FdWaiter> {
    let selector_fd = unsafe { libc::epoll_create1(libc::EPOLL_CLOEXEC) };
    if selector_fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // On error the local is dropped, which closes the epoll fd.
    let waiter = FdWaiter {
        fd,
        selector: Selector::Native(selector_fd),
    };
    let mut event: libc::epoll_event = unsafe { std::mem::zeroed() };
    event.events = libc::EPOLLIN as u32;
    event.u64 = fd as u64;
    if unsafe { libc::epoll_ctl(selector_fd, libc::EPOLL_CTL_ADD, fd, &mut event) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(waiter)
}

#[cfg(target_os = "macos")]
fn create_default(fd: RawFd) -> io::Result<FdWaiter> {
    let selector_fd = unsafe { libc::kqueue() };
    if selector_fd < 0 {
        return Err(io::Error::last_os_error());
    }
    let waiter = FdWaiter {
        fd,
        selector: Selector::Native(selector_fd),
    };
    let mut event: libc::kevent = unsafe { std::mem::zeroed() };
    event.ident = fd as libc::uintptr_t;
    event.filter = libc::EVFILT_READ;
    event.flags = libc::EV_ADD;
    let no_wait = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    if unsafe { libc::kevent(selector_fd, &event, 1, std::ptr::null_mut(), 0, &no_wait) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(waiter)
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn create_default(fd: RawFd) -> io::Result<FdWaiter> {
    Ok(FdWaiter {
        fd,
        selector: Selector::Poll,
    })
}

#[cfg(target_os = "linux")]
fn native_wait(selector_fd: RawFd, timeout: Duration) -> io::Result<bool> {
    retry_on_eintr(timeout, |ms| {
        let mut event: libc::epoll_event = unsafe { std::mem::zeroed() };
        unsafe { libc::epoll_wait(selector_fd, &mut event, 1, ms) }
    })
}

#[cfg(target_os = "macos")]
fn native_wait(selector_fd: RawFd, timeout: Duration) -> io::Result<bool> {
    retry_on_eintr(timeout, |ms| {
        let mut wait = libc::timespec {
            tv_sec: (ms / 1000) as libc::time_t,
            tv_nsec: (ms % 1000) as libc::c_long * 1_000_000,
        };
        let mut event: libc::kevent = unsafe { std::mem::zeroed() };
        unsafe {
            libc::kevent(
                selector_fd,
                std::ptr::null(),
                0,
                &mut event,
                1,
                &wait,
            )
        }
    })
}

/// Python converts the timeout to whole milliseconds (truncating); so do we.
/// A negative timeout is clamped to zero by `Duration` already.
fn timeout_ms(timeout: Duration) -> i32 {
    timeout.as_millis().min(i32::MAX as u128) as i32
}

/// PEP 475: a signal must not end the wait early. Retry with the time left.
fn retry_on_eintr(timeout: Duration, mut syscall: impl FnMut(i32) -> i32) -> io::Result<bool> {
    let deadline = Instant::now().checked_add(timeout).unwrap_or_else(Instant::now);
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        let rc = syscall(timeout_ms(remaining));
        if rc >= 0 {
            return Ok(rc > 0);
        }
        let err = io::Error::last_os_error();
        if err.kind() == io::ErrorKind::Interrupted {
            continue;
        }
        return Err(err);
    }
}

#[cfg(target_os = "macos")]
fn is_char_device(fd: RawFd) -> bool {
    let mut info: libc::stat = unsafe { std::mem::zeroed() };
    if unsafe { libc::fstat(fd, &mut info) } < 0 {
        return false;
    }
    info.st_mode & libc::S_IFMT == libc::S_IFCHR
}
