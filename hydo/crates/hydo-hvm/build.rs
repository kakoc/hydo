//! The macOS SDK version written into the `hydo-hvm` program (Milestone 549, tentative number).
//!
//! Hypervisor.framework changes what the guest sees by the SDK version in the program's
//! `LC_BUILD_VERSION`, which the linker takes from the Xcode of the build machine: a GitHub
//! runner's Xcode with SDK 15.5 and this project's Mac with SDK 26.5 gave other fingerprints for
//! the same code (open item 310). The engine sets the guest-visible fields that are known to
//! differ (`hv::SDK_GATED_FIELDS`). This script also writes one fixed SDK version into the
//! program, so any other behaviour that a later macOS keys on the SDK stays the same for every
//! build. Change [`SDK`] only with a new fingerprint epoch.
//!
//! The library has no link step of its own; `hydo` in-process (`HYDO_HVM=inproc`) relies on
//! `hv::SDK_GATED_FIELDS` alone.

/// The SDK version that the program claims: the version of the 0.15.0 release's build.
const SDK: &str = "26.5";

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=MACOSX_DEPLOYMENT_TARGET");
    println!("cargo:rustc-env=HYDO_HVM_SDK={SDK}");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    // rustc's own default for aarch64-apple-darwin, unless the build sets another
    let min = std::env::var("MACOSX_DEPLOYMENT_TARGET")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "11.0".to_string());
    // the last -platform_version on the linker's command line wins
    println!("cargo:rustc-link-arg-bins=-Wl,-platform_version,macos,{min},{SDK}");
}
