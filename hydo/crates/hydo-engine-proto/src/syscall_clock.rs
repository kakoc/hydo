//! The system-call clock's settings, shared by the KVM and Mac engines (Milestones 498 and 507,
//! tentative numbers; docs/design/exit-free-loops.md, "The system-call clock").
//!
//! A system call is no VM exit, so a guest thread that loops through system calls that neither
//! block nor read the clock gets no timer interrupt: the engines' clocks move only at exits. Each
//! engine stops the vCPU at the guest kernel's system-call entry without an exit and counts the
//! calls. In a stretch without an exit, the `k`-th call is a clock event: one exit that moves the
//! clock by `steps` steps. The count is 0 at every exit, so it is in no snapshot and no
//! fingerprint. This module has the numbers and the variable's reading; each engine has its own
//! breakpoint (`hydo_kvm::syscalls`, `hydo_hvm::syscalls`).

/// The number of system calls in a stretch without an exit that makes one clock event, by
/// default.
pub const DEFAULT_K: u64 = 64;

/// The steps of the clock that one event moves, by default: an eighth of an exit's step per
/// system call, about 312 ns at the KVM engine's default step of 2,500 ns, near what a system
/// call takes on a real CPU. A clock that ran faster would make a program's timeouts expire
/// after less of its work than on a real machine.
pub const DEFAULT_STEPS: u64 = 8;

/// The variable's value other than `0`: `k` (the event moves the clock by `k` steps),
/// `k:steps`, or anything else for the defaults.
pub fn parse(v: &str) -> (u64, u64) {
    let mut it = v.trim().splitn(2, ':');
    let k = it
        .next()
        .and_then(|w| w.trim().parse::<u64>().ok())
        .filter(|&k| k > 0);
    let s = it
        .next()
        .and_then(|w| w.trim().parse::<u64>().ok())
        .filter(|&s| s > 0);
    match (k, s) {
        (Some(k), Some(s)) => (k, s),
        (Some(k), None) => (k, k),
        _ => (DEFAULT_K, DEFAULT_STEPS),
    }
}

/// The clock of a run: the variable when it is set (`0` off), else the image's epoch's default
/// (`on`). Some((k, steps)) when it is on.
pub fn choose(var: Option<&str>, on: bool) -> Option<(u64, u64)> {
    match var.map(str::trim) {
        None => on.then_some((DEFAULT_K, DEFAULT_STEPS)),
        Some("0") => None,
        Some(v) => Some(parse(v)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_variable_s_values() {
        assert_eq!(parse("16"), (16, 16));
        assert_eq!(parse("16:2"), (16, 2));
        assert_eq!(parse(" 64 : 8 "), (64, 8));
        assert_eq!(parse("on"), (DEFAULT_K, DEFAULT_STEPS));
        assert_eq!(parse("8:0"), (8, 8));
    }

    #[test]
    fn the_variable_or_the_epoch() {
        assert_eq!(choose(None, false), None);
        assert_eq!(choose(None, true), Some((64, 8)));
        assert_eq!(choose(Some("0"), true), None);
        assert_eq!(choose(Some("16:2"), false), Some((16, 2)));
        assert_eq!(choose(Some("on"), false), Some((64, 8)));
    }
}
