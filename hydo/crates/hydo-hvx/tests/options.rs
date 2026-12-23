//! The engine's switches from the environment (Milestone 140: the host-call port is on by
//! default and `HYDO_HVX_HOSTCALL=0` turns it off; Milestone 525, tentative number: in-place
//! reuse is on by default too, and `HYDO_HVX_REUSE=0` turns it off).
#![cfg(target_os = "linux")]

use hydo_hvx::engine::Options;

fn opts(env: &[(&str, &str)]) -> Options {
    Options::from_env(&hydo_config::Env::from_pairs(env.iter().copied()))
}

#[test]
fn the_host_call_port_is_on_by_default() {
    assert!(opts(&[]).hostcall);
    assert!(opts(&[("HYDO_HVX_HOSTCALL", "1")]).hostcall);
    assert!(!opts(&[("HYDO_HVX_HOSTCALL", "0")]).hostcall);
}

#[test]
fn reuse_is_on_by_default() {
    assert!(opts(&[]).reuse);
    assert!(opts(&[("HYDO_HVX_REUSE", "1")]).reuse);
    assert!(!opts(&[("HYDO_HVX_REUSE", "0")]).reuse);
    assert!(!opts(&[]).check_reset);
}

#[test]
fn sparse_disks_stay_opt_in() {
    // Milestone 451: HYDO_HVX_SPARSE asks for a sparse disk at any size
    assert!(!opts(&[]).sparse);
    assert!(!opts(&[("HYDO_HVX_SPARSE", "0")]).sparse);
    assert!(opts(&[("HYDO_HVX_SPARSE", "1")]).sparse);
}

#[test]
fn the_base_file_follows_the_variable_or_the_epoch() {
    // Milestone 527 (tentative number): unset, the image's epoch decides (`--disk-base`)
    assert_eq!(opts(&[]).disk_base, None);
    assert_eq!(opts(&[("HYDO_HVX_DISK_BASE", "0")]).disk_base, Some(false));
    assert_eq!(opts(&[("HYDO_HVX_DISK_BASE", "1")]).disk_base, Some(true));
}
