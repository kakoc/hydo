#![doc = include_str!("../README.md")]
//!
//! ## Notes for hydo's developers
//!
//! hydo-hvm: the Mac run engine in Rust (M143). It is `hv/hvm/hvm.c` (the deterministic arm64 VMM
//! on Hypervisor.framework: the exit-count clock, the GICv2, the UART, PSCI, the interrupt
//! delivery rule, tick jitter and forced preemption points), `hv/hvm/virtio*.c` (the block and
//! network devices with hvx's seeded faults), `hv/hvm/spin_observer.c` (exit-free spin loops,
//! the rewind mode) and `hv/hvm/explore/serve.c` (the explorer engine `hvmx`: the controlled boot
//! of agent images with the host's S0/S1, CTL, RESUME, the lock-step protocol, DISKOFF/CUT, the
//! power cut's recovery boot) ported function by function, with the same command line, protocol,
//! output lines and fingerprints. The shell-init images' modes (plain `serve`/`one`, `--control
//! one`, RUN) were deleted in Milestone 145, and the C engine itself in Milestone 147 (its files
//! are in git: `git show 145c456:hv/hvm/hvm.c`; `tests/c_layout.rs` keeps the C's recorded struct
//! layouts and constants). The notes of the C files' headers are in [`vmm`], [`spin`],
//! [`virtio`] and [`serve`]; the hardware probes and the boot write-ups are hv/hvm/PROBE.md,
//! BOOT.md and VIRTIO.md.
//!
//! Two ways to use it:
//!
//! - the program `hydo-hvm` (the default engine on the Mac): hvmx's command line
//!   (`hydo-hvm [--ram-mib N] --control boot serve|one <Image> <initramfs> <outdir>
//!   ["<schedule>"]`), plus hvm's (`hydo-hvm hvm run|print|branch <Image> <initrd> <markers>`);
//!   it must be signed with the hypervisor entitlement (`hv/hvm/hv.entitlements`);
//! - in-process: [`serve::main_with`] runs the engine over any streams, with its environment
//!   from a lookup function; Hypervisor.framework allows one VM per process, so one engine at a
//!   time per process, and the process itself must carry the entitlement.
//!
//! The core is callable through Rust types ([`vmm::Vmm`]: boot, run, snapshot, restore,
//! fingerprints; [`serve::Engine`]: one schedule, a lock-step stop); the text protocol is the
//! adapter in [`serve`].
//!
//! `unsafe` is confined to [`hv`] (the framework's functions), [`mem`] (page mappings) and
//! [`disk`] (the disk image's read-only mapping). The
//! engine runs on Apple Silicon only; elsewhere the pure parts (the device tree, the devices,
//! the machine state's layout, the hashes) build and are tested.

// the port keeps the C loops' shape (indices shared by several arrays)
#![allow(clippy::needless_range_loop)]

/// The clock page and the console's strings (Milestone 574, tentative number).
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub mod clockpage;
pub mod disk;
/// The stop's state for `hydo inspect stacks` (`DUMP`, Milestone 418).
pub mod dump;
pub mod fdt;
pub mod fnv;
pub mod layout;
pub mod machine;
/// The guest RAM's tree hash (Milestone 294), in hydo-hvx since Milestone 470 (tentative number),
/// whose hvx engine hashes with it too.
pub use hydo_hvx::ramtree;
pub mod virtio;

/// Function contracts: breakpoints and reads (Milestone 241).
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub mod contracts;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub mod hv;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub mod hvm_main;
/// The loop clock (Milestone 514, tentative number).
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub mod loops;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub mod mem;
/// Error paths: one-shot breakpoint instructions (Milestone 306).
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub mod paths;
/// Where the engine's host time goes (`HYDO_HVM_PHASES`, Milestone 572, tentative number).
pub mod phases;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub mod serve;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub mod spin;
/// The system-call clock (Milestone 507, tentative number).
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub mod syscalls;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub mod vmm;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub mod written;

/// True when this build can run guests (Apple Silicon macOS).
pub const SUPPORTED: bool = cfg!(all(target_os = "macos", target_arch = "aarch64"));

use std::io::Write;
use std::sync::{Arc, Mutex};

/// Where diagnostics go (stderr in the program), shared by the engine's parts.
pub type Diag = Arc<Mutex<Box<dyn Write + Send>>>;

/// A diagnostic line.
pub fn say(d: &Diag, s: &str) {
    if let Ok(mut w) = d.lock() {
        let _ = writeln!(w, "{s}");
        let _ = w.flush();
    }
}

/// The end of the engine: the C engine's `exit(code)` after a message. Unwinds to
/// [`serve::main_with`] (or the hvm main), which writes `msg` and returns `code`, so an engine
/// thread never ends the process it runs in.
pub struct Fatal {
    pub code: i32,
    pub msg: String,
}

pub fn fatal(code: i32, msg: &str) -> ! {
    std::panic::resume_unwind(Box::new(Fatal {
        code,
        msg: msg.to_string(),
    }))
}

/// Run `f`, turning a [`fatal`] into its exit status (the message goes to `diag`).
pub fn catch_fatal(diag: &Diag, f: impl FnOnce() -> i32) -> i32 {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(rc) => rc,
        Err(p) => match p.downcast::<Fatal>() {
            Ok(f) => {
                if !f.msg.is_empty() {
                    say(diag, &f.msg);
                }
                f.code
            }
            Err(p) => std::panic::resume_unwind(p),
        },
    }
}
