#![doc = include_str!("../README.md")]
//!
//! ## Notes for hydo's developers
//!
//! hydo's image record (Milestone 155): every image records what shapes its runs but is not
//! inside it, so an image built today still runs, and reproduces, after hydo is upgraded.
//!
//! Two records, both version 1 of one format (`"v": 1`, a `"type"`; additions only within the
//! version, readers ignore fields they do not know; the schema `hydo/schema/image-v1.json` is
//! generated from these types and checked against `hydo/schema/released/image-v1.json` by
//! `tests/schema.rs`):
//!
//! - **Inside the image**, `/etc/hydo/image.json` ([`ImageRecord`], `"type": "image"`, canonical
//!   JSON: sorted keys, no spaces, one newline): the guest kernel the image was built for, by
//!   sha256 (with its file name, Linux version and the kernel command line hydo boots it with,
//!   for people), the x86_64 initramfs the same way, the architecture, and the **fingerprint
//!   epoch** ([`EPOCH`]). Nothing that changes with every hydo release is in it (a version or a
//!   commit there would move every fingerprint at every release), so two hydo versions of one
//!   epoch build the same image bytes.
//! - **Next to the image**, `<image file>.json` ([`BuildRecord`], `"type": "build"`, written by
//!   `hydo build`): the image file's and the data disk's sha256, a copy of the image record, the
//!   hydo version and commit that built it, the manifest's path and sha256, and the service
//!   images' digests. Every run's `result.json` carries the same facts (the results format's
//!   `image` and the running hydo's version, commit and epoch).
//!
//! **The fingerprint epoch.** A fingerprint is a function of the image's bytes and of what the
//! engine and the host controller do with them. [`EPOCH`] numbers the second part: it starts at 1
//! (Milestone 155, which re-baselined every example) and must be increased by one in the same
//! commit as any change of an engine, the host controller, the agent pin or the guest kernels that
//! moves a recorded fingerprint, that is, at every re-baseline (docs/REBASELINE.md gets a section
//! naming the new epoch). Runs of one epoch compare fingerprints exactly; across epochs only the
//! verdicts are comparable, and `hydo repro` says so ([`comparable`]). A run, an exploration or a
//! cache entry written before Milestone 155 has no epoch and counts as epoch 1.
//!
//! **The kernel an image names** ([`kernels`]): the engines boot the kernel whose sha256 the image
//! records, found among the kernels this hydo has (a release's `guest/` kernels, a tree's build
//! outputs); a missing one is refused with a message that names it, its version and the hydo that
//! built the image. [`kernels::obtain`] asks the source a program registers: the `hydo` command's
//! install cache (Milestone 162), which uses this crate's [`store`] (the cache's layout and
//! content store) and [`releases`] (the release index: which release shipped which kernel).
//! An image without the record (built before Milestone 155) boots today's default kernel, with a
//! one-line warning.

pub mod kernels;
pub mod releases;
pub mod store;

use schemars::{JsonSchema, Schema, SchemaGenerator};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value};
use std::borrow::Cow;
use std::path::{Path, PathBuf};

/// The version of both records this crate writes.
pub const VERSION: u64 = 1;

/// The fingerprint epoch of this hydo (see the crate documentation: increase it at every
/// re-baseline). Epoch 2 (Milestone 204): `guest.cpu_cache` and `root.fix_pyc` on when absent,
/// and the KVM engine's full-state cycles and fingerprint without KVM's leftover event fields
/// ([`defaults`]). Epoch 3 (Milestone 234): the Mac and KVM engines' guest kernels with cgroups
/// (`Image-explore-cg`, `Image-explore-netns-cg`, `bzImage-kvm-cg`, `bzImage-kvm-smp-cg`;
/// docs/design/guest-cgroups.md), so a pause of threads runs on every engine. Epoch 4 (Milestone
/// 269): the saved regressions leave the image for `<image>.regressions.json` beside it
/// ([`regressions_path`]), so saving or editing one no longer changes the image's bytes, and
/// (Milestone 283) the host controller mounts cgroup2 on `/sys/fs/cgroup` at every boot, and
/// (Milestone 290) the Mac and KVM engines' fingerprints hash the disks by a tree of block hashes.
/// Epoch 5 (Milestone 317): an image service's launcher mounts its system folders once per boot,
/// under the lock of its `mounts:` ([`EpochDefaults::oci_mounts_once`]), and (Milestone 323) hvx
/// boots an x86_64 image's guest with its TSC as the clock ([`EpochDefaults::exact_tick`]), and
/// (Milestone 331) each image service has a `/tmp` of its own ([`EpochDefaults::oci_own_tmp`]),
/// and (Milestone 338) an arm64 root keeps its hard links ([`EpochDefaults::cpio_hard_links`]),
/// an image service sees the guest's cgroup2 files ([`EpochDefaults::oci_sys_rbind`]), and a
/// timed pause of threads finds the workload as a reaction's does
/// ([`EpochDefaults::pause_largest_session`]). Epoch 6 (Milestone 353): the recovery boot after a
/// power cut starts with the first boot's last outcomes in `$HYDO_OUTCOMES`
/// ([`EpochDefaults::outcomes_after_cut`]), and (Milestone 348) every command that the host
/// controller starts gets a `PATH` ([`EpochDefaults::command_path`]). Epoch 7 (Milestone 376):
/// the Mac and KVM engines' guest kernels with `/proc/<pid>/io` (`Image-explore-io`,
/// `Image-explore-netns-io`, `Image-explore-containers-io`, `bzImage-kvm-io`,
/// `bzImage-kvm-smp-io`, `bzImage-kvm-containers-io`, `bzImage-kvm-smp-containers-io`;
/// [`EpochDefaults::proc_io`]), so a program that reads its own I/O counters at start
/// (Typesense's brpc) runs there. Epoch 8 (Milestone 447, tentative number) turns on the defaults
/// that Milestones 424 to 443 kept waiting for it: an image service's own `/dev/shm`
/// ([`EpochDefaults::oci_dev_shm`]), its own parent process ([`EpochDefaults::oci_own_parent`]),
/// the services' logs after a failed verdict ([`EpochDefaults::violation_logs`]), the guest's
/// `/etc/resolv.conf` ([`EpochDefaults::resolv_conf`]), the readiness checks as the service's user
/// ([`EpochDefaults::ready_as_user`]), a volume filled from the image once
/// ([`EpochDefaults::oci_copy_up_once`]), the group 0 of a user id without a name
/// ([`EpochDefaults::oci_uid_root_group`]), and the kernels for containers of an x86_64 image whose
/// image services need them ([`EpochDefaults::kernel_of_services`]). With it (Milestone 459,
/// tentative number) the Mac engine delivers a timer interrupt that a guest's masked exits starve
/// after one tick period, not one second ([`EpochDefaults::prompt_timer_irq`]). Epoch 9 (Milestone
/// 497, tentative number) turns on the defaults that Milestones 470 to 488 kept waiting for it:
/// the hvx engine's CMOS clock ([`EpochDefaults::hvx_cmos_clock`]), its tree hash of guest RAM
/// ([`EpochDefaults::hvx_ram_tree`]) and the landing of its ticks at the guest's exits
/// ([`EpochDefaults::hvx_exit_tick`]), the KVM engine's portable fingerprints
/// ([`EpochDefaults::kvm_portable_fp`]), the arm64 initramfs compressed on every thread
/// ([`EpochDefaults::cpio_parallel_gzip`]), the guest's own host name in hydo's `/etc/hosts`
/// ([`EpochDefaults::hosts_own_name`]), and each service's own host name on a `network: bridge`
/// system ([`EpochDefaults::service_hostnames`]). An image of the epoch 9 needs an hvx module
/// with the CMOS clock and the ticks at exits. Epoch 10 (Milestone 522, tentative number) turns
/// on the defaults that Milestones 498 to 543 kept waiting for it: the KVM and Mac engines'
/// system-call clocks ([`EpochDefaults::kvm_syscall_clock`], [`EpochDefaults::hvm_syscall_clock`]),
/// their guest kernels with SYN cookies ([`EpochDefaults::syn_cookies`]), with 48 bits of virtual
/// address on the Mac ([`EpochDefaults::arm64_va48`]) and with `norandmaps`
/// ([`EpochDefaults::norandmaps`]), the loop clock ([`EpochDefaults::loop_clock`]), KVM's guest
/// debugging between breakpoints ([`EpochDefaults::kvm_guest_debug`]), Docker's two network
/// settings in every namespace ([`EpochDefaults::container_sysctls`]) and the variable `HOSTNAME`
/// of each image service ([`EpochDefaults::oci_hostname_env`]), hvx's disks over 4 GiB read from
/// the image file ([`EpochDefaults::hvx_disk_base`], with a module that has `HVX_DISK_BASE`),
/// `hydo explore` drawing every listed fault kind ([`EpochDefaults::explore_new_faults`]), the
/// files of `/tmp/hydo` that a test names carried across a power cut
/// ([`EpochDefaults::files_after_cut`]), the KVM fingerprint's view of stale FXSAVE images
/// ([`EpochDefaults::kvm_stale_fxsave`]), and an image service's writable folders that start with
/// the image's files ([`EpochDefaults::oci_tmp_copy_up`], [`EpochDefaults::oci_tmpfs_overlay`]).
/// Epoch 11 (Milestone 553, tentative number) turns on the defaults that Milestones 547, 550 and
/// 552 kept waiting for it: overlayfs on every engine for an image service's tmpfs with `copy_up`
/// ([`EpochDefaults::oci_overlayfs`]), an acknowledged operation that the read-back could not read
/// leaving a messages check's claim undecided ([`EpochDefaults::acked_unread`]), and a nameserver
/// in hydo's `/etc/resolv.conf` ([`EpochDefaults::resolv_nameserver`]). The hvx module needs
/// nothing new: the overlay module is a file of the image.
/// Epoch 12 (Milestone 578, tentative number) turns on the nine defaults that Milestones 556 to
/// 574 kept waiting for it: the client partition sized from the file system's room
/// ([`EpochDefaults::client_fit`]), the services of a run of `start_after: started` started in
/// turn ([`EpochDefaults::start_settle`]), room for three loops of one process on KVM
/// ([`EpochDefaults::kvm_loop_room`]), the start of each service's log after a failed verdict
/// ([`EpochDefaults::log_head`]), seeds of races in `hydo explore`
/// ([`EpochDefaults::explore_races`]), the retry tester's lines of `hydo onboard --auto`
/// ([`EpochDefaults::drive_retries`]), the KVM engine's clock page and console strings with
/// their four kernels ([`EpochDefaults::kvm_clock_page`]), and the Mac engine's breakpoint at the
/// call of `el0_svc` and its clock page with its three kernels ([`EpochDefaults::hvm_svc_call`],
/// [`EpochDefaults::hvm_clock_page`]). The hvx module and the hvx kernel need nothing new.
pub const EPOCH: u64 = 12;

/// The epoch of a run, exploration or cache entry that recorded none (written before M155).
pub const EPOCH_BEFORE_RECORDS: u64 = 1;

/// What an image's own fingerprint epoch decides at run time (Milestone 204). The defaults that
/// changed with an epoch are taken from the epoch the image was built at, so an image built
/// before keeps running exactly as it did. An image without a record counts as
/// [`EPOCH_BEFORE_RECORDS`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EpochDefaults {
    /// What an absent `guest.cpu_cache` means for an x86_64 image: on from epoch 2.
    pub cpu_cache: bool,
    /// The KVM engine proves loops that store by the whole vCPU state (`HYDO_KVM_SPIN_STATE`,
    /// Milestone 194) unless the variable says otherwise: from epoch 2.
    pub kvm_full_state: bool,
    /// The KVM fingerprint hashes what KVM keeps of an exception or interrupt it has finished
    /// with (the leftovers of `KVM_GET_VCPU_EVENTS`, which depend on the host): before epoch 2.
    pub kvm_stale_events: bool,
    /// The Mac and KVM engines boot the image with a guest kernel that has cgroups, so a pause of
    /// threads (`P=workload/<thread>@...`, Milestone 226) runs there: from epoch 3 (Milestone
    /// 234). hvx's guest kernel has always had them.
    pub cgroups: bool,
    /// The image carries the plan's saved regressions: the folder `/hydo/regressions/`, their
    /// entries in `/etc/hydo/compose.json` and their compositions in `/etc/hydo/compose.saved/`.
    /// Before epoch 4. From epoch 4 (Milestone 269) they are in `<image>.regressions.json`
    /// ([`regressions_path`]), which only the host reads.
    pub regressions_in_image: bool,
    /// What an absent `guest.cgroup2` means: the host controller mounts the cgroup2 file system
    /// on `/sys/fs/cgroup` at the start of every boot, as a container runtime does, so a program
    /// that reads `/proc/self/cgroup` at start (Seastar, Dragonfly) finds its `0::/` line. From
    /// epoch 4 (Milestone 283).
    pub cgroup2: bool,
    /// The Mac and KVM engines' fingerprints hash each disk by a tree of block hashes, so a
    /// fingerprint hashes again only the blocks that the run wrote (`hydo_hvm::disk`,
    /// `Disk::tree_hash`), instead of every byte with byte-wise FNV. From epoch 4 (Milestone 290).
    /// hvx's disk is in the kernel module, whose fingerprint does not change.
    pub disk_tree: bool,
    /// The Mac and KVM engines' fingerprints hash guest RAM by a tree of 4 KiB page hashes, on
    /// several threads (`hydo_hvm::ramtree`), instead of one chain of the word-wise mix over
    /// every byte. The KVM engine gives the pages it did not write since its base their known
    /// hashes. From epoch 4 (Milestone 294). hvx's RAM hash is in the kernel module.
    pub ram_tree: bool,
    /// hydo-build writes each image service's launcher (`/etc/hydo/oci/<service>/run`) and its
    /// `hydo-oci` helper (`exec`) so that they bind `/proc`, `/sys`, `/dev`, `/tmp` and `/data`
    /// into the service's root once per boot, under the lock that guards the service's
    /// `mounts:`, deciding by `/proc/mounts`, before the `mounts:`. Before, each bound them on
    /// every start outside the lock when busybox's `mountpoint` said no, so a readiness check
    /// that started with the launcher could bind `/dev` a second time over the service's
    /// `/dev/shm` tmpfs (open item 162). From epoch 5 (Milestone 317). It decides the bytes of a
    /// new image only: an image built before keeps its launcher inside it.
    pub oci_mounts_once: bool,
    /// hydo-build writes each image service's launcher and `hydo-oci` helper so that the
    /// service's `/tmp` is its own, as a container's is: the guest's folder `/tmp/oci/<service>`,
    /// with the guest's `/tmp/hydo` bound at its `/tmp/hydo` (where `$HYDO_ACKED` and the other
    /// run files are) and the guest's `/tmp` at `/.hydo/tmp`. Before, every image service had
    /// the guest's `/tmp` itself, so two services of one image met each other's files there: a
    /// program that locks a file named after its port in `/tmp` (TiKV) found the lock of its
    /// sibling (open item 147, which `root.share_images` was blamed for). From epoch 5
    /// (Milestone 331). It decides the bytes of a new image only.
    pub oci_own_tmp: bool,
    /// What an absent `guest.exact_tick` means for an x86_64 image: hydo-build writes
    /// `/etc/hydo/exact-tick` with `tsc`, and the hvx engine boots the guest kernel with
    /// `tsc=reliable` and a virtual TSC that moves 1 us per step. The guest's clocks are then the
    /// virtual TSC, read in steps of 2 us. Before, the kernel found the TSC unstable at boot and
    /// kept time with refined-jiffies, whose ticks part from the timer by 152 ns each, so a busy
    /// guest's clock nearly stopped late in a long run (Milestone 319). From epoch 5 (Milestone
    /// 323). It decides the bytes of a new image only: an image built before has no such file
    /// and boots as it did. The Mac and KVM engines ignore the file.
    pub exact_tick: bool,
    /// hydo-build writes the arm64 root's newc archive (the initramfs, and the archive that the
    /// root of `guest.root: disk` is unpacked from) with the tree's hard links as links: one
    /// inode with its count of links, the bytes in its first entry only. Before, each path of a
    /// file was a whole copy, and the busybox image's 400 applets took 400 copies of busybox in
    /// the guest's RAM (open item 162). From epoch 5 (Milestone 338). It decides the bytes of a
    /// new image only. An x86_64 root is made by `mke2fs -d`, which has always kept them.
    pub cpio_hard_links: bool,
    /// hydo-build compresses the arm64 root's newc archive (the initramfs) on every thread: one
    /// gzip member whose deflate stream is the archive's pieces of 1 MiB, each compressed at
    /// level 6 on its own and ended with a sync flush (`hydo_build::cpio::Gzip::Parallel`).
    /// Before, zlib compressed it at level 9 on one thread, as Python's gzip module did: 90 s of
    /// the 102 s that the Mac took to build the voting example (Milestone 453, open item 254).
    /// The guest kernel reads both. From epoch 9 (Milestone 473, tentative number). It decides
    /// the bytes of a new arm64 image only.
    pub cpio_parallel_gzip: bool,
    /// hydo-build writes each image service's launcher and `hydo-oci` helper so that they bind
    /// the guest's `/sys` into the service's root recursively, so that the service's programs
    /// find the cgroup2 files under `/sys/fs/cgroup` beside their `0::/` line. Before, a plain
    /// bind left the mount of `/sys/fs/cgroup` out (open item 144). From epoch 5 (Milestone 338).
    /// It decides the bytes of a new image only.
    pub oci_sys_rbind: bool,
    /// The host controller's timed pause of threads (`P=workload/<thread>@...`) finds the
    /// workload's session as a reaction's freeze does, as the session with the most processes
    /// among the leaders with `HYDO_FROM`, and leaves out a thread that ended before its move
    /// into the cgroup. Before, it took the first such leader in the order of `/proc` (which can
    /// be a watcher of busybox's `timeout`) and ended the run with an ERROR at a thread that had
    /// ended (open item 80). From epoch 5 (Milestone 338). It changes the controller's commands,
    /// so an image built before keeps its transcripts.
    pub pause_largest_session: bool,
    /// What an absent `guest.path` means: the host controller gives every command it starts (the
    /// workload's, the checks', the services' of the guest's own root) `PATH` =
    /// [`COMMAND_PATH`], so a program that such a command starts finds the guest's programs,
    /// `hydo-oci` among them, by name. Before, the kernel gave init no `PATH`, busybox's shell
    /// exported none, and Go's `exec.Command("hydo-oci", ...)` failed with `executable file
    /// not found in $PATH` (open item 170). The variable is in each command's environment, so
    /// in guest RAM: it moves every fingerprint and control transcript. So it waited for the
    /// next fingerprint epoch (Milestone 348): on from epoch 6 (Milestone 353), and before it
    /// `guest.path: true` turns it on.
    pub command_path: bool,
    /// What an absent `guest.outcomes_after_cut` means: the host controller reads the first
    /// boot's `$HYDO_OUTCOMES` at a power cut and writes the last outcome of every id into the
    /// recovery boot's file, so a check that looks up the ids of `$HYDO_OUTCOMES` there sees what
    /// the client saw. Before, the recovery boot's file started empty, and such a check reported
    /// every acknowledged id lost or passed without checking anything (Milestone 184, open item
    /// 62). The controller reports the outcomes at the cut and sends the recovery boot one more
    /// command, the write of the file, which is then in guest RAM, so every run with a power cut
    /// gets another control transcript and fingerprint. From epoch 6 (Milestone 353).
    pub outcomes_after_cut: bool,
    /// What an absent `guest.proc_io` means: the Mac and KVM engines boot the image with a guest
    /// kernel that has per-process I/O accounting (`CONFIG_TASKSTATS`, `CONFIG_TASK_XACCT`,
    /// `CONFIG_TASK_IO_ACCOUNTING`), so the guest has `/proc/<pid>/io`. Before, those kernels had
    /// no such file, and Typesense 30.2 stopped with SIGSEGV at every start: brpc reads
    /// `/proc/self/io` in a static initializer (open item 188). A new kernel moves every
    /// fingerprint of the engine. From epoch 7 (Milestone 376), and `guest.proc_io: false`
    /// boots the kernels of epoch 6 ([`ImageRecord::proc_io`]). hvx's guest kernel has always
    /// had the file.
    pub proc_io: bool,
    /// hydo-build writes each image service's launcher so that a service without a mount on
    /// `/dev/shm` gets a tmpfs of 64 MiB there (mode 1777), as Docker gives every container.
    /// Before, such a service saw the guest's `/dev/shm`, which its user could not write, and
    /// Celery's pool stopped with `PermissionError` at its first lock (Milestone 424, the
    /// Paperless-ngx onboarding). The launcher is in the image, so the default waits for the
    /// next fingerprint epoch: from epoch 8. Before it, `hydo build --check` warns about every
    /// image service without its own `/dev/shm`. It decides the bytes of a new image only.
    pub oci_dev_shm: bool,
    /// What an absent `own_parent:` of an image service means: hydo-build writes the service's
    /// launcher so that its program starts under a parent process of its own (busybox's `hush`,
    /// as the service's user), as a container's process 1 is the parent of what it starts. The
    /// parent ignores the signals a program sends its parent to say it is ready, passes SIGTERM,
    /// SIGINT and SIGQUIT on, and ends as the program ends. Before, the program's parent was
    /// hydo's agent, and gunicorn, which sends SIGUSR1 to its parent when it is ready, stopped
    /// with `PermissionError` when it ran as another user (Milestone 428, the authentik
    /// onboarding). The launcher is in the image and the parent is one more process, so the
    /// default waits for the next fingerprint epoch: from epoch 8. Before it, `own_parent: true`
    /// turns it on. It decides the bytes of a new image only.
    pub oci_own_parent: bool,
    /// What an absent `guest.violation_logs` means: after a verdict that is not OK, the host
    /// controller reads the end of each service's log (its last 16 KiB) into the run's
    /// directory (`logs/<service>.log`), so the crash behind a violation can be read without a
    /// replay (Milestone 428, the Plausible onboarding). The reads are commands in the guest
    /// after the verdict, so they move the fingerprint of every run that fails: from epoch 8.
    /// Before it, `guest.violation_logs: true` turns it on.
    pub violation_logs: bool,
    /// What an absent `guest.resolv_conf` means: hydo-build writes `/etc/resolv.conf` into the
    /// guest's root and into every image service's tree, with `options timeout:0 attempts:1`, so
    /// a lookup of a name that `/etc/hosts` lacks fails at once, as it does behind Docker's
    /// embedded DNS server. Before, the guest had no such file and no DNS server, and musl's
    /// resolver waited its full 5 s for every such name: RabbitMQ's AMQP handshake took 5 s and
    /// Celery's broker timeout of 4 s failed (Milestone 431, the Plane onboarding). The file is
    /// in the image, so the default waits for the next fingerprint epoch: from epoch 8. Before
    /// it, `guest.resolv_conf: true` turns it on. It decides the bytes of a new image only.
    pub resolv_conf: bool,
    /// What an absent `guest.ready_as_user` means: a readiness check runs `hydo-oci <service>`
    /// of its own service as the service's user, as Docker runs a healthcheck inside the
    /// container. hydo-build writes the user into the service's `hydo-oci` helper, and the host
    /// controller marks each readiness check with `HYDO_PROBE=<service>`. Before, the check ran
    /// as root, and RabbitMQ's first check made the Erlang cookie as root before the server did,
    /// which then stopped with `eacces` (Milestone 431, the Plane onboarding). The helper is in
    /// the image and the mark is in guest RAM, so the default waits for the next fingerprint
    /// epoch: from epoch 8. Before it, `guest.ready_as_user: true` turns it on.
    pub ready_as_user: bool,
    /// hydo-build writes each image service's launcher so that a mount with `copy_up: true` and
    /// a `src:` fills the folder from the image once: the first mount that finds the folder empty
    /// copies the image's files, owner and mode into it and leaves a mark beside it (`.<name>.hydo-filled`),
    /// and a later mount, of this service or another, at this boot or a later one, leaves the
    /// folder as it is. Docker fills a named volume when it creates a container, before any
    /// container starts. Before, the launcher filled the folder at every first mount of a boot
    /// that found it empty, so an empty volume whose owner a one-shot job had changed got the
    /// image folder's owner back when the next service mounted it (open item 238, Milestone 435).
    /// The launcher is in the image, so the default waits for the next fingerprint epoch: from
    /// epoch 8 (Milestone 447, tentative number). It decides the bytes of a new image only.
    pub oci_copy_up_once: bool,
    /// hydo-build writes each image service's launcher so that a user given as a number alone
    /// (`user: "1001"` or the image's `User`) that the image's `/etc/passwd` does not name runs
    /// with the group 0, as Docker runs it. Before, busybox's `chpst` gave such a user the group
    /// of its own number, and Bitnami's images, which run as uid 1001 without a passwd entry and
    /// give the group 0 their folders, could not write them (open item 229, Milestone 429). From
    /// epoch 8 (Milestone 447, tentative number). It decides the bytes of a new image only.
    pub oci_uid_root_group: bool,
    /// hydo-build chooses the guest kernel of an x86_64 image from its image services as well as
    /// from its manifest: a service with `writable: overlay` (Milestone 434) or `pid_namespace:
    /// true` (Milestone 443) gets the kernels for containers on KVM. The choice is in the image's
    /// record, so it moves the bytes of every x86_64 image with such a service, also on hvx, and
    /// waits for the fingerprint epoch 8 (Milestone 447, tentative number). An arm64 image chooses
    /// so at every epoch (Milestones 440 and 443). It decides the bytes of a new image only.
    pub kernel_of_services: bool,
    /// The Mac engine single-steps a guest to its unmask instruction once a due timer interrupt
    /// has waited one tick period (4 ms) for an exit where the guest takes it; an older image
    /// waits one second (Milestone 459, tentative number). A guest whose only exits come with
    /// interrupts masked, such as MySQL's busy loop on `times()` at its start, never took the
    /// timer interrupt before. Natural waits of a few milliseconds become shorter, so the
    /// values of runs move.
    pub prompt_timer_irq: bool,
    /// The hvx engine makes the guest's VM with the CMOS clock (`HVX_VM_CMOS_CLOCK`, Milestone
    /// 470, tentative number): the ports 0x70 and 0x71 answer, and the time registers read the
    /// guest's virtual TSC. Before, the module answered a read of the clock's port with all bits
    /// set, so the guest kernel waited one second of guest time for the update-in-progress bit,
    /// twice in every boot (open item 267). A guest that sees the clock runs another path, so
    /// every fingerprint of hvx moves, and the main module needs a reload: from epoch 9.
    pub hvx_cmos_clock: bool,
    /// The hvx engine's fingerprints hash guest RAM by its tree of 4 KiB page hashes on several
    /// threads (`hydo_hvx::ramtree`, the Mac and KVM engines' [`EpochDefaults::ram_tree`]),
    /// instead of one FNV-1a chain over every byte (Milestone 470, tentative number). Every hvx
    /// fingerprint moves: from epoch 9.
    pub hvx_ram_tree: bool,
    /// The KVM engine's fingerprints are portable (`hydo_kvm::portable`, Milestones 457 and 460,
    /// tentative numbers): the same on AMD and Intel hosts, so that a run replays bit for bit on
    /// either vendor. `HYDO_KVM_PORTABLE_FP=0` keeps the host's form. Before, the portable form
    /// was opt-in (`HYDO_KVM_PORTABLE_FP=1`). Every KVM fingerprint moves, because the portable
    /// form hashes its own prefix: from epoch 9 (Milestone 474, tentative number).
    pub kvm_portable_fp: bool,
    /// The hvx engine lands a tick of the PMU branch clock at the guest's next retired exit after
    /// the tick's target branch, or 65,536 branches after it when no such exit comes
    /// (`HVX_VM_EXIT_TICK`, Milestone 476, tentative number). Before, every tick landed at its
    /// target branch, and the module single-stepped about 1,700 instructions to reach it: a fifth
    /// of a busy guest's time on hvx. The guest sees its ticks at other instructions, so every
    /// fingerprint of hvx moves, and the main module needs a reload: from epoch 9.
    pub hvx_exit_tick: bool,
    /// What an absent `guest.hosts_own_name` means: hydo-build writes the line
    /// `127.0.1.1 <host name>` ([`OWN_NAME_ADDR`], [`guest_hostname`]) into the `/etc/hosts` it
    /// makes, the guest's own and each image service's tree's, so a program that looks up the
    /// guest's own host name finds it, as Docker writes each container's host name into the
    /// container's `/etc/hosts`. Before, the name was missing, and Kafka's broker stopped at
    /// its start with `java.net.UnknownHostException: hvm` when a listener named 0.0.0.0
    /// (Milestone 482, tentative number). The files are in the image, so the default waits for
    /// the next fingerprint epoch: from epoch 9. Before it, `guest.hosts_own_name: true` turns it
    /// on. It decides the bytes of a new image only, and never changes an `/etc/hosts` that the
    /// manifest writes itself (`root.text`).
    pub hosts_own_name: bool,
    /// What an absent `guest.service_hostnames` means for a system with `network: bridge`:
    /// each service runs in a UTS namespace of its own, whose host name is the service's
    /// `hostname:`, else a name at its address in the manifest's own `/etc/hosts` (Milestone 492,
    /// tentative number, `hydo_manifest::service_hostname`), else its name, and hydo's
    /// `/etc/hosts` names it at the service's own address. Docker gives each container its own host name, which resolves to the container's
    /// address, and a cluster member that sends its peers its own host name (Kafka's brokers
    /// with a listener without an address, Erlang's node names, Cassandra's and ZooKeeper's
    /// members) needs one that its peers can reach. Before, every service had the guest's one
    /// host name (Milestone 488, tentative number). The services' commands run in another way
    /// and see another host name, so the values of runs move: from epoch 9. Before it,
    /// `guest.service_hostnames: true` turns it on. A system with `network: loopback` keeps the
    /// guest's one host name.
    pub service_hostnames: bool,
    /// The KVM engine's system-call clock (`hydo_kvm::syscalls`, Milestone 498, tentative
    /// number): every 64th system call of a stretch without a VM exit moves the guest's clock by
    /// 8 steps, so the guest's timer interrupt comes while a thread loops through system calls,
    /// and the guest kernel can give the CPU to another thread. Erlang's auxiliary thread loops
    /// like this while the schedulers wait for the CPU, so RabbitMQ never started on KVM. A run
    /// with such a stretch runs another way, and its values move: from epoch 10.
    /// `HYDO_KVM_SYSCALL_CLOCK` turns it on or off for any image.
    pub kvm_syscall_clock: bool,
    /// The Mac engine's system-call clock (`hydo_hvm::syscalls`, Milestone 507, tentative
    /// number): the KVM engine's clock above with a breakpoint at the guest kernel's vector for
    /// exceptions from user mode. Three RabbitMQ nodes ended as a SPIN on the Mac engine for
    /// the same reason. A run with a stretch of 64 system calls runs another way, and its values
    /// move: from epoch 10. `HVM_SYSCALL_CLOCK` turns it on or off for any image.
    pub hvm_syscall_clock: bool,
    /// The Mac and KVM engines boot the image with a guest kernel that has SYN cookies
    /// (`CONFIG_SYN_COOKIES`, Milestone 510, tentative number): `Image-explore-io-sc`,
    /// `Image-explore-netns-io-sc`, `Image-explore-containers-io-sc`, `bzImage-kvm-io-sc`,
    /// `bzImage-kvm-smp-io-sc`, `bzImage-kvm-containers-io-sc` and
    /// `bzImage-kvm-smp-containers-io-sc`. A listener with a backlog of 0 gets its connections
    /// only through SYN cookies, and RabbitMQ's stream replicas listen so: before, those kernels
    /// dropped every connection to them, and a stream never got its replicas (Milestone 498). A
    /// new kernel moves every fingerprint of the engine: from epoch 10. An image whose manifest
    /// says `guest.proc_io: false` keeps the kernels of epoch 6. hvx's guest kernel has always
    /// had SYN cookies.
    pub syn_cookies: bool,
    /// What an absent `guest.container_sysctls` means: the host controller sets the two kernel
    /// settings that Docker sets in every container's network namespace in each service's
    /// network namespace (`network: bridge`), or in the guest's (`network: loopback`), before the
    /// services start: `net.ipv4.ip_unprivileged_port_start=0`, so a program that runs as a user
    /// that is not root may listen on a port below 1024, and `net.ipv4.ping_group_range=0
    /// 2147483647`, so every user may send ICMP echo requests. Before, the guest kept the
    /// kernel's own values (1024, and no group), and LinkAce's Caddy, which runs as `www-data`,
    /// stopped with `listen tcp :80: bind: permission denied` (Milestone 512, tentative number).
    /// The writes are commands in the guest, so the values of runs move: from epoch 10. Before
    /// it, `guest.container_sysctls: true` turns it on.
    pub container_sysctls: bool,
    /// What an absent `guest.hostname_env` means: hydo-build writes each image service's
    /// launcher and `hydo-oci` helper so that the service's programs get the variable `HOSTNAME`
    /// with the host name they run under (`hostname`), as Docker gives every container, unless the
    /// image or the service's `env:` sets it. Before, the variable was missing, and a supervisord
    /// configuration that names `%(ENV_HOSTNAME)s` stopped (open items 249 and 279, Milestone
    /// 512, tentative number). The launcher is in the image, so the default waits for the next
    /// fingerprint epoch: from epoch 10. Before it, `guest.hostname_env: true` turns it on. It
    /// decides the bytes of a new image only.
    pub oci_hostname_env: bool,
    /// The loop clock of the Mac and KVM engines (Milestone 514, tentative number): when an
    /// engine ends a run as a SPIN with a thread that loops in user code without a system call,
    /// and names the loop's address, the host runs the schedule again with the address in
    /// `loop=`, and every 64th arrival there of a stretch without a VM exit moves the guest's
    /// clock. Log4j2's asynchronous logger, RocketMQ's `TimerFlushService` and MongoDB's
    /// `OplogWriter` loop like this while the threads they wait for need the CPU. Only runs that
    /// ended as a SPIN change: from epoch 10. `HYDO_LOOP_CLOCK` turns it on or off for any image.
    pub loop_clock: bool,
    /// The KVM engine keeps KVM's guest debugging on between its breakpoints (Milestone 515,
    /// tentative number), so that KVM never gives the guest the hardware's debug registers: the
    /// guest's accesses to them always exit to KVM, and its debug registers stay apart from the
    /// engine's breakpoints. DR6 then reads as KVM models it rather than as the host's CPU
    /// leaves it, which an image built before keeps: from epoch 10. `HYDO_KVM_GUEST_DEBUG`
    /// turns it on or off for any image.
    pub kvm_guest_debug: bool,
    /// The Mac engine boots the image with a guest kernel that has 48 bits of virtual address
    /// (`CONFIG_ARM64_VA_BITS_48`, Milestone 519, tentative number): the kernels of
    /// [`EpochDefaults::syn_cookies`] on arm64 carry both lines. With 39 bits, the default of 4
    /// KiB pages, a program had 512 GiB of address space, and TCMalloc, the allocator of MongoDB
    /// 8.0 and later, which places its memory at addresses up to 2^47, aborted it at its start
    /// with `MmapAligned() failed`. x86_64 guests have always had 47 bits for a program.
    pub arm64_va48: bool,
    /// The guest kernel boots with `norandmaps` on the Mac and KVM engines (Milestone 517,
    /// tentative number): a process's memory layout no longer follows the kernel's random
    /// numbers, which the timing of a run changes. So a loop of user code has the same address in
    /// a run with the loop clock's search and in the run again, and the eight Java virtual
    /// machines of Pulsar's boot spin at the same two addresses instead of eight. Every run's
    /// values move: from epoch 10.
    pub norandmaps: bool,
    /// The hvx engine reads a disk larger than 4 GiB from the image file as the guest touches
    /// it (`--disk-base on`, `HVX_SET_DISK_BASE`, Milestone 527, tentative number), instead of
    /// copying the image's bytes into every VM. The guest sees the same bytes at the same
    /// instruction, so no fingerprint should move, and a VM costs host memory only for the pages
    /// the guest reads or writes. It needs a module with Milestone 527 (else the engine copies
    /// as before). Keyed to the epoch 10, so that the main module's reload and the epoch's
    /// re-recording prove it on every recorded value at once. On x86_64 only, hvx's
    /// architecture.
    pub hvx_disk_base: bool,
    /// What `hydo explore` draws by default with the strategies `random` and `swarm`: every
    /// fault kind of the manifest's `faults:` list, pauses, clock jumps and one-way network
    /// faults among them, as `--new-faults` draws them (Milestone 530, tentative number). Before,
    /// those kinds came only with `--new-faults`, a separate random stream since Milestone 46, so
    /// that every seed kept its schedule; bug campaign T explored ten apps that list them and
    /// drew none (Milestone 521). Every seed of such a manifest draws another schedule, so the
    /// default waits for the next fingerprint epoch: from epoch 10. `--no-new-faults` draws as
    /// before.
    pub explore_new_faults: bool,
    /// A power cut carries the files of the run's folder (`/tmp/hydo`) that the test's commands
    /// name (Milestone 528, tentative number): `hydo build` writes their names into
    /// `/etc/hydo/carry`, the host controller reads them at the cut, and the recovery boot's
    /// checks find them as the first boot left them. Before, a check that read a sign-in or a
    /// token that a `first_` command kept in `/tmp/hydo` found nothing after every power cut. The
    /// reads at the cut are in the control transcript of every run with a power cut of such a
    /// test: from epoch 10. Before it, `guest.files_after_cut: true` turns it on.
    pub files_after_cut: bool,
    /// The KVM engine's portable fingerprint reads the x87 pointers of a stale FXSAVE image as
    /// zeros too (Milestone 538, tentative number; `hydo_kvm::portable::stale_image_at`): a block
    /// that an FXSAVE wrote, whose MXCSR_MASK a later write covered, and whose x87 control word,
    /// tag byte, reserved byte, last opcode and top pointer bytes remain. glibc's lazy binding saves an FXSAVE image on the
    /// thread's stack, the stack's next frames cover its mask, and Intel's last-instruction
    /// pointer stays where AMD writes zeros. The voting app's .NET worker gave other
    /// fingerprints on Intel and AMD hosts by one such word. Data blocks of the same shape are
    /// in every guest's RAM, so every KVM run's value moves: from epoch 10.
    pub kvm_stale_fxsave: bool,
    /// hydo-build writes each image service's launcher and `hydo-oci` helper so that the
    /// service's own `/tmp` ([`EpochDefaults::oci_own_tmp`]) starts with the files of the
    /// image's `/tmp`, as a container's writable layer shows them. Before, the guest's empty
    /// folder hid them: Flagsmith's image keeps the folder `/tmp/prometheus`, and its setup
    /// stopped with `FileNotFoundError` (Milestone 543, tentative number). It decides the bytes
    /// of a new image only: from epoch 10.
    pub oci_tmp_copy_up: bool,
    /// hydo-build writes each image service's launcher so that a tmpfs with `copy_up` (the
    /// service's home, `/run`, `/var/tmp`) is an overlay on the image's folder, with its changes
    /// on the tmpfs, as Docker's writable layer is, when the guest kernel has overlayfs (the Mac
    /// and KVM kernels for containers; hvx's when the image carries its module). Before, the
    /// launcher copied the image's folder into the tmpfs, which holds at most half of the
    /// guest's RAM, and dropped the copy's errors: Joplin Server's home did not fit, and the
    /// server stopped at `mkdir` with ENOENT. Without overlayfs the launcher copies as before and
    /// stops with a message that names the folder when the tmpfs is full (Milestone 543,
    /// tentative number). It decides the bytes of a new image only: from epoch 10.
    pub oci_tmpfs_overlay: bool,
    /// The HYDO-CHECK line of a messages check with `claims.acked_outcome` says `unread:
    /// undecided` (Milestone 550, tentative number): an acknowledged operation whose read-back
    /// got no answer leaves the claim undecided, so the run does not pass, also when the
    /// read-back judged others. Before, the claim held with the others: Papra's power cuts lost
    /// documents whose reads got no answer, and the runs passed with "7 judged, 5 undecided"
    /// (bug campaign W). The line is in the image, so it decides the verdicts of a new image
    /// only: from epoch 11.
    pub acked_unread: bool,
    /// Every engine has overlayfs for an image whose image service has a tmpfs with `copy_up`
    /// ([`EpochDefaults::oci_tmpfs_overlay`]), so such an image behaves the same on all three
    /// (Milestone 547, tentative number). The x86_64 image carries the module
    /// `/lib/modules/overlay.ko`, which the launcher loads on hvx, whose guest kernel has
    /// overlayfs as a module. The Mac and KVM engines boot their kernels for containers, which
    /// have it built in. Before, hvx's image carried the module only for `writable: overlay`, and
    /// the Mac and KVM engines booted those kernels only for `writable: overlay`, `pid_namespace`
    /// or the services' own host names. So on hvx, and on a system with `network: loopback` on
    /// every engine, the launcher copied such a folder into RAM, and a home larger than 32 MiB
    /// stayed read-only (Joplin Server's case). It decides the bytes and the kernel of a new
    /// image only: from epoch 11.
    pub oci_overlayfs: bool,
    /// The `/etc/resolv.conf` that hydo writes ([`EpochDefaults::resolv_conf`]) names a
    /// nameserver, `127.0.0.11`, the address of Docker's embedded DNS server, as every
    /// container's file names one (Milestone 552, tentative number). Nothing answers there in the
    /// guest, so a name that `/etc/hosts` lacks still fails at once. Before, the file had only
    /// its options, and a resolver that needs a nameserver stopped: PgBouncer's libevent
    /// (`evdns_base_new failed`, then SIGSEGV) in Svix's Compose setup (bug campaign Y), and
    /// Zulip's puppet run needed a setting of its own. It decides the bytes of a new image only:
    /// from epoch 11.
    pub resolv_nameserver: bool,
    /// hydo-build sizes an x86_64 image's client partition (`client.partition: true`) from the
    /// file system's own room: its journal, inode tables and group metadata, and the tree's
    /// blocks with a tenth more and 1 MiB (`hydo_build::client::client_fit_mib`, Milestone 556,
    /// tentative number). Before, the size was 1.3 times the tree's `du -sm` in steps of 16 MiB,
    /// which counted no journal: 16 MiB held a file of at most 10.75 MiB, and bug campaign Z's
    /// static Go client of 12 MiB failed the build. Before this epoch an image keeps the old size
    /// and is made again at the new one only when its tree does not fit (a build that failed
    /// before). The partition's size is in the image, so it decides the bytes of a new image
    /// only: from epoch 12.
    pub client_fit: bool,
    /// The host controller starts the services of a run of `start_after: started` one after
    /// another, each [`START_SETTLE_MS`] after the one before it, instead of at the same instant
    /// (Milestone 556, tentative number). Docker starts its containers in turn, and each takes a
    /// moment to start; three Dkron servers that hydo started at one instant each joined the
    /// others before it listened for their joins, and none bootstrapped the cluster. The waits
    /// are commands in the guest, so the values of such runs move: from epoch 12. From the same
    /// epoch `hydo compose` gives the nodes of one cluster `start_after: started`.
    pub start_settle: bool,
    /// The KVM engine's loop clock has room for three addresses of one process (Milestone 557,
    /// tentative number). KVM gives the engine four debug registers: the system-call clock takes
    /// one, the context switch one, and two were left for the addresses of `loop=` that the
    /// running process maps. A process with three loops, such as a Java virtual machine whose
    /// threads spin at once on four vCPUs, got no count at its third, and the run ended as a SPIN
    /// at an address that `loop=` named (bug campaign AA's Kestra). When the running process maps
    /// more addresses than fit beside the context switch's breakpoint, its addresses take that
    /// register too, and the engine chooses again at the process's next exit or system call. A
    /// run with such a process runs another way, so its values move: from epoch 12.
    /// `HYDO_KVM_LOOP_ROOM` turns it on or off for any image.
    pub kvm_loop_room: bool,
    /// After a verdict that is not OK, the host controller reads the start of each service's log
    /// too, and the lines between its start and its end that name an error, not only its end
    /// (Milestone 558, tentative number). OpnForm's worker wrote 826 KB of telemetry's DNS errors
    /// after its failed jobs, so the end that the run kept lost them. The reads are commands in
    /// the guest after the verdict, so the values (`fp=`, `ctl=`) of such runs move: from epoch
    /// 12.
    pub log_head: bool,
    /// `hydo explore` with the strategy `random` makes every
    /// [`EXPLORE_RACES_EVERY`]-th seed a schedule of `--strategy races` (Milestone 565, tentative
    /// number; docs/design/race-finder.md): no fault, lockstep slots on the services' ports and
    /// as many commands at once as the plan allows, so an exploration finds races between
    /// requests without the option. Bug campaigns Y, AA and AB found such races only with test
    /// clients that sent bursts. Those seeds draw other schedules, so the default waits for the
    /// next fingerprint epoch: from epoch 12. `--races-every N` sets the share for any image,
    /// and `--races-every 0` turns it off.
    pub explore_races: bool,
    /// `hydo onboard --auto` writes the retry tester's lines into the plan of hydo-drive
    /// (Milestone 566, tentative number): an HTTP resource whose write creates and carries a key
    /// (the app's idempotency header, or a key field of its body) gets `retry 60 4`, and the
    /// messages check claims `effects: at-most-one`. The read-back then sends each write without
    /// a clear answer again with the same key, which adds requests to a run, so the values of
    /// such a folder's runs move: from epoch 12. `hydo onboard --auto --retries` (or
    /// `HYDO_AUTO_RETRIES=1`) turns it on before.
    pub drive_retries: bool,
    /// The KVM engine offers its clock page, and an image boots the KVM guest kernels that use
    /// it (`bzImage-kvm-io-sc-pv` and the three others, Milestone 564, tentative number;
    /// docs/design/kvm-engine.md, "The clock page"). The guest reads the engine's clock from a
    /// page of its memory and counts its system calls there, and the engine counts each read as
    /// an exit at the next real one. Before, each read was an exit of its own and each system
    /// call a breakpoint's stop: on GitHub's runners about two fifths of an exploration's host
    /// time. The guest sees the same clock values, but its interrupts come at other
    /// instructions and the kernel is another, so every KVM value moves: from epoch 12.
    /// `HYDO_KVM_CLOCK_PAGE` turns the engine's offer on or off for any image. Where the page is
    /// offered, the engine also offers the console's strings (Milestone 569, tentative number):
    /// the guest's 8250 driver hands a whole string of the console to the engine through the
    /// page, one exit instead of one or more for each byte; `HYDO_KVM_CONSOLE_STRINGS` turns that
    /// offer on or off.
    pub kvm_clock_page: bool,
    /// The Mac engine's system-call clock stops the guest at the kernel's call of `el0_svc`,
    /// which only system calls reach, instead of at the vector for exceptions from user mode,
    /// which page faults reach too (Milestone 572, tentative number). Most of the stops at the
    /// vector were no system calls, and each stop is a trip to the engine. An event of the clock
    /// leaves the guest a few instructions later in the kernel's entry, so the values of a run
    /// with an event move: from epoch 12. `HYDO_HVM_SVC_CALL` turns it on or off for any image.
    pub hvm_svc_call: bool,
    /// The Mac engine's clock page and console strings (Milestone 574, tentative number): an
    /// arm64 image names the guest kernels with the clock page (`Image-explore-io-sc-pv` and its
    /// two twins, [`crate::kernels`]), and the engine offers the page to them. The guest then
    /// reads the clock and counts its system calls in a page of its memory, with the values of
    /// reads that exit, and its 8250 driver moves the console's strings and typed input through
    /// the same page, one exit for each. The kernel is another build and the guest makes other
    /// exits, so every Mac value moves: from epoch 12. `HYDO_HVM_CLOCK_PAGE=0` turns the engine's
    /// offer off.
    pub hvm_clock_page: bool,
}

/// The share of `hydo explore`'s seeds that look for races by default
/// ([`EpochDefaults::explore_races`]): every 4th seed (Milestone 565, tentative number).
pub const EXPLORE_RACES_EVERY: u64 = 4;

/// How long the host controller lets a service of a run of `start_after: started` start before
/// it starts the next ([`EpochDefaults::start_settle`]): two of the readiness checks' one-second
/// polls.
pub const START_SETTLE_MS: u64 = 2000;

/// The guest's host name, which the guest kernel of `arch` gives itself (`uname -n`): `hvm` on
/// arm64 (the Mac engine's kernels set `CONFIG_DEFAULT_HOSTNAME`), and Linux's own default
/// `(none)` on x86_64 (the hvx and KVM engines). Nothing in the guest changes it.
pub fn guest_hostname(arch: &str) -> &'static str {
    if arch == "arm64" {
        "hvm"
    } else {
        "(none)"
    }
}

/// The address that hydo's `/etc/hosts` gives the guest's own host name
/// ([`EpochDefaults::hosts_own_name`]), as Debian gives a machine's name: a loopback address,
/// which answers in the guest and in every service's network namespace.
pub const OWN_NAME_ADDR: &str = "127.0.1.1";

/// The `/etc/hosts` line that names the guest's host name on every engine (`127.0.1.1 hvm
/// (none)`), as `hydo compose` writes it into the manifest's own `/etc/hosts` (Milestone 482,
/// tentative number): an import does not know the engine it will run on.
pub fn own_name_line_all() -> String {
    format!(
        "{OWN_NAME_ADDR} {} {}\n",
        guest_hostname("arm64"),
        guest_hostname("x86_64")
    )
}

/// Whether the text of an `/etc/hosts` names `name` on a line that is not a comment.
pub fn hosts_names(text: &str, name: &str) -> bool {
    text.lines().any(|l| {
        let l = l.split('#').next().unwrap_or("");
        l.split_whitespace().skip(1).any(|w| w == name)
    })
}

/// The `PATH` that `guest.path` gives the project's commands: busybox's own default.
pub const COMMAND_PATH: &str = "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin";

/// The defaults of an image built at `epoch` for `arch` (`x86_64` or `arm64`).
pub fn defaults(epoch: u64, arch: &str) -> EpochDefaults {
    let two = epoch >= 2;
    EpochDefaults {
        cpu_cache: two && arch == "x86_64",
        kvm_full_state: two,
        kvm_stale_events: !two,
        cgroups: epoch >= 3,
        regressions_in_image: epoch < 4,
        cgroup2: epoch >= 4,
        disk_tree: epoch >= 4,
        ram_tree: epoch >= 4,
        oci_mounts_once: epoch >= 5,
        oci_own_tmp: epoch >= 5,
        exact_tick: epoch >= 5 && arch == "x86_64",
        cpio_hard_links: epoch >= 5,
        cpio_parallel_gzip: epoch >= 9 && arch == "arm64",
        oci_sys_rbind: epoch >= 5,
        pause_largest_session: epoch >= 5,
        command_path: epoch >= 6,
        outcomes_after_cut: epoch >= 6,
        proc_io: epoch >= 7,
        oci_dev_shm: epoch >= 8,
        oci_own_parent: epoch >= 8,
        violation_logs: epoch >= 8,
        resolv_conf: epoch >= 8,
        ready_as_user: epoch >= 8,
        oci_copy_up_once: epoch >= 8,
        oci_uid_root_group: epoch >= 8,
        kernel_of_services: epoch >= 8 || arch == "arm64",
        prompt_timer_irq: epoch >= 8,
        hvx_cmos_clock: epoch >= 9,
        hvx_ram_tree: epoch >= 9,
        kvm_portable_fp: epoch >= 9,
        hvx_exit_tick: epoch >= 9,
        hosts_own_name: epoch >= 9,
        service_hostnames: epoch >= 9,
        kvm_syscall_clock: epoch >= 10,
        hvm_syscall_clock: epoch >= 10,
        syn_cookies: epoch >= 10,
        container_sysctls: epoch >= 10,
        oci_hostname_env: epoch >= 10,
        loop_clock: epoch >= 10,
        kvm_guest_debug: epoch >= 10,
        arm64_va48: arch == "arm64" && epoch >= 10,
        norandmaps: epoch >= 10,
        hvx_disk_base: epoch >= 10 && arch == "x86_64",
        explore_new_faults: epoch >= 10,
        files_after_cut: epoch >= 10,
        kvm_stale_fxsave: epoch >= 10,
        oci_tmp_copy_up: epoch >= 10,
        oci_tmpfs_overlay: epoch >= 10,
        acked_unread: epoch >= 11,
        oci_overlayfs: epoch >= 11,
        resolv_nameserver: epoch >= 11,
        client_fit: epoch >= 12,
        start_settle: epoch >= 12,
        kvm_loop_room: epoch >= 12,
        log_head: epoch >= 12,
        explore_races: epoch >= 12,
        drive_retries: epoch >= 12,
        kvm_clock_page: epoch >= 12,
        hvm_svc_call: epoch >= 12,
        hvm_clock_page: epoch >= 12,
    }
}

/// The image record's path inside the image's root (without the leading slash).
pub const RECORD_PATH: &str = "etc/hydo/image.json";

/// The names in the run's folder (`/tmp/hydo`) that a power cut carries into the recovery boot,
/// one per line, inside the image's root (Milestone 528, tentative number;
/// [`EpochDefaults::files_after_cut`]). An image without the file carries none of them.
pub const CARRY_PATH: &str = "etc/hydo/carry";

/// The hydo version this crate is built with (the workspace version, `hydo/VERSION`).
pub fn hydo_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// The commit this hydo is built from (build.rs: `hydo/COMMIT`, else git), if known.
pub fn hydo_commit() -> Option<&'static str> {
    Some(env!("BUILT_FROM_COMMIT")).filter(|s| !s.is_empty())
}

/// The version field of both records: always 1.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct V1;

impl Serialize for V1 {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_u64(1)
    }
}

impl<'de> Deserialize<'de> for V1 {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<V1, D::Error> {
        let n = u64::deserialize(d)?;
        if n == 1 {
            Ok(V1)
        } else {
            Err(serde::de::Error::custom(format!(
                "image record version {n}, this hydo reads version 1 (a newer hydo wrote it)"
            )))
        }
    }
}

impl JsonSchema for V1 {
    fn schema_name() -> Cow<'static, str> {
        "Version1".into()
    }
    fn inline_schema() -> bool {
        true
    }
    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        schemars::json_schema!({"type": "integer", "const": 1})
    }
}

macro_rules! tag {
    ($name:ident, $lit:literal) => {
        #[doc = concat!("The `type` of this record: always `\"", $lit, "\"`.")]
        #[derive(
            Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema,
        )]
        pub enum $name {
            #[default]
            #[serde(rename = $lit)]
            Tag,
        }
    };
}

tag!(ImageType, "image");
tag!(BuildType, "build");

/// The guest kernel an image was built for.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Kernel {
    /// The kernel's file name as hydo ships it (`bzImage`, `Image-explore`, `Image-explore-netns`).
    pub file: String,
    /// SHA-256 of the kernel file: the identity a run looks the kernel up by.
    pub sha256: String,
    /// The Linux version, for people (`6.6.35`).
    pub version: String,
    /// The kernel command line hydo boots an agent image with, for people (the engine is the
    /// authority; the hvx engine adds `hydo.hc=1` when the module offers the host-call port).
    pub cmdline: String,
}

/// A file by name and sha256.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FileRef {
    pub file: String,
    pub sha256: String,
}

/// `/etc/hydo/image.json`: what an image needs from the hydo that runs it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ImageRecord {
    pub v: V1,
    #[serde(rename = "type")]
    pub ty: ImageType,
    /// `x86_64` or `arm64`.
    pub arch: String,
    /// The fingerprint epoch of the hydo that built the image ([`EPOCH`]).
    pub epoch: u64,
    pub kernel: Kernel,
    /// x86_64: the initramfs the kernel starts first (it mounts the image's root and starts the
    /// agent); arm64 images are their own initramfs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initrd: Option<FileRef>,
    /// The guest kernel variant the manifest asked for with `guest.kernel` (Milestone 256):
    /// `containers`, a kernel with what containers and Kubernetes need, on the Mac and KVM
    /// engines (`hydo_image::kernels::CONTAINERS`). Absent: the kernel of the image's epoch. On
    /// arm64 `kernel` names the variant's file too; on x86_64 `kernel` names hvx's kernel, which
    /// has those options already, and the KVM engine picks its build of the variant by this
    /// field. An image without the key has no field, so its record keeps its bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kernel_variant: Option<String>,
    /// `false` when the manifest says `guest.proc_io: false` (Milestone 376): the image boots the
    /// Mac and KVM guest kernels of the fingerprint epoch 6, without `/proc/<pid>/io`, though it
    /// was built at epoch 7 or later. On arm64 `kernel` names that kernel too; on x86_64 the KVM
    /// engine picks its build by this field. Absent: what the image's epoch means
    /// ([`EpochDefaults::proc_io`]). An image without the key has no field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proc_io: Option<bool>,
}

impl ImageRecord {
    /// Whether the Mac and KVM engines boot this image with a guest kernel that has
    /// `/proc/<pid>/io`: from the fingerprint epoch 7, unless the record says `proc_io: false`.
    pub fn proc_io(&self) -> bool {
        defaults(self.epoch, &self.arch).proc_io && self.proc_io != Some(false)
    }
}

/// The hydo that built an image.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Hydo {
    pub version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
}

/// The manifest an image was built from.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Manifest {
    /// The path as given to `hydo build`.
    pub path: String,
    /// SHA-256 of that file.
    pub sha256: String,
}

/// A service built from a Docker/OCI image (`services[].image:`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ServiceImage {
    /// The service's name.
    pub service: String,
    /// The image reference as the manifest gives it.
    pub image: String,
    /// The image manifest's digest (`sha256:...`), when the image was read by one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub digest: Option<String>,
    /// The image configuration's digest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config_digest: Option<String>,
}

/// `<image file>.json`: how and from what an image was built (written by `hydo build`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct BuildRecord {
    pub v: V1,
    #[serde(rename = "type")]
    pub ty: BuildType,
    /// The image file (an x86_64 `*-disk.img`, an arm64 `*.cpio.gz`).
    pub image: FileRef,
    /// arm64: the data disk next to the initramfs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disk: Option<FileRef>,
    /// The record inside the image.
    pub record: ImageRecord,
    pub hydo: Hydo,
    pub manifest: Manifest,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub services: Vec<ServiceImage>,
}

/// Either record (the schema's root).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum AnyV1 {
    Image(Box<ImageRecord>),
    Build(Box<BuildRecord>),
}

/// The JSON Schema of both records (the committed copy is `hydo/schema/image-v1.json`).
pub fn schema() -> Value {
    let s = schemars::generate::SchemaSettings::draft2020_12()
        .into_generator()
        .into_root_schema_for::<AnyV1>();
    let mut v = serde_json::to_value(s).expect("a schema serializes");
    if let Some(o) = v.as_object_mut() {
        o.insert(
            "title".into(),
            Value::String("hydo image records, version 1".into()),
        );
    }
    v
}

fn sorted(v: Value) -> Value {
    match v {
        Value::Object(m) => {
            let mut kv: Vec<(String, Value)> = m.into_iter().collect();
            kv.sort_by(|a, b| a.0.cmp(&b.0));
            let mut o = Map::new();
            for (k, x) in kv {
                o.insert(k, sorted(x));
            }
            Value::Object(o)
        }
        Value::Array(a) => Value::Array(a.into_iter().map(sorted).collect()),
        x => x,
    }
}

/// Canonical JSON: sorted keys, no spaces, one newline (the bytes of `/etc/hydo/image.json`).
pub fn canonical<T: Serialize>(rec: &T) -> String {
    let v = serde_json::to_value(rec).expect("an image record serializes");
    let mut s = serde_json::to_string(&sorted(v)).expect("a value serializes");
    s.push('\n');
    s
}

/// An indented document and a newline (the bytes of `<image>.json`).
pub fn document<T: Serialize>(rec: &T) -> String {
    let mut s = serde_json::to_string_pretty(rec).expect("a build record serializes");
    s.push('\n');
    s
}

/// Read an image record (unknown fields ignored; another version or type refused).
pub fn parse_record(text: &str) -> Result<ImageRecord, String> {
    serde_json::from_str(text).map_err(|e| format!("/{RECORD_PATH}: {e}"))
}

/// Read a build record.
pub fn parse_build(text: &str) -> Result<BuildRecord, String> {
    serde_json::from_str(text).map_err(|e| e.to_string())
}

/// The build record's path for an image: the image's file name plus `.json`.
pub fn sidecar_path(image: &Path) -> PathBuf {
    let mut s = image.as_os_str().to_os_string();
    s.push(".json");
    PathBuf::from(s)
}

/// The build record next to an image, if there is a readable one.
pub fn read_sidecar(image: &Path) -> Option<BuildRecord> {
    let t = std::fs::read_to_string(sidecar_path(image)).ok()?;
    parse_build(&t).ok()
}

/// The file name suffix of an image's saved regressions ([`regressions_path`]).
pub const REGRESSIONS_SUFFIX: &str = ".regressions.json";

/// The `type` of a regressions file.
pub const REGRESSIONS_TYPE: &str = "regressions";

/// The saved regressions of an image built at epoch 4 or later (Milestone 269): the image's file
/// name plus `.regressions.json`. `hydo build` writes it when the plan has saved regressions (the
/// folder `regressions/` or `test.regressions`), and removes a stale one when it has none. The
/// host reads it to replay them (`hydo repro --regressions`, `hydo ci run`) and for the
/// composition that a `W=@<key>` names. Nothing of it reaches the guest, so the image's bytes do
/// not depend on the regressions.
pub fn regressions_path(image: &Path) -> PathBuf {
    let mut s = image.as_os_str().to_os_string();
    s.push(REGRESSIONS_SUFFIX);
    PathBuf::from(s)
}

/// The text of a regressions file, `{"regressions": [...], "type": "regressions", "v": 1}`:
/// indented, sorted keys, one newline. The entries are the plan meta's (hydo-manifest's
/// `expand`), as an image built before epoch 4 carried them in `/etc/hydo/compose.json`.
pub fn regressions_text(regressions: &[Value]) -> String {
    let doc = serde_json::json!({
        "regressions": regressions,
        "type": REGRESSIONS_TYPE,
        "v": VERSION,
    });
    let mut s = serde_json::to_string_pretty(&sorted(doc)).expect("a value serializes");
    s.push('\n');
    s
}

/// The entries of a regressions file (another version or type is refused).
pub fn parse_regressions(text: &str) -> Result<Vec<Value>, String> {
    let v: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    if v.get("v") != Some(&Value::from(VERSION))
        || v.get("type") != Some(&Value::from(REGRESSIONS_TYPE))
    {
        return Err(format!(
            "not a regressions file of version {VERSION} (\"type\": \"{REGRESSIONS_TYPE}\")"
        ));
    }
    match v.get("regressions") {
        Some(Value::Array(a)) => Ok(a.clone()),
        _ => Err("\"regressions\" must be a list".into()),
    }
}

/// The saved regressions beside `image`; `Ok(None)` when there is no such file.
pub fn read_regressions(image: &Path) -> Result<Option<Vec<Value>>, String> {
    let p = regressions_path(image);
    match std::fs::read_to_string(&p) {
        Ok(t) => parse_regressions(&t)
            .map(Some)
            .map_err(|e| format!("{}: {e}", p.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", p.display())),
    }
}

/// How a recorded run compares with a run of this hydo ([`comparable`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Compare {
    /// The same epoch: the fingerprints must be equal.
    Fingerprints,
    /// Another epoch: only the verdicts can be compared.
    Verdicts { recorded: u64, now: u64 },
}

/// How a run recorded at `recorded` (None: before M155, [`EPOCH_BEFORE_RECORDS`]) compares with
/// a run of this hydo.
pub fn comparable(recorded: Option<u64>) -> Compare {
    let r = recorded.unwrap_or(EPOCH_BEFORE_RECORDS);
    if r == EPOCH {
        Compare::Fingerprints
    } else {
        Compare::Verdicts {
            recorded: r,
            now: EPOCH,
        }
    }
}

/// The plain sentence `hydo repro` prints when the epochs differ.
pub fn other_epoch_note(recorded: u64, now: u64) -> String {
    format!(
        "the recorded fingerprints are from fingerprint epoch {recorded} and this hydo ({}) is at \
         epoch {now}: fingerprints from another epoch are not comparable, so the verdicts are \
         compared instead",
        hydo_version()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_sorts_and_reads_back() {
        let r = kernels::record_for("x86_64", false);
        let t = canonical(&r);
        assert!(t.starts_with(&format!(
            "{{\"arch\":\"x86_64\",\"epoch\":{EPOCH},\"initrd\":{{"
        )));
        assert!(t.ends_with("}\n") && !t.contains(": "));
        assert_eq!(parse_record(&t).unwrap(), r);
        let mut v: Value = serde_json::from_str(&t).unwrap();
        v["new_field"] = Value::Bool(true);
        assert_eq!(
            parse_record(&v.to_string()).unwrap(),
            r,
            "unknown fields ignored"
        );
        v["v"] = 2.into();
        assert!(parse_record(&v.to_string())
            .unwrap_err()
            .contains("version 2"));
    }

    #[test]
    fn epochs() {
        // a run without an epoch is from epoch 1, before this hydo's epoch (4 since M269)
        assert_eq!(
            comparable(None),
            Compare::Verdicts {
                recorded: EPOCH_BEFORE_RECORDS,
                now: EPOCH
            }
        );
        assert_eq!(comparable(Some(EPOCH)), Compare::Fingerprints);
        assert_eq!(
            comparable(Some(EPOCH + 1)),
            Compare::Verdicts {
                recorded: EPOCH + 1,
                now: EPOCH
            }
        );
        assert!(other_epoch_note(1, 2).contains("not comparable"));
    }

    #[test]
    fn epoch_defaults() {
        // an image built at epoch 1 keeps every default it was built with (M204)
        let one = defaults(1, "x86_64");
        assert!(!one.cpu_cache && !one.kvm_full_state && one.kvm_stale_events);
        assert!(!one.cgroups);
        let two = defaults(2, "x86_64");
        assert!(two.cpu_cache && two.kvm_full_state && !two.kvm_stale_events && !two.cgroups);
        // arm64 has no CPUID
        assert!(!defaults(2, "arm64").cpu_cache);
        // epoch 3 (M234): the Mac and KVM guest kernels with cgroups; the rest as at epoch 2
        let three = defaults(3, "x86_64");
        assert_eq!(
            three,
            EpochDefaults {
                cgroups: true,
                ..two
            }
        );
        assert!(defaults(3, "arm64").cgroups);
        assert!(one.regressions_in_image && two.regressions_in_image);
        assert!(three.regressions_in_image);
        assert!(!one.cgroup2 && !two.cgroup2 && !three.cgroup2);
        assert!(!one.disk_tree && !two.disk_tree && !three.disk_tree);
        assert!(!one.ram_tree && !two.ram_tree && !three.ram_tree);
        // epoch 4 (M269, M283, M290, M294): the saved regressions beside the image, cgroup2
        // mounted at every boot, and the disks' and RAM's tree hashes; the rest as at epoch 3
        let four = defaults(4, "x86_64");
        assert_eq!(
            four,
            EpochDefaults {
                regressions_in_image: false,
                cgroup2: true,
                disk_tree: true,
                ram_tree: true,
                ..three
            }
        );
        assert!(defaults(4, "arm64").disk_tree);
        assert!(defaults(4, "arm64").ram_tree);
        assert!(defaults(4, "arm64").cgroup2);
        assert!(!defaults(4, "arm64").regressions_in_image);
        assert!(!one.oci_mounts_once && !two.oci_mounts_once && !three.oci_mounts_once);
        assert!(!four.oci_mounts_once);
        assert!(!one.oci_own_tmp && !two.oci_own_tmp && !three.oci_own_tmp && !four.oci_own_tmp);
        // epoch 5 (M317, M323): the image services' launchers mount the system folders once, and
        // hvx's guest keeps time with its TSC; the rest as at epoch 4
        assert!(!one.exact_tick && !two.exact_tick && !three.exact_tick && !four.exact_tick);
        for d in [one, two, three, four] {
            assert!(!d.cpio_hard_links && !d.oci_sys_rbind && !d.pause_largest_session);
        }
        let five = defaults(5, "x86_64");
        assert_eq!(
            five,
            EpochDefaults {
                oci_mounts_once: true,
                oci_own_tmp: true,
                exact_tick: true,
                cpio_hard_links: true,
                oci_sys_rbind: true,
                pause_largest_session: true,
                ..four
            }
        );
        assert!(defaults(5, "arm64").cpio_hard_links);
        assert!(defaults(5, "arm64").oci_mounts_once);
        assert!(defaults(5, "arm64").oci_own_tmp);
        // hvx runs x86_64 images only
        assert!(!defaults(5, "arm64").exact_tick);
        // Milestones 348 and 353: `guest.path` and `guest.outcomes_after_cut` are off at every
        // epoch up to 5, so an image built before epoch 6 keeps its runs
        for e in 1..=5 {
            for arch in ["x86_64", "arm64"] {
                assert!(!defaults(e, arch).command_path, "epoch {e} {arch}");
                assert!(!defaults(e, arch).outcomes_after_cut, "epoch {e} {arch}");
            }
        }
        // epoch 6 (M353): both on; the rest as at epoch 5
        let six = defaults(6, "x86_64");
        assert_eq!(
            six,
            EpochDefaults {
                command_path: true,
                outcomes_after_cut: true,
                ..five
            }
        );
        assert!(defaults(6, "arm64").command_path && defaults(6, "arm64").outcomes_after_cut);
        assert!(!defaults(6, "arm64").exact_tick);
        // Milestone 376: the Mac and KVM guest kernels with /proc/<pid>/io from epoch 7 only
        for e in 1..=6 {
            for arch in ["x86_64", "arm64"] {
                assert!(!defaults(e, arch).proc_io, "epoch {e} {arch}");
            }
        }
        let seven = defaults(7, "x86_64");
        assert_eq!(
            seven,
            EpochDefaults {
                proc_io: true,
                ..six
            }
        );
        assert!(defaults(7, "arm64").proc_io);
        // Milestone 424: the image services' own /dev/shm waits for the next epoch, and so do
        // (Milestone 428) their own parent process and the service logs after a failed verdict
        for e in 1..=7 {
            for arch in ["x86_64", "arm64"] {
                let d = defaults(e, arch);
                assert!(!d.oci_dev_shm, "epoch {e} {arch}");
                assert!(!d.oci_own_parent && !d.violation_logs, "epoch {e} {arch}");
                // Milestone 431: the guest's resolv.conf and the checks as the service's user
                assert!(!d.resolv_conf && !d.ready_as_user, "epoch {e} {arch}");
                // Milestone 447 (tentative number): a volume filled once, the group 0 of a
                // user id without a name
                assert!(
                    !d.oci_copy_up_once && !d.oci_uid_root_group,
                    "epoch {e} {arch}"
                );
                // the kernel choice from the image services: x86_64 from epoch 8, arm64 always
                assert_eq!(d.kernel_of_services, arch == "arm64", "epoch {e} {arch}");
                // Milestone 459 (tentative number): the Mac engine's starved timer interrupt
                // after one second, not one tick period
                assert!(!d.prompt_timer_irq, "epoch {e} {arch}");
            }
        }
        // Milestone 470 (tentative number): the hvx engine's CMOS clock and RAM tree wait for
        // the epoch 9
        for e in 1..=8 {
            for arch in ["x86_64", "arm64"] {
                let d = defaults(e, arch);
                assert!(!d.hvx_cmos_clock && !d.hvx_ram_tree, "epoch {e} {arch}");
                // Milestone 474 (tentative number): KVM's portable fingerprints too
                assert!(!d.kvm_portable_fp, "epoch {e} {arch}");
                // Milestone 476 (tentative number): the hvx engine's ticks at exits too
                assert!(!d.hvx_exit_tick, "epoch {e} {arch}");
                // Milestone 482 (tentative number): the own host name in /etc/hosts too
                assert!(!d.hosts_own_name, "epoch {e} {arch}");
                // Milestone 488 (tentative number): each service's own host name too
                assert!(!d.service_hostnames, "epoch {e} {arch}");
            }
        }
        // epoch 8 (Milestone 447, tentative number): every default that waited for it
        let eight = defaults(8, "x86_64");
        assert_eq!(
            eight,
            EpochDefaults {
                oci_dev_shm: true,
                oci_own_parent: true,
                violation_logs: true,
                resolv_conf: true,
                ready_as_user: true,
                oci_copy_up_once: true,
                oci_uid_root_group: true,
                kernel_of_services: true,
                prompt_timer_irq: true,
                ..seven
            }
        );
        assert_eq!(
            defaults(8, "arm64"),
            EpochDefaults {
                exact_tick: false,
                cpu_cache: false,
                ..eight
            }
        );
        // epoch 9 (Milestone 497, tentative number; the defaults of Milestones 470, 474, 476, 482
        // and 488): the hvx engine's CMOS clock, RAM tree and ticks at exits, the KVM engine's
        // portable fingerprints, and the host names; the rest as at epoch 8
        assert_eq!(
            defaults(9, "x86_64"),
            EpochDefaults {
                hvx_cmos_clock: true,
                hvx_ram_tree: true,
                kvm_portable_fp: true,
                hvx_exit_tick: true,
                hosts_own_name: true,
                service_hostnames: true,
                ..eight
            }
        );
        assert!(defaults(9, "arm64").hosts_own_name);
        assert!(defaults(9, "arm64").service_hostnames);
        // Milestone 498 (tentative number): the KVM engine's system-call clock waits for the
        // epoch 10
        for e in 1..=9 {
            assert!(!defaults(e, "x86_64").kvm_syscall_clock, "epoch {e}");
            // Milestone 507 (tentative number): the Mac engine's too
            assert!(!defaults(e, "arm64").hvm_syscall_clock, "epoch {e}");
            // Milestone 514 (tentative number): the host's runs again with loop= too
            assert!(!defaults(e, "x86_64").loop_clock, "epoch {e}");
            assert!(!defaults(e, "arm64").loop_clock, "epoch {e}");
            // Milestone 515 (tentative number): KVM's guest debugging on between breakpoints
            assert!(!defaults(e, "x86_64").kvm_guest_debug, "epoch {e}");
            // Milestone 517 (tentative number): and the guest kernels' fixed layout
            assert!(!defaults(e, "x86_64").norandmaps, "epoch {e}");
            // Milestone 530 (tentative number): and the explorer's draw of every listed kind
            for arch in ["x86_64", "arm64"] {
                assert!(!defaults(e, arch).explore_new_faults, "epoch {e} {arch}");
                // Milestone 543 (tentative number): and the image's files in the service's
                // own /tmp and under a tmpfs with copy_up
                let d = defaults(e, arch);
                assert!(
                    !d.oci_tmp_copy_up && !d.oci_tmpfs_overlay,
                    "epoch {e} {arch}"
                );
            }
            // Milestone 538 (tentative number): the portable view of stale FXSAVE images
            assert!(!defaults(e, "x86_64").kvm_stale_fxsave, "epoch {e}");
        }
        // Milestone 512 (tentative number): Docker's sysctls and the variable HOSTNAME wait for
        // the epoch 10
        for e in 1..=9 {
            for arch in ["x86_64", "arm64"] {
                let d = defaults(e, arch);
                assert!(
                    !d.container_sysctls && !d.oci_hostname_env,
                    "epoch {e} {arch}"
                );
            }
        }
        // epoch 12 (Milestone 578, tentative number): this hydo's
        for arch in ["x86_64", "arm64"] {
            assert_eq!(defaults(EPOCH, arch), defaults(12, arch), "{arch}");
        }
        assert_eq!(
            defaults(10, "x86_64"),
            EpochDefaults {
                kvm_syscall_clock: true,
                hvm_syscall_clock: true,
                syn_cookies: true,
                container_sysctls: true,
                oci_hostname_env: true,
                loop_clock: true,
                kvm_guest_debug: true,
                norandmaps: true,
                hvx_disk_base: true,
                explore_new_faults: true,
                files_after_cut: true,
                kvm_stale_fxsave: true,
                oci_tmp_copy_up: true,
                oci_tmpfs_overlay: true,
                ..defaults(9, "x86_64")
            }
        );
        // every key of the epoch 10 on arm64: the x86_64 ones and Milestone 519's 48-bit kernels
        assert_eq!(
            defaults(10, "arm64"),
            EpochDefaults {
                kvm_syscall_clock: true,
                hvm_syscall_clock: true,
                syn_cookies: true,
                container_sysctls: true,
                oci_hostname_env: true,
                loop_clock: true,
                kvm_guest_debug: true,
                arm64_va48: true,
                norandmaps: true,
                explore_new_faults: true,
                files_after_cut: true,
                kvm_stale_fxsave: true,
                oci_tmp_copy_up: true,
                oci_tmpfs_overlay: true,
                ..defaults(9, "arm64")
            }
        );
        // Milestone 510 (tentative number): the guest kernels with SYN cookies wait for the
        // epoch 10, on both architectures
        for arch in ["x86_64", "arm64"] {
            for e in 0..=9 {
                assert!(!defaults(e, arch).syn_cookies, "epoch {e} {arch}");
            }
            assert!(defaults(10, arch).syn_cookies, "{arch}");
            let d = defaults(10, arch);
            assert!(d.container_sysctls && d.oci_hostname_env, "{arch}");
            // Milestone 527 (tentative number): hvx's disks read from the image file too, on
            // x86_64 (hvx's architecture) only
            for e in 0..=9 {
                assert!(!defaults(e, arch).hvx_disk_base, "epoch {e} {arch}");
            }
            assert_eq!(defaults(10, arch).hvx_disk_base, arch == "x86_64");
        }
        // Milestones 547, 550 and 552 (tentative numbers): overlayfs on every engine for a
        // tmpfs with copy_up, an acknowledged operation without a final state that leaves the
        // claim undecided, and a nameserver in hydo's /etc/resolv.conf wait for the epoch 11,
        // its only three keys, on both architectures
        for arch in ["x86_64", "arm64"] {
            for e in 0..=10 {
                assert!(!defaults(e, arch).oci_overlayfs, "epoch {e} {arch}");
                assert!(!defaults(e, arch).acked_unread, "epoch {e} {arch}");
                assert!(!defaults(e, arch).resolv_nameserver, "epoch {e} {arch}");
            }
            assert_eq!(
                defaults(11, arch),
                EpochDefaults {
                    oci_overlayfs: true,
                    acked_unread: true,
                    resolv_nameserver: true,
                    ..defaults(10, arch)
                },
                "{arch}"
            );
        }
        // Milestone 556 (tentative number): the client partition sized from the file system's
        // room and the services of a run of `start_after: started` started in turn wait for the
        // epoch 12, on both architectures; and Milestone 557's (tentative number) room for three
        // loops of one process on KVM
        for arch in ["x86_64", "arm64"] {
            for e in 0..=11 {
                assert!(!defaults(e, arch).client_fit, "epoch {e} {arch}");
                assert!(!defaults(e, arch).start_settle, "epoch {e} {arch}");
                assert!(!defaults(e, arch).kvm_loop_room, "epoch {e} {arch}");
                assert!(!defaults(e, arch).log_head, "epoch {e} {arch}");
                // Milestone 565 (tentative number): and the explorer's seeds of races
                assert!(!defaults(e, arch).explore_races, "epoch {e} {arch}");
                assert!(!defaults(e, arch).drive_retries, "epoch {e} {arch}");
                assert!(!defaults(e, arch).kvm_clock_page, "epoch {e} {arch}");
                // Milestone 572 (tentative number): the Mac engine's breakpoint at el0_svc's call
                assert!(!defaults(e, arch).hvm_svc_call, "epoch {e} {arch}");
                // Milestone 574 (tentative number): the Mac engine's clock page
                assert!(!defaults(e, arch).hvm_clock_page, "epoch {e} {arch}");
            }
            assert_eq!(
                defaults(12, arch),
                EpochDefaults {
                    client_fit: true,
                    start_settle: true,
                    kvm_loop_room: true,
                    log_head: true,
                    explore_races: true,
                    drive_retries: true,
                    kvm_clock_page: true,
                    hvm_svc_call: true,
                    hvm_clock_page: true,
                    ..defaults(11, arch)
                },
                "{arch}"
            );
        }
        // Milestone 519 (tentative number): 48 bits of virtual address in the Mac engine's guest
        // kernels, the same kernels as the SYN cookies; x86_64 guests always had 47 bits
        for e in 0..=12 {
            assert!(!defaults(e, "x86_64").arm64_va48, "epoch {e}");
            assert_eq!(
                defaults(e, "arm64").arm64_va48,
                defaults(e, "arm64").syn_cookies,
                "epoch {e}"
            );
        }
        assert!(!defaults(9, "arm64").arm64_va48);
        assert!(defaults(10, "arm64").arm64_va48);
    }

    /// Milestone 482 (tentative number): the guest's host name of each architecture, and the
    /// line that names both.
    #[test]
    fn the_guests_own_host_name() {
        assert_eq!(guest_hostname("arm64"), "hvm");
        assert_eq!(guest_hostname("x86_64"), "(none)");
        assert_eq!(own_name_line_all(), "127.0.1.1 hvm (none)\n");
        let h = "127.0.0.1 localhost\n# hvm\n10.89.0.11 kafka\n";
        assert!(!hosts_names(h, "hvm"));
        assert!(hosts_names(h, "kafka") && !hosts_names(h, "10.89.0.11"));
        let h = format!("{h}{}", own_name_line_all());
        assert!(hosts_names(&h, "hvm") && hosts_names(&h, "(none)"));
    }

    /// Milestone 473 (tentative number): the parallel gzip of the arm64 initramfs waits for the
    /// epoch 9, and an x86_64 image (a disk, no initramfs) never takes it.
    #[test]
    fn the_parallel_initramfs_waits_for_the_epoch_9() {
        for e in 1..=8 {
            assert!(!defaults(e, "arm64").cpio_parallel_gzip, "epoch {e}");
        }
        assert!(defaults(EPOCH, "arm64").cpio_parallel_gzip);
        assert!(defaults(9, "arm64").cpio_parallel_gzip);
        assert!(!defaults(9, "x86_64").cpio_parallel_gzip);
    }

    #[test]
    fn regressions_files() {
        let img = Path::new("b/explore-ob-redis-disk.img");
        assert_eq!(
            regressions_path(img),
            PathBuf::from("b/explore-ob-redis-disk.img.regressions.json")
        );
        let regs = vec![serde_json::json!({
            "name": "lost", "schedule": "disk=none | run C=3", "expect": "violation"
        })];
        let t = regressions_text(&regs);
        assert!(
            t.starts_with("{\n  \"regressions\": [\n") && t.ends_with("}\n"),
            "{t}"
        );
        assert!(t.contains("\"type\": \"regressions\"") && t.contains("\"v\": 1"));
        assert_eq!(parse_regressions(&t).unwrap(), regs);
        assert!(parse_regressions(&regressions_text(&[]))
            .unwrap()
            .is_empty());
        let newer = "{\"v\": 2, \"type\": \"regressions\", \"regressions\": []}";
        assert!(parse_regressions(newer).unwrap_err().contains("version 1"));
        assert!(parse_regressions("{\"v\": 1, \"type\": \"build\"}").is_err());
    }

    #[test]
    fn sidecar_names() {
        assert_eq!(
            sidecar_path(Path::new("b/explore-ob-redis-disk.img")),
            PathBuf::from("b/explore-ob-redis-disk.img.json")
        );
    }
}
