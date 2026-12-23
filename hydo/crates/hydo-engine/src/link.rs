//! The host's end of one engine's conversation (M142): it sends [`HostMsg`] values (requests,
//! and commands at a stop) and receives [`EngineMsg`] values.
//!
//! Two links exist:
//!
//! - [`ChanLink`]: the hvx engine running on a thread of this process ([`crate::inproc`]); the
//!   values travel over channels as they are (`hydo_hvx::port::ChanPort` is the engine's end);
//! - [`TextLink`]: an engine program (the Mac's `hydo-hvm`, or `hydo-hvx` under `hvx-run sudo`); each
//!   value is its line ([`HostMsg::line`], [`EngineMsg::parse`]) on the program's stdin and stdout.
//!
//! Everything above a link (the worker, the lock-step client, the controller, the explorer) sees
//! the same values either way.

use crate::protocol::{EngineMsg, HostMsg};
use crate::EngineError;
use hydo_engine_proto::HostCmd;
use std::io::{BufRead, Write};
use std::sync::mpsc::{Receiver, Sender};

/// One engine conversation, as values.
pub trait Link: Send {
    /// Send a request or a command.
    fn send(&mut self, m: HostMsg) -> Result<(), EngineError>;
    /// The engine's next report. `Err(Protocol("the engine exited"))` when it has ended.
    fn recv(&mut self) -> Result<EngineMsg, EngineError>;
    /// The line of the last report as the engine printed it (with its newline), when the engine
    /// is a program; None in this process.
    fn last_text(&self) -> Option<&str> {
        None
    }
}

/// Milestone 420: block SIGPIPE in the calling thread, once. The `hydo` command restores the
/// signal's default action (so that `hydo report | head` ends quietly), and then a write to an
/// engine program that has ended killed the whole exploration with exit status 141 (Kafka's
/// explorations, after a run that the host's lack of memory ended). Blocked in the thread that
/// writes, the write fails with `EPIPE` instead, and the worker restarts its engine. A child
/// process does not inherit the mask: the standard library resets it at every spawn.
pub fn quiet_sigpipe() {
    #[cfg(unix)]
    {
        use std::cell::Cell;
        thread_local!(static DONE: Cell<bool> = const { Cell::new(false) });
        DONE.with(|d| {
            if d.replace(true) {
                return;
            }
            // SAFETY: a signal set on the stack, changed only through libc's functions, and
            // this thread's own mask
            unsafe {
                let mut set: libc::sigset_t = std::mem::zeroed();
                libc::sigemptyset(&mut set);
                libc::sigaddset(&mut set, libc::SIGPIPE);
                libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());
            }
        });
    }
}

/// Milestone 449: a write to the pipe `fd` after its reader has ended fails with `EPIPE` and sends
/// no SIGPIPE. macOS sends a pipe's SIGPIPE to the process, not to the thread that wrote, so the
/// thread mask of [`quiet_sigpipe`] does not stop it there (open item 224). Campaign O's
/// exploration of Wiki.js on the Mac ended with exit status 141 when a person stopped an engine
/// as `engines.txt` says. `F_SETNOSIGPIPE` keeps the signal from the pipe itself. Linux has no
/// such flag, and the thread mask does the work there.
pub fn no_sigpipe(fd: &impl std::os::fd::AsRawFd) {
    #[cfg(target_os = "macos")]
    // SAFETY: a flag of an open descriptor that the caller owns
    unsafe {
        libc::fcntl(fd.as_raw_fd(), libc::F_SETNOSIGPIPE, 1);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = fd;
}

/// The text form over a program's stdin (`w`) and stdout (`r`).
pub struct TextLink<R, W> {
    r: R,
    w: W,
    raw: String,
}

impl<R: BufRead, W: Write> TextLink<R, W> {
    pub fn new(r: R, w: W) -> TextLink<R, W> {
        TextLink {
            r,
            w,
            raw: String::new(),
        }
    }

    /// The writer (what the host sent, for tests over memory).
    pub fn writer(&self) -> &W {
        &self.w
    }

    /// Write one raw line (a transcript replay; normal callers send values).
    pub fn send_line(&mut self, line: &str) -> Result<(), EngineError> {
        quiet_sigpipe();
        let r = (|| -> std::io::Result<()> {
            self.w.write_all(line.as_bytes())?;
            self.w.write_all(b"\n")?;
            self.w.flush()
        })();
        if r.is_err() {
            // an engine that a stop ended is no failure of the run (Milestone 367)
            crate::children::park_if_stopping();
        }
        Ok(r?)
    }
}

impl<R: BufRead + Send, W: Write + Send> Link for TextLink<R, W> {
    fn send(&mut self, m: HostMsg) -> Result<(), EngineError> {
        self.send_line(&m.line())
    }

    fn recv(&mut self) -> Result<EngineMsg, EngineError> {
        let mut buf = Vec::new();
        let n = self.r.read_until(b'\n', &mut buf);
        if !matches!(n, Ok(k) if k > 0) {
            // an engine that a stop ended is no failure of the run (Milestone 367)
            crate::children::park_if_stopping();
        }
        if n? == 0 {
            return Err(EngineError::Protocol("the engine exited".into()));
        }
        self.raw = String::from_utf8_lossy(&buf).into_owned();
        Ok(EngineMsg::parse(&self.raw))
    }

    fn last_text(&self) -> Option<&str> {
        Some(&self.raw)
    }
}

/// The values themselves, over channels to an engine thread of this process.
pub struct ChanLink {
    tx: Sender<HostMsg>,
    rx: Receiver<EngineMsg>,
    /// Milestone 534 (tentative number): the last message sent lets the guest run (a `CONT`, or
    /// a request that starts a run), so the next report comes after the guest's own work.
    running: bool,
}

impl ChanLink {
    pub fn new(tx: Sender<HostMsg>, rx: Receiver<EngineMsg>) -> ChanLink {
        ChanLink {
            tx,
            rx,
            running: false,
        }
    }
}

/// Milestone 534 (tentative number): whether the engine's answer to `m` comes only after the
/// guest ran: a `CONT`, or a request that starts or resumes a run.
pub fn lets_the_guest_run(m: &HostMsg) -> bool {
    matches!(m, HostMsg::Request(_) | HostMsg::Cmd(HostCmd::Cont))
}

impl Link for ChanLink {
    fn send(&mut self, m: HostMsg) -> Result<(), EngineError> {
        self.running = lets_the_guest_run(&m);
        self.tx
            .send(m)
            .map_err(|_| EngineError::Protocol("the engine exited".into()))
    }

    fn recv(&mut self) -> Result<EngineMsg, EngineError> {
        // Milestone 472 (tentative number): the engine's answer to a command usually comes
        // within microseconds; a sleeping thread's wake-up costs more in a virtual machine.
        // Milestone 534 (tentative number): after a CONT or a run's request the next report
        // comes after the guest's own work, usually milliseconds later, so the thread sleeps at
        // once. A spin there took a CPU from the other workers' engines: on a runner whose 4
        // threads ran 4 workers it was 3 % to 8 % of all the CPU's time.
        let spin = if self.running {
            std::time::Duration::ZERO
        } else {
            hydo_hvx::port::chan_spin()
        };
        let got = hydo_hvx::port::recv_soon(&self.rx, spin)
            .map_err(|_| EngineError::Protocol("the engine exited".into()));
        // an event line comes before its stop: the stop follows at once
        self.running = false;
        got
    }
}

// Linux only: macOS sends a pipe's SIGPIPE to the process, not to the writing thread (open
// item 224)
#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::os::fd::FromRawFd;

    /// Milestone 420: a line sent to an engine program that has ended is an error of the send,
    /// with SIGPIPE's default action in force as the `hydo` command has it (before, the signal
    /// ended the process with exit status 141). On macOS another thread of the test program took
    /// the signal, and the program ended (the full CI tier of 0.11.0).
    #[test]
    fn a_send_to_an_ended_engine_fails_without_sigpipe() {
        let r = std::thread::spawn(|| {
            let mut fds = [0 as libc::c_int; 2];
            // SAFETY: a new pipe; the read end is closed at once, the write end owned by a File
            let w = unsafe {
                assert_eq!(libc::pipe(fds.as_mut_ptr()), 0);
                libc::close(fds[0]);
                libc::signal(libc::SIGPIPE, libc::SIG_DFL);
                std::fs::File::from_raw_fd(fds[1])
            };
            let mut l = TextLink::new(std::io::BufReader::new(std::io::empty()), w);
            let r = l.send_line("QUIT");
            // SAFETY: the test harness's own action again
            unsafe {
                libc::signal(libc::SIGPIPE, libc::SIG_IGN);
            }
            r.is_err()
        })
        .join()
        .unwrap();
        assert!(r);
    }
}

#[cfg(test)]
mod spin_tests {
    use super::*;
    use hydo_engine_proto::Request;
    use std::sync::mpsc::channel;

    /// Milestone 534 (tentative number): only a CONT and a run's request let the guest run, so
    /// only after them does the host's receive sleep at once; a receive gives the same values
    /// in the same order either way.
    #[test]
    fn the_host_sleeps_at_once_only_while_the_guest_runs() {
        assert!(lets_the_guest_run(&HostMsg::Cmd(HostCmd::Cont)));
        assert!(lets_the_guest_run(&HostMsg::Request(Request::Quit)));
        assert!(!lets_the_guest_run(&HostMsg::Cmd(HostCmd::Quiet)));
        assert!(!lets_the_guest_run(&HostMsg::Cmd(HostCmd::Dump(
            "/x".into()
        ))));
        let (htx, hrx) = channel::<HostMsg>();
        let (etx, erx) = channel::<EngineMsg>();
        let mut l = ChanLink::new(htx, erx);
        let engine = std::thread::spawn(move || {
            let mut n = 0;
            while let Ok(m) = hrx.recv() {
                std::thread::sleep(std::time::Duration::from_millis(1));
                etx.send(EngineMsg::parse(&format!("ERR {n} {}", m.line())))
                    .unwrap();
                n += 1;
            }
        });
        for (i, m) in [
            HostMsg::Cmd(HostCmd::Cont),
            HostMsg::Cmd(HostCmd::Quiet),
            HostMsg::Cmd(HostCmd::Cont),
        ]
        .into_iter()
        .enumerate()
        {
            let line = m.line();
            l.send(m).unwrap();
            assert!(!l.running || line == "CONT");
            let got = l.recv().unwrap();
            assert_eq!(got.line(), format!("ERR {i} {line}"));
            assert!(!l.running);
        }
        drop(l);
        engine.join().unwrap();
    }
}
