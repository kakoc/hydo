//! The engine's end of its conversation with the host (M142): typed requests and commands in,
//! typed reports ([`EngineMsg`]) out.
//!
//! - [`ChanPort`]: hydo-engine runs this engine on a thread of its own process and talks to it
//!   with the values themselves, over channels (`hydo_engine::ChanLink` is the other end);
//! - [`crate::text::TextPort`]: the program `hydo-hvx` reads the host's lines on stdin and prints
//!   each report's line on stdout (the protocol of the deleted C engine, which it reads with the
//!   C engine's own leniency).

use hydo_engine_proto::{escape, EngineMsg, HostCmd, HostMsg, Request};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvError, Sender, TryRecvError};
use std::time::{Duration, Instant};

/// The default of `HYDO_CHAN_SPIN_US` (Milestone 472, tentative number).
pub const CHAN_SPIN_US: u64 = 200;

static SPIN_US: AtomicU64 = AtomicU64::new(CHAN_SPIN_US);

/// Set `HYDO_CHAN_SPIN_US` for this process (`hydo_config::run::Control::chan_spin_us`, read by
/// the program's `main`); unset, [`CHAN_SPIN_US`].
pub fn set_chan_spin(us: Option<u64>) {
    SPIN_US.store(us.unwrap_or(CHAN_SPIN_US), Ordering::Relaxed);
}

/// How long a receive on the channels between an engine in this process and its host looks for
/// the next value before the thread sleeps ([`set_chan_spin`]; zero: it sleeps at once).
pub fn chan_spin() -> Duration {
    Duration::from_micros(SPIN_US.load(Ordering::Relaxed))
}

/// A receive that first looks for the value for up to `spin` and only then sleeps (Milestone
/// 472, tentative number). At a lock-step stop the engine and the host each wait for the other's
/// answer, which usually comes within microseconds. A thread that sleeps must be woken, and in a
/// virtual machine (a CI runner, a cloud machine) a wake-up costs tens of microseconds. The value
/// and the order are those of [`Receiver::recv`]: only the wait differs.
pub fn recv_soon<T>(rx: &Receiver<T>, spin: Duration) -> Result<T, RecvError> {
    if !spin.is_zero() {
        let t0 = Instant::now();
        loop {
            match rx.try_recv() {
                Ok(v) => return Ok(v),
                Err(TryRecvError::Disconnected) => return Err(RecvError),
                Err(TryRecvError::Empty) => {}
            }
            if t0.elapsed() >= spin {
                break;
            }
            for _ in 0..64 {
                std::hint::spin_loop();
            }
        }
    }
    rx.recv()
}

/// What the engine reads between runs.
#[derive(Debug)]
pub enum Req {
    Request(Request),
    /// A request it cannot read (answered `RESULT ? ... verdict=ERROR bad request`): one that is
    /// not CTL, RESUME or QUIT (RUN and BRANCH were deleted in M145), or one of those it cannot
    /// read.
    BadRun,
    /// No more requests (QUIT, or the host closed its end).
    End,
}

/// What the engine reads at a stop.
#[derive(Debug)]
pub enum Cmd {
    Host(HostCmd),
    /// A command it cannot read, refused with this reason (`ERR <reason>`).
    Bad(String),
    /// The host closed its end.
    Closed,
}

/// The engine's end of the conversation.
pub trait Port: Send {
    fn emit(&mut self, m: EngineMsg);
    fn request(&mut self) -> Req;
    fn command(&mut self) -> Cmd;
}

/// Values over channels.
pub struct ChanPort {
    rx: Receiver<HostMsg>,
    tx: Sender<EngineMsg>,
}

impl ChanPort {
    pub fn new(rx: Receiver<HostMsg>, tx: Sender<EngineMsg>) -> ChanPort {
        ChanPort { rx, tx }
    }
}

impl Port for ChanPort {
    fn emit(&mut self, m: EngineMsg) {
        // the host may have gone; the engine finishes its run as it would after a closed pipe
        let _ = self.tx.send(m);
    }

    fn request(&mut self) -> Req {
        match self.rx.recv() {
            Ok(HostMsg::Request(Request::Quit)) | Err(_) => Req::End,
            Ok(HostMsg::Request(r)) => Req::Request(r),
            // a command between runs: the text engine reads it as a RUN it cannot read
            Ok(HostMsg::Cmd(_)) => Req::BadRun,
        }
    }

    fn command(&mut self) -> Cmd {
        match recv_soon(&self.rx, chan_spin()) {
            Ok(HostMsg::Cmd(c)) => Cmd::Host(c),
            // a request at a stop: the text engine answers it as an unknown command
            Ok(HostMsg::Request(r)) => {
                Cmd::Bad(format!("unknown command {}", escape(r.line().as_bytes())))
            }
            Err(_) => Cmd::Closed,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    #[test]
    fn a_receive_that_spins_gives_what_recv_gives() {
        for spin in [
            Duration::ZERO,
            Duration::from_micros(200),
            Duration::from_secs(5),
        ] {
            let (tx, rx) = channel::<u32>();
            let t = std::thread::spawn(move || {
                for i in 0..1000 {
                    tx.send(i).unwrap();
                    if i % 100 == 0 {
                        std::thread::sleep(Duration::from_millis(2));
                    }
                }
            });
            let got: Vec<u32> = (0..1000).map(|_| recv_soon(&rx, spin).unwrap()).collect();
            assert_eq!(got, (0..1000).collect::<Vec<_>>());
            t.join().unwrap();
            // the sender is gone: an error, whether the receive spins or sleeps
            assert!(recv_soon(&rx, spin).is_err());
        }
    }
}
