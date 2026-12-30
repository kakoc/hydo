//! The guest kernels this hydo knows, the record an image gets for them, and how a run finds the
//! kernel an image names.
//!
//! The kernels are the releases' pinned files (`hydo/dist/linux/assets.sha256`: `guest/bzImage`
//! and `guest/initramfs-kafka.cpio.gz`; `hydo/dist/mac/assets.sha256`: `Image-explore`,
//! `Image-explore-netns`, since the fingerprint epoch 3 `Image-explore-cg` and
//! `Image-explore-netns-cg`, the variant `Image-explore-containers`, and since the fingerprint
//! epoch 7 `Image-explore-io`, `Image-explore-netns-io` and `Image-explore-containers-io`, and
//! for the fingerprint epoch 10 `Image-explore-io-sc`, `Image-explore-netns-io-sc` and
//! `Image-explore-containers-io-sc`, and for the fingerprint epoch 12 `Image-explore-io-sc-pv`,
//! `Image-explore-netns-io-sc-pv` and `Image-explore-containers-io-sc-pv`; docs/BUILD-PINS.md). `tests/kernels.rs` checks this table against those pin files and the
//! command lines against the engines'.
//!
//! An image records the kernel it was built for, so an image built at epoch 2 or before keeps
//! naming `Image-explore` or `Image-explore-netns` and keeps its fingerprints, and an image built
//! at epochs 3 to 6 keeps naming the kernels with cgroups (Milestone 234,
//! docs/design/guest-cgroups.md). [`record_for`] names the kernels with cgroups and
//! `/proc/<pid>/io` (Milestone 376); a manifest's `guest.proc_io: false` keeps the kernels of
//! epoch 6 ([`record_opts`]). From the fingerprint epoch 10 the kernels have SYN cookies too
//! (Milestone 510, tentative number, [`crate::EpochDefaults::syn_cookies`]), and on arm64 48 bits
//! of virtual address (Milestone 519, tentative number, [`crate::EpochDefaults::arm64_va48`]), so
//! an image built at the epochs 7 to 9 keeps naming the kernels without them. From the epoch 12
//! the arm64 kernels have the Mac engine's clock page (Milestone 574, tentative number,
//! [`crate::EpochDefaults::hvm_clock_page`]), so an image of the epochs 10 and 11 keeps naming the
//! kernels without it.
//!
//! A manifest may ask for a kernel variant with `guest.kernel` (Milestone 256,
//! docs/design/k3s-in-guest.md): [`CONTAINERS`], a kernel with what containers and Kubernetes
//! need. [`record_with`] names it in the record's `kernel_variant`, and on arm64 also as the
//! kernel's file. An image without the key gets the record it got before.
//!
//! A run looks the image's kernel up by sha256 ([`find`]): among the files with a known kernel
//! name (and the name the image records) in the directories the caller gives (a release's
//! `guest/`, a tree's `build/` or `hv/hvm/explore/out/`); then [`obtain`], which asks the
//! [`Source`] the program registered with [`set_source`] (the `hydo` command registers its
//! install cache, Milestone 162: the content store, then the release that shipped a file with
//! that sha256, fetched by its pinned archive; docs/design/install-cache.md); else the run is
//! refused with a message that names the kernel, the hydo that built the image and why the
//! source could not provide it.

use crate::{defaults, read_sidecar, FileRef, ImageRecord, Kernel, EPOCH};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// What a known file is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Kernel,
    Initrd,
}

/// One guest kernel (or initramfs) this hydo knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Known {
    pub arch: &'static str,
    pub role: Role,
    pub file: &'static str,
    pub sha256: &'static str,
    pub version: &'static str,
}

/// The x86_64 guest kernel (`hydo/dist/linux/assets.sha256` `guest/bzImage`).
pub const X86_KERNEL: Known = Known {
    arch: "x86_64",
    role: Role::Kernel,
    file: "bzImage",
    sha256: "0a9ede352483e1718a8583e35afa3e82791c8223e40c0a888d39b0530158e9d3",
    version: "6.6.35",
};

/// The x86_64 initramfs that mounts an image's root (`guest/initramfs-kafka.cpio.gz`).
pub const X86_INITRD: Known = Known {
    arch: "x86_64",
    role: Role::Initrd,
    file: "initramfs-kafka.cpio.gz",
    sha256: "d074d764c76ce11932d5ff445cd468de38fdca8dd0db02f85fde3817ff997230",
    version: "6.6.35",
};

/// The default arm64 guest kernel (`hydo/dist/mac/assets.sha256` `Image-explore`).
pub const ARM64_KERNEL: Known = Known {
    arch: "arm64",
    role: Role::Kernel,
    file: "Image-explore",
    sha256: "f80c565589f1fecf9ccd49d33cb0717c7a15d5cddf3bb3bec7f2dd2b335b51ac",
    version: "6.6.35",
};

/// The second arm64 guest kernel, for `network: bridge`, `addr:` and the freeze (M99).
pub const ARM64_NETNS_KERNEL: Known = Known {
    arch: "arm64",
    role: Role::Kernel,
    file: "Image-explore-netns",
    sha256: "806807e7be5f55dae342f796ccc6e20c35514b3684a8c0d4633901a8ac0aa609",
    version: "6.6.35",
};

/// The default arm64 guest kernel of images built at the fingerprint epoch 3 and later
/// (Milestone 234): `Image-explore`'s list with cgroups (`hv/hvm/explore/build-guest-cg.sh`
/// `NETNS=0`), so a pause of threads runs on the Mac engine.
pub const ARM64_KERNEL_CG: Known = Known {
    arch: "arm64",
    role: Role::Kernel,
    file: "Image-explore-cg",
    sha256: "84ea22e8ee85b59c91f07405ee0b48cc7758b1815c26b8174a447f708430b0f9",
    version: "6.6.35",
};

/// The second arm64 guest kernel with cgroups, from the fingerprint epoch 3 on
/// (`build-guest-cg.sh` `NETNS=1`).
pub const ARM64_NETNS_KERNEL_CG: Known = Known {
    arch: "arm64",
    role: Role::Kernel,
    file: "Image-explore-netns-cg",
    sha256: "603633696d91eea958a2a5818e4c54413a81befa78bc339b6d867b89113ef6a9",
    version: "6.6.35",
};

/// The arm64 guest kernel of the variant [`CONTAINERS`] (Milestone 256,
/// `hv/hvm/explore/build-guest-containers.sh`): `Image-explore-netns-cg`'s list with the options
/// of `hv/hvm/explore/hvm-containers.config`, so it serves `network: bridge` too.
pub const ARM64_KERNEL_CONTAINERS: Known = Known {
    arch: "arm64",
    role: Role::Kernel,
    file: "Image-explore-containers",
    sha256: "b6211b80d1faa0e4542b244d5f481998a38add8f24fe713938128f3e9728e86a",
    version: "6.6.35",
};

/// The default arm64 guest kernel of images built at the fingerprint epoch 7 and later
/// (Milestone 376): `Image-explore-cg`'s list with the lines of `hv/hvm/explore/hvm-procio.config`
/// (`build-guest-cg.sh` `NETNS=0 PROCIO=1`), so the guest has `/proc/<pid>/io`.
pub const ARM64_KERNEL_IO: Known = Known {
    arch: "arm64",
    role: Role::Kernel,
    file: "Image-explore-io",
    sha256: "21928f712ca3a575cc9c0e8595ac6927b3ae1f173ce5f0be17ba4c7d7330cfb7",
    version: "6.6.35",
};

/// The second arm64 guest kernel with `/proc/<pid>/io`, from the fingerprint epoch 7 on
/// (`build-guest-cg.sh` `NETNS=1 PROCIO=1`).
pub const ARM64_NETNS_KERNEL_IO: Known = Known {
    arch: "arm64",
    role: Role::Kernel,
    file: "Image-explore-netns-io",
    sha256: "40b1a3e28c53052f94bf80fcde21033b0316cf2b23204f36e29ff0431bc21794",
    version: "6.6.35",
};

/// The arm64 guest kernel of the variant [`CONTAINERS`] from the fingerprint epoch 7 on
/// (`build-guest-containers.sh` `PROCIO=1`): `Image-explore-containers`'s list with the lines of
/// `hv/hvm/explore/hvm-procio.config`.
pub const ARM64_KERNEL_CONTAINERS_IO: Known = Known {
    arch: "arm64",
    role: Role::Kernel,
    file: "Image-explore-containers-io",
    sha256: "81fb1b5c446c044a905ed6222e81094445c787b9d1311a29929703c0901bec8e",
    version: "6.6.35",
};

/// The default arm64 guest kernel of images built at the fingerprint epoch 10 and later
/// (Milestone 510, tentative number): `Image-explore-io`'s list with the line of
/// `hv/hvm/explore/hvm-syncookies.config` (`build-guest-cg.sh` `NETNS=0 PROCIO=1 SYNCOOKIES=1`),
/// so a listener with a backlog of 0 gets its connections through SYN cookies, and the line of
/// `hv/hvm/explore/hvm-va48.config` (Milestone 519, tentative number), so a program has 48 bits of
/// virtual address, as TCMalloc (MongoDB 8.0) needs.
pub const ARM64_KERNEL_IO_SC: Known = Known {
    arch: "arm64",
    role: Role::Kernel,
    file: "Image-explore-io-sc",
    sha256: "8670bdc58e17f512d9f51540beff91ca20e9101b77f9fe6240f160d52fb00f75",
    version: "6.6.35",
};

/// The second arm64 guest kernel with SYN cookies and 48 bits of virtual address, from the
/// fingerprint epoch 10 on (`build-guest-cg.sh` `NETNS=1 PROCIO=1 SYNCOOKIES=1`).
pub const ARM64_NETNS_KERNEL_IO_SC: Known = Known {
    arch: "arm64",
    role: Role::Kernel,
    file: "Image-explore-netns-io-sc",
    sha256: "7deaf0cb132ed9bb2d72663b153a477acdcb090474ffd757489d5c3ee446d27d",
    version: "6.6.35",
};

/// The arm64 guest kernel of the variant [`CONTAINERS`] from the fingerprint epoch 10 on, with SYN
/// cookies and 48 bits of virtual address (`build-guest-containers.sh` `PROCIO=1 SYNCOOKIES=1`).
pub const ARM64_KERNEL_CONTAINERS_IO_SC: Known = Known {
    arch: "arm64",
    role: Role::Kernel,
    file: "Image-explore-containers-io-sc",
    sha256: "7f22122b1f9fb9ff11b07665768fd6064f31769763205c85f8c529f0304454c2",
    version: "6.6.35",
};

/// The default arm64 guest kernel of images built at the fingerprint epoch 12 and later
/// (Milestone 574, tentative number): [`ARM64_KERNEL_IO_SC`]'s list with the line of
/// `hv/hvm/explore/hvm-clockpage.config` and the patch `hv/hvm/explore/apply-clockpage.py`
/// (`build-guest-cg.sh` `NETNS=0 PROCIO=1 SYNCOOKIES=1 CLOCKPAGE=1`): the guest reads the clock and
/// counts its system calls in a page the Mac engine keeps, and moves its console's strings and
/// typed input through the same page.
pub const ARM64_KERNEL_IO_SC_PV: Known = Known {
    arch: "arm64",
    role: Role::Kernel,
    file: "Image-explore-io-sc-pv",
    sha256: "3238282db42a192fad1d007239c80408a43b9f12b8ff3eb4ac39b13bbedb4f3d",
    version: "6.6.35",
};

/// The second arm64 guest kernel with the clock page, from the fingerprint epoch 12 on
/// (`build-guest-cg.sh` `NETNS=1 PROCIO=1 SYNCOOKIES=1 CLOCKPAGE=1`).
pub const ARM64_NETNS_KERNEL_IO_SC_PV: Known = Known {
    arch: "arm64",
    role: Role::Kernel,
    file: "Image-explore-netns-io-sc-pv",
    sha256: "2783bd8bdd7693d7f230ea25d5e0cd651cffa08ef1bebbaf6940cd6479f78ab0",
    version: "6.6.35",
};

/// The arm64 guest kernel of the variant [`CONTAINERS`] with the clock page, from the fingerprint
/// epoch 12 on (`build-guest-containers.sh` `PROCIO=1 SYNCOOKIES=1 CLOCKPAGE=1`).
pub const ARM64_KERNEL_CONTAINERS_IO_SC_PV: Known = Known {
    arch: "arm64",
    role: Role::Kernel,
    file: "Image-explore-containers-io-sc-pv",
    sha256: "06877f21abce9307e2c309afaf6474ca6bf4f514e430ad20bf2e263793ca48c4",
    version: "6.6.35",
};

/// Every file of the table.
pub const KNOWN: [Known; 16] = [
    X86_KERNEL,
    X86_INITRD,
    ARM64_KERNEL,
    ARM64_NETNS_KERNEL,
    ARM64_KERNEL_CG,
    ARM64_NETNS_KERNEL_CG,
    ARM64_KERNEL_CONTAINERS,
    ARM64_KERNEL_IO,
    ARM64_NETNS_KERNEL_IO,
    ARM64_KERNEL_CONTAINERS_IO,
    ARM64_KERNEL_IO_SC,
    ARM64_NETNS_KERNEL_IO_SC,
    ARM64_KERNEL_CONTAINERS_IO_SC,
    ARM64_KERNEL_IO_SC_PV,
    ARM64_NETNS_KERNEL_IO_SC_PV,
    ARM64_KERNEL_CONTAINERS_IO_SC_PV,
];

/// The guest kernel variant for containers (`guest.kernel: containers`, Milestone 256): the
/// namespaces, seccomp, the memory, pids and BPF device controllers of cgroup v2, overlayfs,
/// connection tracking, NAT, iptables and nftables, and ipsets, all built in. The Mac engine boots
/// [`ARM64_KERNEL_CONTAINERS_IO_SC_PV`] (an image built at the fingerprint epochs 10 and 11:
/// [`ARM64_KERNEL_CONTAINERS_IO_SC`]; at the epochs 7 to 9:
/// [`ARM64_KERNEL_CONTAINERS_IO`]; before the epoch 7, or with `guest.proc_io: false`:
/// [`ARM64_KERNEL_CONTAINERS`]), the KVM engine its own builds
/// (`hydo_kvm::kernel`). hvx boots its
/// one kernel, which has all of it, the network parts as modules that the image loads itself.
pub const CONTAINERS: &str = "containers";

/// The kernel variants `guest.kernel` takes.
pub const VARIANTS: [&str; 1] = [CONTAINERS];

/// The x86_64 kernel command line of an agent image's boot (hydo-hvx's `ROOTFS_CMDLINE` and
/// ` quiet loglevel=1`).
pub const X86_CMDLINE: &str = "root=/dev/vda1 ro rootfstype=ext4 console=ttyS0 earlyprintk=ttyS0 \
loglevel=8 nokaslr acpi=off x2apic_phys quiet loglevel=1";

/// The arm64 kernel command line of an agent image's boot (hydo-hvm's `BOOTARGS` and
/// ` quiet loglevel=1`).
pub const ARM64_CMDLINE: &str = "console=ttyS0 earlycon=uart8250,mmio,0x09000000 \
clocksource.arm_arch_timer.evtstrm=0 nokaslr rdinit=/init loglevel=7 random.trust_bootloader=on \
quiet loglevel=1";

fn kernel_of(k: &Known, cmdline: &str) -> Kernel {
    Kernel {
        file: k.file.into(),
        sha256: k.sha256.into(),
        version: k.version.into(),
        cmdline: cmdline.into(),
    }
}

/// The arm64 kernel `hydo build` gives an image of this epoch (`netns`: an image that needs the
/// second kernel): the kernels with cgroups since epoch 3 (Milestone 234), with
/// `/proc/<pid>/io` since epoch 7 (Milestone 376), and with SYN cookies since epoch 10 (Milestone
/// 510, tentative number).
pub fn arm64_kernel(netns: bool) -> &'static Known {
    arm64_kernel_of(netns, true)
}

/// [`arm64_kernel`] with `proc_io` false for a manifest that says `guest.proc_io: false`: the
/// kernels with cgroups of epochs 3 to 6.
pub fn arm64_kernel_of(netns: bool, proc_io: bool) -> &'static Known {
    arm64_kernel_at(EPOCH, netns, proc_io)
}

/// [`arm64_kernel_of`] for an image of the fingerprint epoch `epoch` (7 or later): with
/// `proc_io`, the kernels with the clock page from the epoch 12
/// ([`crate::EpochDefaults::hvm_clock_page`]), the kernels with SYN cookies at the epochs 10 and
/// 11 ([`crate::EpochDefaults::syn_cookies`]), else the kernels of the epochs 7 to 9.
pub fn arm64_kernel_at(epoch: u64, netns: bool, proc_io: bool) -> &'static Known {
    let d = defaults(epoch, "arm64");
    let sc = d.syn_cookies;
    if proc_io && d.hvm_clock_page {
        return if netns {
            &ARM64_NETNS_KERNEL_IO_SC_PV
        } else {
            &ARM64_KERNEL_IO_SC_PV
        };
    }
    match (netns, proc_io, sc) {
        (true, true, true) => &ARM64_NETNS_KERNEL_IO_SC,
        (false, true, true) => &ARM64_KERNEL_IO_SC,
        (true, true, false) => &ARM64_NETNS_KERNEL_IO,
        (false, true, false) => &ARM64_KERNEL_IO,
        (true, false, _) => &ARM64_NETNS_KERNEL_CG,
        (false, false, _) => &ARM64_KERNEL_CG,
    }
}

/// The arm64 kernel of the variant [`CONTAINERS`] for an image of the fingerprint epoch `epoch`
/// (7 or later): as [`arm64_kernel_at`].
pub fn arm64_containers_kernel_at(epoch: u64, proc_io: bool) -> &'static Known {
    if !proc_io {
        &ARM64_KERNEL_CONTAINERS
    } else if defaults(epoch, "arm64").hvm_clock_page {
        &ARM64_KERNEL_CONTAINERS_IO_SC_PV
    } else if defaults(epoch, "arm64").syn_cookies {
        &ARM64_KERNEL_CONTAINERS_IO_SC
    } else {
        &ARM64_KERNEL_CONTAINERS_IO
    }
}

/// The record `hydo build` writes into an image of `arch` (`netns`: an arm64 image that needs the
/// second kernel).
pub fn record_for(arch: &str, netns: bool) -> ImageRecord {
    record_with(arch, netns, None)
}

/// [`record_for`] for a manifest that names a kernel variant (`guest.kernel`, one of
/// [`VARIANTS`]; the manifest's validation refuses any other). On arm64 the variant's kernel
/// serves `network: bridge` too, so `netns` does not matter then.
pub fn record_with(arch: &str, netns: bool, variant: Option<&str>) -> ImageRecord {
    record_opts(arch, netns, variant, true)
}

/// [`record_with`] for a manifest that may say `guest.proc_io: false` (`proc_io` false,
/// Milestone 376): the record then says `"proc_io": false`, and on arm64 names the kernel of
/// epoch 6. With `proc_io` true the record is [`record_with`]'s, without the field.
pub fn record_opts(arch: &str, netns: bool, variant: Option<&str>, proc_io: bool) -> ImageRecord {
    record_at(EPOCH, arch, netns, variant, proc_io)
}

/// [`record_opts`] for an image of the fingerprint epoch `epoch` instead of this hydo's [`EPOCH`]
/// (tests, and the proofs of the next epoch's kernels): the record says `epoch`, and on arm64
/// names the kernel of that epoch.
pub fn record_at(
    epoch: u64,
    arch: &str,
    netns: bool,
    variant: Option<&str>,
    proc_io: bool,
) -> ImageRecord {
    let mut rec = record_plain(epoch, arch, netns, proc_io);
    if let Some(v) = variant {
        if arch == "arm64" && v == CONTAINERS {
            let k = arm64_containers_kernel_at(epoch, proc_io);
            rec.kernel = kernel_of(k, ARM64_CMDLINE);
        }
        rec.kernel_variant = Some(v.to_string());
    }
    if !proc_io {
        rec.proc_io = Some(false);
    }
    rec
}

fn record_plain(epoch: u64, arch: &str, netns: bool, proc_io: bool) -> ImageRecord {
    if arch == "arm64" {
        ImageRecord {
            arch: "arm64".into(),
            epoch,
            kernel: kernel_of(arm64_kernel_at(epoch, netns, proc_io), ARM64_CMDLINE),
            initrd: None,
            ..ImageRecord::default()
        }
    } else {
        ImageRecord {
            arch: "x86_64".into(),
            epoch,
            kernel: kernel_of(&X86_KERNEL, X86_CMDLINE),
            initrd: Some(FileRef {
                file: X86_INITRD.file.into(),
                sha256: X86_INITRD.sha256.into(),
            }),
            ..ImageRecord::default()
        }
    }
}

/// (path, size, mtime) of a hashed file.
type FileKey = (PathBuf, u64, std::time::SystemTime);

static SHA_CACHE: Mutex<Option<HashMap<FileKey, String>>> = Mutex::new(None);

/// Lower-case hex SHA-256 of a file, remembered per (path, size, mtime) for this process.
pub fn sha256_of(p: &Path) -> std::io::Result<String> {
    let md = std::fs::metadata(p)?;
    let key = (p.to_path_buf(), md.len(), md.modified()?);
    if let Some(s) = SHA_CACHE
        .lock()
        .expect("lock")
        .get_or_insert_with(HashMap::new)
        .get(&key)
    {
        return Ok(s.clone());
    }
    let mut f = std::fs::File::open(p)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    let s: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
    SHA_CACHE
        .lock()
        .expect("lock")
        .get_or_insert_with(HashMap::new)
        .insert(key, s.clone());
    Ok(s)
}

/// Where a guest file that is not in the searched directories comes from (Milestone 162): a
/// program registers one with [`set_source`]. The `hydo` command's is its install cache
/// (hydo-cli `src/cache.rs`).
pub trait Source: Send + Sync {
    /// A path to a file with `want`'s sha256 (its name may differ), or why there is none (one
    /// or two sentences, for the refusal's message).
    fn obtain(&self, want: &FileRef) -> Result<PathBuf, String>;
}

static SOURCE: std::sync::OnceLock<Box<dyn Source>> = std::sync::OnceLock::new();

/// Register this process's [`Source`] (once, at a program's start; a second call is ignored and
/// returns false).
pub fn set_source(s: Box<dyn Source>) -> bool {
    SOURCE.set(s).is_ok()
}

/// A file with `want`'s sha256 from the registered [`Source`]. Err holds why there is none
/// (empty when no source is registered: programs other than `hydo`, and tests).
pub fn obtain(want: &FileRef) -> Result<PathBuf, String> {
    match SOURCE.get() {
        Some(s) => s.obtain(want),
        None => Err(String::new()),
    }
}

/// The first file in `dirs` with one of the known names for `role` (or `want.file`) whose sha256
/// is `want.sha256`, else [`obtain`]'s, else why there is none ([`obtain`]'s reason).
pub fn locate_or_why(want: &FileRef, role: Role, dirs: &[PathBuf]) -> Result<PathBuf, String> {
    match search(want, role, dirs) {
        Some(p) => Ok(p),
        None => obtain(want),
    }
}

/// [`locate_or_why`] without the reason.
pub fn locate(want: &FileRef, role: Role, dirs: &[PathBuf]) -> Option<PathBuf> {
    locate_or_why(want, role, dirs).ok()
}

/// The first file in `dirs` with one of the known names for `role` (or `want.file`) whose sha256
/// is `want.sha256`, without asking the registered [`Source`]: nothing is fetched or taken out
/// of an archive. `hydo doctor` looks with this one (it reports what is missing and never
/// downloads).
pub fn locate_here(want: &FileRef, role: Role, dirs: &[PathBuf]) -> Option<PathBuf> {
    search(want, role, dirs)
}

fn search(want: &FileRef, role: Role, dirs: &[PathBuf]) -> Option<PathBuf> {
    let mut names: Vec<&str> = vec![want.file.as_str()];
    for k in KNOWN.iter().filter(|k| k.role == role) {
        if !names.contains(&k.file) {
            names.push(k.file);
        }
    }
    for d in dirs {
        for n in &names {
            let p = d.join(n);
            if p.is_file() && sha256_of(&p).ok().as_deref() == Some(want.sha256.as_str()) {
                return Some(p);
            }
        }
    }
    None
}

/// The kernel (and the x86_64 initramfs) a run boots an image with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub kernel: PathBuf,
    pub initrd: Option<PathBuf>,
}

/// Who built an image, in words, from its build record (`<image>.json`).
fn built_by(image: &Path) -> (String, String) {
    match read_sidecar(image) {
        Some(b) => {
            let c = b
                .hydo
                .commit
                .as_deref()
                .map(|c| format!(", commit {}", &c[..c.len().min(12)]))
                .unwrap_or_default();
            (
                format!("hydo {}{c}", b.hydo.version),
                format!("hydo {}'s", b.hydo.version),
            )
        }
        None => (
            format!(
                "a hydo whose version is unknown (its build record {} is not there)",
                crate::sidecar_path(image).display()
            ),
            "that hydo's".into(),
        ),
    }
}

fn dirs_text(dirs: &[PathBuf]) -> String {
    let v: Vec<String> = dirs.iter().map(|d| d.display().to_string()).collect();
    if v.is_empty() {
        "nowhere".into()
    } else {
        v.join(", ")
    }
}

/// The refusal for a file the image names that this hydo does not have.
pub fn missing_message(
    image: &Path,
    what: &str,
    want: &FileRef,
    version: &str,
    dirs: &[PathBuf],
) -> String {
    let (by, whose) = built_by(image);
    let ver = if version.is_empty() {
        String::new()
    } else {
        format!("Linux {version}, ")
    };
    format!(
        "{} was built for the guest {what} {} ({ver}sha256 {}), which this hydo ({}) does not \
         have (looked in {}). The image was built by {by}. Install {whose} guest {what} (the file {} \
         with that sha256) into one of those directories, or rebuild the image with this hydo \
         (hydo build).",
        image.display(),
        want.file,
        want.sha256,
        crate::hydo_version(),
        dirs_text(dirs),
        want.file,
    )
}

/// [`missing_message`] with why the registered [`Source`] could not provide the file (nothing
/// is added when there is no reason).
pub fn missing_message_why(
    image: &Path,
    what: &str,
    want: &FileRef,
    version: &str,
    dirs: &[PathBuf],
    why: &str,
) -> String {
    let m = missing_message(image, what, want, version, dirs);
    if why.is_empty() {
        m
    } else {
        format!("{m} The install cache could not provide it: {why}")
    }
}

/// The kernel (and initramfs) of `image` from its record `rec`, looked up in `dirs`; `given` is a
/// kernel the user named (it must be the recorded one).
pub fn find(
    image: &Path,
    rec: &ImageRecord,
    dirs: &[PathBuf],
    given: Option<&Path>,
) -> Result<Found, String> {
    let want = FileRef {
        file: rec.kernel.file.clone(),
        sha256: rec.kernel.sha256.clone(),
    };
    let kernel = match given {
        Some(k) => {
            let got = sha256_of(k).map_err(|e| format!("{}: {e}", k.display()))?;
            if got != want.sha256 {
                return Err(format!(
                    "{} was built for the guest kernel {} (Linux {}, sha256 {}), but {} has \
                     sha256 {}",
                    image.display(),
                    want.file,
                    rec.kernel.version,
                    want.sha256,
                    k.display(),
                    got
                ));
            }
            k.to_path_buf()
        }
        None => locate_or_why(&want, Role::Kernel, dirs).map_err(|why| {
            missing_message_why(image, "kernel", &want, &rec.kernel.version, dirs, &why)
        })?,
    };
    let initrd = match &rec.initrd {
        None => None,
        Some(i) => Some(
            locate_or_why(i, Role::Initrd, dirs)
                .map_err(|why| missing_message_why(image, "initramfs", i, "", dirs, &why))?,
        ),
    };
    Ok(Found { kernel, initrd })
}

/// The warning for an image without the record.
pub fn no_record_warning(image: &Path) -> String {
    format!(
        "warning: {} has no /{} (built before Milestone 155): it boots this hydo's default guest \
         kernel; rebuild it with hydo build to record the kernel it needs",
        image.display(),
        crate::RECORD_PATH
    )
}
