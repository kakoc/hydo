//! The engine's guest kernel and how an image finds it.
//!
//! An x86_64 image records the kernel its root and initramfs were made for (`/etc/hydo/image.json`,
//! M155: the hvx engine's `bzImage`, by sha256). This engine boots the same images with its own
//! build of that kernel: the same Linux release with hv/kvm/linux/hydo-kvm-guest.patch and the
//! configuration hv/kvm/linux/hydo-kvm.config (built by hv/kvm/linux/build-kernel.sh, pinned in
//! docs/BUILD-PINS.md). [`TWINS`] pairs each recorded kernel with its KVM build, so an image needs
//! no new record and keeps its bytes (and every fingerprint the other engines recorded for it);
//! the image's own initramfs is used as it is (its module loads fail on this kernel, which has
//! every driver built in, and its init goes on, as it was written to).
//!
//! hvx's kernel did not change at the fingerprint epoch 3, so the recorded sha256 does not tell
//! an image built at epoch 3 from one built before. Each build therefore names the epochs of the
//! images it boots: an image of epoch 2 or before boots `bzImage-kvm` (or `bzImage-kvm-smp`) and
//! keeps its fingerprints; an image of epoch 3 or later boots the build with cgroups,
//! `bzImage-kvm-cg` (or `bzImage-kvm-smp-cg`), on which a pause of threads runs (Milestone 234,
//! docs/design/guest-cgroups.md).
//!
//! An image whose manifest asks for a kernel variant (`guest.kernel: containers`, Milestone 256,
//! docs/design/k3s-in-guest.md) records it in `kernel_variant`, and boots the build of that
//! variant: `bzImage-kvm-containers` (or `bzImage-kvm-smp-containers`). The recorded kernel is
//! still hvx's, which has those options already.
//!
//! From the fingerprint epoch 7 (Milestone 376) an image boots the builds with `/proc/<pid>/io`
//! as well (`bzImage-kvm-io`, `bzImage-kvm-smp-io`, `bzImage-kvm-containers-io`,
//! `bzImage-kvm-smp-containers-io`; hv/kvm/linux/kernel-procio.nix). A record that says
//! `proc_io: false` (`guest.proc_io: false`) boots the builds of epoch 6. hvx's kernel has the
//! file already, so the recorded kernel stays hvx's.
//!
//! From the fingerprint epoch 10 (Milestone 510, tentative number,
//! `hydo_image::EpochDefaults::syn_cookies`) an image boots the builds with SYN cookies too
//! (`bzImage-kvm-io-sc` and the three others; `SYNCOOKIES=1` of hv/kvm/linux/build-kernel.sh), so
//! a listener with a backlog of 0, such as a RabbitMQ stream replica, gets its connections. An
//! image of the epochs 7 to 9 keeps booting the builds without them. hvx's kernel has them
//! already.
//!
//! From the fingerprint epoch 12 (Milestone 564, tentative number,
//! `hydo_image::EpochDefaults::kvm_clock_page`) an image boots the builds with the clock page
//! (`bzImage-kvm-io-sc-pv` and the three others; `CLOCKPAGE=1` of hv/kvm/linux/build-kernel.sh):
//! the guest reads the engine's clock from its memory and counts its system calls there when
//! the engine offers the page ([`crate::vmm`], "The clock page"). An image of the epochs 10 and
//! 11 keeps booting the builds without it.

/// A KVM build of a recorded kernel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Twin {
    /// the sha256 of the kernel an image records (hydo-image's x86_64 kernel)
    pub of: &'static str,
    /// the file name of the KVM build
    pub file: &'static str,
    /// its sha256 (docs/BUILD-PINS.md)
    pub sha256: &'static str,
    pub version: &'static str,
    /// the fingerprint epochs of the images it boots, from and to (both included)
    pub epochs: (u64, u64),
    /// the kernel variant an image's record names (`kernel_variant`), None for the images
    /// without one
    pub variant: Option<&'static str>,
    /// whether it has `/proc/<pid>/io` (Milestone 376): it boots the images for which
    /// `hydo_image::ImageRecord::proc_io` is true
    pub proc_io: bool,
    /// whether it has SYN cookies (Milestone 510, tentative number): it boots the images of the
    /// epochs for which `hydo_image::EpochDefaults::syn_cookies` is true
    pub syn_cookies: bool,
    /// whether it reads the clock from the engine's clock page (Milestone 564, tentative number):
    /// it boots the images of the epochs for which `hydo_image::EpochDefaults::kvm_clock_page` is
    /// true
    pub clock_page: bool,
}

impl Twin {
    /// The variables of `sh hv/kvm/linux/build-kernel.sh` that build it (docs/BUILD-PINS.md).
    pub fn build_vars(&self) -> String {
        let mut v = String::new();
        if self.variant == Some("containers") {
            v.push_str("CONTAINERS=1 ");
        } else if self.epochs.0 >= 3 && !self.proc_io {
            v.push_str("CGROUPS=1 ");
        }
        if self.proc_io {
            v.push_str("PROCIO=1 ");
        }
        if self.syn_cookies {
            v.push_str("SYNCOOKIES=1 ");
        }
        if self.clock_page {
            v.push_str("CLOCKPAGE=1 ");
        }
        if self.file.contains("-smp") {
            v.push_str("SMP=1 ");
        }
        v
    }
}

/// The KVM build of the x86_64 guest kernel (Linux 6.6.35) for images built at the fingerprint
/// epoch 2 and before.
pub const KERNEL: Twin = Twin {
    of: "0a9ede352483e1718a8583e35afa3e82791c8223e40c0a888d39b0530158e9d3",
    file: "bzImage-kvm",
    sha256: "d50fbc67261a2544404d7a5f3e7a79cabe3b0a2e1f455158ccc5369d878d6207",
    version: "6.6.35",
    epochs: (0, 2),
    variant: None,
    proc_io: false,
    syn_cookies: false,
    clock_page: false,
};

/// The SMP build of the same kernel, for several vCPUs (docs/design/kvm-vcpus.md):
/// hv/kvm/linux/kernel-smp.nix, `SMP=1 sh hv/kvm/linux/build-kernel.sh`.
pub const KERNEL_SMP: Twin = Twin {
    of: KERNEL.of,
    file: "bzImage-kvm-smp",
    sha256: "b40b2711a845dcf8622bf5230e0cb4d775b27ad2c297b16b0e5a8d631e23aac3",
    version: "6.6.35",
    epochs: (0, 2),
    variant: None,
    proc_io: false,
    syn_cookies: false,
    clock_page: false,
};

/// The KVM build with cgroups, for images built at the fingerprint epoch 3 and later
/// (hv/kvm/linux/kernel-cg.nix, `CGROUPS=1 sh hv/kvm/linux/build-kernel.sh`).
pub const KERNEL_CG: Twin = Twin {
    of: KERNEL.of,
    file: "bzImage-kvm-cg",
    sha256: "f0e2d441f334437fa4a5053645dd21057cba4843d890b7d9fda90f7be50da9bc",
    version: "6.6.35",
    epochs: (3, u64::MAX),
    variant: None,
    proc_io: false,
    syn_cookies: false,
    clock_page: false,
};

/// The SMP build with cgroups (`CGROUPS=1 SMP=1 sh hv/kvm/linux/build-kernel.sh`).
pub const KERNEL_SMP_CG: Twin = Twin {
    of: KERNEL.of,
    file: "bzImage-kvm-smp-cg",
    sha256: "f24a52e3f76c782b4bb559bb5d47d3e1acce8c8e862aa8201268abeccb8c1f01",
    version: "6.6.35",
    epochs: (3, u64::MAX),
    variant: None,
    proc_io: false,
    syn_cookies: false,
    clock_page: false,
};

/// The KVM build of the variant `containers` (Milestone 256): `bzImage-kvm-cg`'s list with the
/// options of hv/kvm/linux/hydo-kvm-containers.config (hv/kvm/linux/kernel-containers.nix,
/// `CONTAINERS=1 sh hv/kvm/linux/build-kernel.sh`).
pub const KERNEL_CONTAINERS: Twin = Twin {
    of: KERNEL.of,
    file: "bzImage-kvm-containers",
    sha256: "0c9c1c9531eda025e096c60530055a556a7f25754376c260b17482066808f4fe",
    version: "6.6.35",
    epochs: (3, u64::MAX),
    variant: Some("containers"),
    proc_io: false,
    syn_cookies: false,
    clock_page: false,
};

/// The SMP build of the variant `containers`, with the cpuset controller too
/// (`CONTAINERS=1 SMP=1 sh hv/kvm/linux/build-kernel.sh`).
pub const KERNEL_SMP_CONTAINERS: Twin = Twin {
    of: KERNEL.of,
    file: "bzImage-kvm-smp-containers",
    sha256: "6f85c1c5efc381afbbdf8845d44603258223e7dfdec9260ce5bf4956f271250c",
    version: "6.6.35",
    epochs: (3, u64::MAX),
    variant: Some("containers"),
    proc_io: false,
    syn_cookies: false,
    clock_page: false,
};

/// The KVM build with cgroups and `/proc/<pid>/io`, for images built at the fingerprint epochs 7
/// to 9 (Milestone 376): `bzImage-kvm-cg`'s list with hv/kvm/linux/hydo-kvm-procio.config
/// (hv/kvm/linux/kernel-procio.nix, `PROCIO=1 sh hv/kvm/linux/build-kernel.sh`).
pub const KERNEL_IO: Twin = Twin {
    of: KERNEL.of,
    file: "bzImage-kvm-io",
    sha256: "4aef551c1aed38206dbc2aaa9a1e08e2fc65b60e7eb88dfde004ad1c68bb4fb4",
    version: "6.6.35",
    epochs: (7, 9),
    variant: None,
    proc_io: true,
    syn_cookies: false,
    clock_page: false,
};

/// The SMP build with cgroups and `/proc/<pid>/io` (`PROCIO=1 SMP=1 sh
/// hv/kvm/linux/build-kernel.sh`).
pub const KERNEL_SMP_IO: Twin = Twin {
    of: KERNEL.of,
    file: "bzImage-kvm-smp-io",
    sha256: "e5b9cf4a5936e45a6211aa192b2f01593ab7a5fe52897419c3a6c5a0682168a5",
    version: "6.6.35",
    epochs: (7, 9),
    variant: None,
    proc_io: true,
    syn_cookies: false,
    clock_page: false,
};

/// The build of the variant `containers` with `/proc/<pid>/io` (`CONTAINERS=1 PROCIO=1 sh
/// hv/kvm/linux/build-kernel.sh`).
pub const KERNEL_CONTAINERS_IO: Twin = Twin {
    of: KERNEL.of,
    file: "bzImage-kvm-containers-io",
    sha256: "e61bdc8ec87166ba7f9618dc8ca961b23785c5026264275d3aff4555b72d7564",
    version: "6.6.35",
    epochs: (7, 9),
    variant: Some("containers"),
    proc_io: true,
    syn_cookies: false,
    clock_page: false,
};

/// The SMP build of the variant `containers` with `/proc/<pid>/io` (`CONTAINERS=1 PROCIO=1 SMP=1
/// sh hv/kvm/linux/build-kernel.sh`).
pub const KERNEL_SMP_CONTAINERS_IO: Twin = Twin {
    of: KERNEL.of,
    file: "bzImage-kvm-smp-containers-io",
    sha256: "51ea6c6e40c96519679ff1bac374f4bc2d02855545a1796e729ea541bebe0587",
    version: "6.6.35",
    epochs: (7, 9),
    variant: Some("containers"),
    proc_io: true,
    syn_cookies: false,
    clock_page: false,
};

/// The KVM build with cgroups, `/proc/<pid>/io` and SYN cookies, for images built at the
/// fingerprint epochs 10 and 11 (Milestone 510, tentative number): `bzImage-kvm-io`'s list with
/// hv/kvm/linux/hydo-kvm-syncookies.config (hv/kvm/linux/kernel-procio.nix with `syncookies =
/// true`, `PROCIO=1 SYNCOOKIES=1 sh hv/kvm/linux/build-kernel.sh`).
pub const KERNEL_IO_SC: Twin = Twin {
    of: KERNEL.of,
    file: "bzImage-kvm-io-sc",
    sha256: "46080b7a2ab39c08200134859d83ca0e4a18c49f9edbeb2312cc42b8693e3a8e",
    version: "6.6.35",
    epochs: (10, 11),
    variant: None,
    proc_io: true,
    syn_cookies: true,
    clock_page: false,
};

/// The SMP build with SYN cookies (`PROCIO=1 SYNCOOKIES=1 SMP=1 sh
/// hv/kvm/linux/build-kernel.sh`).
pub const KERNEL_SMP_IO_SC: Twin = Twin {
    of: KERNEL.of,
    file: "bzImage-kvm-smp-io-sc",
    sha256: "9cf6ef3eaafc8bd32383fd6fd2bd92dfd5b928e886071975746544b437d44126",
    version: "6.6.35",
    epochs: (10, 11),
    variant: None,
    proc_io: true,
    syn_cookies: true,
    clock_page: false,
};

/// The build of the variant `containers` with SYN cookies (`CONTAINERS=1 PROCIO=1 SYNCOOKIES=1 sh
/// hv/kvm/linux/build-kernel.sh`).
pub const KERNEL_CONTAINERS_IO_SC: Twin = Twin {
    of: KERNEL.of,
    file: "bzImage-kvm-containers-io-sc",
    sha256: "24aeef6e712bb513455ec05fe58d6e0e446cb59c72d5e2c59cbb883c5b1c3145",
    version: "6.6.35",
    epochs: (10, 11),
    variant: Some("containers"),
    proc_io: true,
    syn_cookies: true,
    clock_page: false,
};

/// The SMP build of the variant `containers` with SYN cookies (`CONTAINERS=1 PROCIO=1
/// SYNCOOKIES=1 SMP=1 sh hv/kvm/linux/build-kernel.sh`).
pub const KERNEL_SMP_CONTAINERS_IO_SC: Twin = Twin {
    of: KERNEL.of,
    file: "bzImage-kvm-smp-containers-io-sc",
    sha256: "17d452c9bf0c209aeb8fd514e14ce56353045bfe7c54aff6326d5bb61703f67c",
    version: "6.6.35",
    epochs: (10, 11),
    variant: Some("containers"),
    proc_io: true,
    syn_cookies: true,
    clock_page: false,
};

/// The KVM build with cgroups, `/proc/<pid>/io`, SYN cookies and the clock page, for images
/// built at the fingerprint epoch 12 and later (Milestone 564, tentative number):
/// `bzImage-kvm-io-sc`'s sources with hv/kvm/linux/hydo-kvm-clockpage.patch
/// (hv/kvm/linux/kernel-procio.nix with `clockpage = true`, `PROCIO=1 SYNCOOKIES=1 CLOCKPAGE=1 sh
/// hv/kvm/linux/build-kernel.sh`).
pub const KERNEL_IO_SC_PV: Twin = Twin {
    of: KERNEL.of,
    file: "bzImage-kvm-io-sc-pv",
    sha256: "e9b9cb9d95f29cb843f4f534bf4f5290dfa346fb7fe8af962501673fea703827",
    version: "6.6.35",
    epochs: (12, u64::MAX),
    variant: None,
    proc_io: true,
    syn_cookies: true,
    clock_page: true,
};

/// The SMP build with the clock page (`PROCIO=1 SYNCOOKIES=1 CLOCKPAGE=1 SMP=1 sh
/// hv/kvm/linux/build-kernel.sh`). The engine offers the page to one vCPU only, so this build
/// reads the clock's port as `bzImage-kvm-smp-io-sc` does.
pub const KERNEL_SMP_IO_SC_PV: Twin = Twin {
    of: KERNEL.of,
    file: "bzImage-kvm-smp-io-sc-pv",
    sha256: "1ed62b1177ef15add6556b0a5ab230a34dbdb3eab36a2ab4547f6736974cd57c",
    version: "6.6.35",
    epochs: (12, u64::MAX),
    variant: None,
    proc_io: true,
    syn_cookies: true,
    clock_page: true,
};

/// The build of the variant `containers` with the clock page (`CONTAINERS=1 PROCIO=1
/// SYNCOOKIES=1 CLOCKPAGE=1 sh hv/kvm/linux/build-kernel.sh`).
pub const KERNEL_CONTAINERS_IO_SC_PV: Twin = Twin {
    of: KERNEL.of,
    file: "bzImage-kvm-containers-io-sc-pv",
    sha256: "fd2673261b682a8e27f47ddc18be582776019c456f6b9eb51b4faad5f5b648e2",
    version: "6.6.35",
    epochs: (12, u64::MAX),
    variant: Some("containers"),
    proc_io: true,
    syn_cookies: true,
    clock_page: true,
};

/// The SMP build of the variant `containers` with the clock page (`CONTAINERS=1 PROCIO=1
/// SYNCOOKIES=1 CLOCKPAGE=1 SMP=1 sh hv/kvm/linux/build-kernel.sh`).
pub const KERNEL_SMP_CONTAINERS_IO_SC_PV: Twin = Twin {
    of: KERNEL.of,
    file: "bzImage-kvm-smp-containers-io-sc-pv",
    sha256: "196d7625ab031cd8010efcf38916916c36681cd9e2a546ab13248b93483c76df",
    version: "6.6.35",
    epochs: (12, u64::MAX),
    variant: Some("containers"),
    proc_io: true,
    syn_cookies: true,
    clock_page: true,
};

/// The one-vCPU builds this engine knows.
pub const TWINS: [Twin; 9] = [
    KERNEL,
    KERNEL_CG,
    KERNEL_CONTAINERS,
    KERNEL_IO,
    KERNEL_CONTAINERS_IO,
    KERNEL_IO_SC,
    KERNEL_CONTAINERS_IO_SC,
    KERNEL_IO_SC_PV,
    KERNEL_CONTAINERS_IO_SC_PV,
];

/// The SMP builds, as [`TWINS`].
pub const SMP_TWINS: [Twin; 9] = [
    KERNEL_SMP,
    KERNEL_SMP_CG,
    KERNEL_SMP_CONTAINERS,
    KERNEL_SMP_IO,
    KERNEL_SMP_CONTAINERS_IO,
    KERNEL_SMP_IO_SC,
    KERNEL_SMP_CONTAINERS_IO_SC,
    KERNEL_SMP_IO_SC_PV,
    KERNEL_SMP_CONTAINERS_IO_SC_PV,
];

/// The one-vCPU build that boots the images this hydo builds by default (the fingerprint epoch
/// [`hydo_image::EPOCH`], no variant, no `guest.proc_io: false`).
pub const CURRENT: Twin = KERNEL_IO_SC_PV;

/// The SMP build of [`CURRENT`].
pub const CURRENT_SMP: Twin = KERNEL_SMP_IO_SC_PV;

fn pick(list: &[Twin], of: &str, epoch: u64, variant: Option<&str>, io: bool) -> Option<Twin> {
    // the builds with SYN cookies boot the images of the epochs that take them, and only those
    // with /proc/<pid>/io (an image with guest.proc_io: false keeps the builds of epoch 6)
    let sc = io && hydo_image::defaults(epoch, "x86_64").syn_cookies;
    // the builds with the clock page boot the images of the epochs that take it (Milestone 564)
    let pv = sc && hydo_image::defaults(epoch, "x86_64").kvm_clock_page;
    list.iter().copied().find(|t| {
        t.of == of
            && (t.epochs.0..=t.epochs.1).contains(&epoch)
            && t.variant == variant
            && t.proc_io == io
            && t.syn_cookies == sc
            && t.clock_page == pv
    })
}

/// The one-vCPU KVM build of the kernel with sha256 `of` for an image built at `epoch` without a
/// kernel variant and without `guest.proc_io: false`.
pub fn twin_of(of: &str, epoch: u64) -> Option<Twin> {
    pick(
        &TWINS,
        of,
        epoch,
        None,
        hydo_image::defaults(epoch, "x86_64").proc_io,
    )
}

/// The KVM build of the kernel with sha256 `of` for an image built at `epoch` with the kernel
/// variant `variant` (the record's `kernel_variant`) on a machine of `vcpus` vCPUs: the UP build
/// for one, the SMP build for more. `proc_io` is the record's
/// (`hydo_image::ImageRecord::proc_io`): the builds with `/proc/<pid>/io`, which exist from the
/// fingerprint epoch 7 only.
pub fn twin_for(
    of: &str,
    vcpus: u32,
    epoch: u64,
    variant: Option<&str>,
    proc_io: bool,
) -> Option<Twin> {
    if vcpus > 1 {
        pick(&SMP_TWINS, of, epoch, variant, proc_io)
    } else {
        pick(&TWINS, of, epoch, variant, proc_io)
    }
}

/// Every KVM build this engine knows: the one-vCPU builds, then the SMP builds.
pub fn all() -> impl Iterator<Item = Twin> {
    TWINS.into_iter().chain(SMP_TWINS)
}
