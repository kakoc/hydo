//! What the controller needs to know about a project: the core project model (services,
//! provisioning, the workload, invariants, knobs, the data disk and the clock) with the defaults
//! the shell init gets from `/etc/hydo/manifest.sh`.
//!
//! [`Plan::from_manifest`] reads a validated manifest (`hydo_manifest`, M114) the way hydo-build's
//! `compile_shell` writes manifest.sh (hydo/crates/hydo-build/src/shell.rs): the same defaults
//! (ready_timeout 120, workload.timeout 300, data.mount `rw`, clock_start 1767225600, an
//! invariant's msg = its id and `final` = no `every`), the workload's process name for `pgrep`
//! (workload.process, else the first word of workload.run without its directory), and an image
//! service's command `/etc/hydo/oci/<name>/run`. A manifest that needs an init extension is
//! refused with the seam that will drive it ([`crate::seams`]).
//!
//! [`Layout`] is where an agent image keeps the files the shell init used: the busybox, the
//! project's prelude, the run directory and the data disk. hydo-build's agent images (step B3)
//! must keep these paths, or give the controller another layout.

use crate::seams::Unsupported;
use hydo_manifest::py;
use hydo_manifest::{Manifest, Restart};
use serde_json::Value;

/// Paths inside the guest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    /// The static busybox every shell command runs under (`$BB`).
    pub busybox: String,
    /// The project's environment and shell helpers, sourced by every manifest command.
    pub prelude: String,
    /// The run directory (`$H`): service logs, the acked/outcomes/failed files.
    pub dir: String,
    /// The data disk's partition, its mount point and its file system.
    pub data_dev: String,
    pub data_dir: String,
    pub data_fstype: String,
    /// The image's pinned tools (manifest.sh's HYDO_TC, HYDO_IP and HYDO_IPT; "" = not in the
    /// image). They are image facts: [`Plan::from_manifest`] fills hydo-build's `--print-shell`
    /// placeholders when the manifest's faults need the tool, and the engine side (step C1)
    /// gives the image's real paths. NET-FAULTS, NET-NAMESPACES and FREEZE run them through
    /// `run` (docs/HISTORY.md M124).
    pub tc: String,
    pub ip: String,
    pub iptables: String,
    /// The musl strerror table of the image's busybox, for the words busybox `mount` would print
    /// when the data disk cannot be mounted (an image fact like the tools; [`crate::busybox`],
    /// M131). The default is musl 1.2.x's; `agent::plan_of_image` reads the image's busybox.
    pub strerror: crate::busybox::Strerror,
    /// The client partition (`client.partition: true`, Milestone 409): its device, mounted
    /// read-only on `/hydo` at every boot before the data disk ("" = none; an image fact, from
    /// the image's `/etc/hydo/client`).
    pub client_dev: String,
}

/// hydo-build's `--print-shell` placeholders for the pinned tools (`print_shell_tools`).
pub const TC_PLACEHOLDER: &str = "/nix/store/...-iproute2/bin/tc";
pub const IP_PLACEHOLDER: &str = "/nix/store/...-iproute2/bin/ip";
pub const IPTABLES_PLACEHOLDER: &str = "/nix/store/...-iptables/bin/iptables-legacy";
/// manifest.sh's HYDO_NET_GW (hydo-build shell.rs `NET_GW`): the bridge's own address.
pub const NET_GW: &str = "10.89.0.1";

impl Default for Layout {
    fn default() -> Layout {
        Layout {
            busybox: "/bin/busybox".into(),
            prelude: "/etc/hydo/prelude.sh".into(),
            dir: "/tmp/hydo".into(),
            data_dev: "/dev/vda2".into(),
            data_dir: "/data".into(),
            data_fstype: "ext4".into(),
            tc: String::new(),
            ip: String::new(),
            iptables: String::new(),
            strerror: crate::busybox::Strerror::default(),
            client_dev: String::new(),
        }
    }
}

impl Layout {
    pub fn acked(&self) -> String {
        format!("{}/acked", self.dir)
    }
    pub fn outcomes(&self) -> String {
        format!("{}/outcomes", self.dir)
    }
    pub fn failed(&self) -> String {
        format!("{}/failed", self.dir)
    }
    pub fn log_of(&self, svc: &str) -> String {
        format!("{}/{svc}.log", self.dir)
    }
}

/// One service, as manifest.sh describes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanService {
    pub name: String,
    /// The shell command (`exec`ed by `sh -c`).
    pub cmd: String,
    /// The setup command ("" = none).
    pub setup: String,
    /// The readiness command.
    pub ready: String,
    /// How many readiness polls, one per second (ready_timeout).
    pub timeout: i64,
    /// `ready_while_output:` (Milestone 437, tentative number): seconds that the readiness check
    /// may go on past `timeout` while the service's output still grows (a first start's
    /// migrations), a minute at a time; 0 = none.
    pub ready_more: i64,
    /// The service's port ("" = none).
    pub port: String,
    /// Started again in the recovery boot after a power cut (`recovery:`, default true).
    pub recovery: bool,
    /// The service's `addr:` ("" = none): link faults (hydo-init-links.sh), the freeze's pair,
    /// and its namespace's address with `network: bridge`.
    pub addr: String,
    /// `restart:` (M134): what the controller does when the service's process ends by itself
    /// while the test runs (`schedule/restart.rs`). The shell init has no such key; `no`, the
    /// default, is its behaviour.
    pub restart: Restart,
    /// `restart_may_fail:` (M136): the restart at the heal may fail; the run then goes on without
    /// the workload's retry, and without a power cut ends in ERROR naming the service
    /// (`schedule.rs` `restart_dead`; MANIFEST.md "A restart after the faults that may fail").
    pub restart_may_fail: bool,
    /// `start_after: started`: the service starts once every service before it was started,
    /// without waiting for their readiness checks (`schedule.rs` `start_all`); false (`ready`,
    /// the default): once every service before it is ready.
    pub start_after_started: bool,
    /// The service's own log files besides its output (`logs:`, then `errors.files`), absolute
    /// paths or shell patterns: the diagnosis and `hydo inspect logs` read their tails.
    pub logs: Vec<String>,
    /// `version:` (Milestone 238): the name of the version `cmd`, `setup` and `ready` run ("" =
    /// the service has no other versions).
    pub version: String,
    /// `versions:`: the other versions an upgrade (`U=`) can switch the service to, each with its
    /// commands (a missing one is the service's own).
    pub versions: Vec<PlanVersion>,
    /// `compare:` (Milestone 298): the command that prints the state the service stored, run
    /// after the verdict for `hydo compare-versions` (`schedule/dump.rs`); "" = none.
    pub compare: String,
    /// `clock: own` (Milestone 372): the service runs under `/bin/hydo-clock`, so that
    /// `T=<svc>@<at>:<change>` moves its wall clock alone (`docs/design/service-clocks.md`).
    pub own_clock: bool,
    /// `ulimits:` (Milestone 428): the shell text that sets the service's resource limits
    /// before its process's `exec` (`hydo_manifest::ulimits::shell`); "" = none.
    pub ulimits: String,
    /// `sysctls:` (Milestone 512, tentative number): the service's kernel settings, which
    /// `schedule/netns.rs` writes before the services start (`hydo_manifest::sysctls`).
    pub sysctls: Vec<hydo_manifest::sysctls::Setting>,
    /// The service's own host name with [`Plan::service_hostnames`] (Milestone 488, tentative
    /// number): its `hostname:`, else its name.
    pub hostname: String,
    /// `depends_on:` as written (Milestone 513, tentative number); None when the key is absent.
    /// A restart waits for its readiness check until no service it needs is paused
    /// (`schedule.rs` `needs`): these services, or every service before it in the start order
    /// when no service of the plan has the key.
    pub depends_on: Option<Vec<String>>,
    /// Milestone 526 (tentative number): the other services that its commands and its
    /// environment name as a host (their names, host names or addresses, or `127.0.0.1:<port>`
    /// on the guest's own loopback network), in the start order ([`uses_of`]). Read only in a
    /// plan where no service has `depends_on:`: a restart's readiness check then waits for the
    /// services before it that it names, or for every service before it when it names none.
    pub uses: Vec<String>,
}

/// Another version of a service (`services[].versions`, Milestone 238), its commands resolved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanVersion {
    pub name: String,
    pub cmd: String,
    pub setup: String,
    pub ready: String,
}

impl PlanService {
    /// Whether the service has versions an upgrade can switch it to.
    pub fn has_versions(&self) -> bool {
        !self.versions.is_empty()
    }

    /// The names of every version of the service, its own first ("" = none).
    pub fn version_names(&self) -> Vec<&str> {
        if !self.has_versions() {
            return Vec::new();
        }
        std::iter::once(self.version.as_str())
            .chain(self.versions.iter().map(|v| v.name.as_str()))
            .collect()
    }

    /// The commands (cmd, setup, ready) of the version `name` (the service's own for its own
    /// version, for "", and for a name it does not have).
    pub fn commands(&self, name: &str) -> (&str, &str, &str) {
        match self.versions.iter().find(|v| v.name == name) {
            Some(v) => (&v.cmd, &v.setup, &v.ready),
            None => (&self.cmd, &self.setup, &self.ready),
        }
    }
}

/// One invariant (manifest.sh's `HYDO_INV_<k>_*`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanInvariant {
    /// The init's key (`i0`, `i1`, ...).
    pub key: String,
    pub id: String,
    /// `always`, `always_or_unreachable` or `eventually`.
    pub kind: String,
    pub msg: String,
    pub cmd: String,
    /// Seconds between checks while the workload runs ("" = not periodic), as written.
    pub every: String,
    /// Checked for the verdict (never for an `eventually` invariant).
    pub final_: bool,
    /// `type: eventually`: its deadline, anchor and poll interval (manifest.sh's
    /// `HYDO_INV_<k>_within/after/poll`; hydo-liveness.sh).
    pub live: Option<PlanLive>,
}

/// An `eventually` invariant's liveness fields, as manifest.sh writes them (`%d` of the value).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanLive {
    /// Seconds of guest time after the anchor.
    pub within: i64,
    /// The anchor: `heal` (the default) or `start`.
    pub after: String,
    /// Seconds between two checks (default 1).
    pub poll: i64,
    /// Milestone 432 (tentative number): the check's violation is a known finding of the
    /// exploration (`hydo explore --known-findings`, [`crate::agent::AgentEngine::with_known`]):
    /// a try that fails [`KNOWN_WAIT_S`] seconds or more after the anchor ends the wait. Never
    /// set by a manifest, so `hydo run` waits the whole deadline.
    pub known: bool,
}

/// Milestone 432 (tentative number): how long the check of a known finding is given after its
/// anchor before a failing try ends its wait (at most its deadline).
pub const KNOWN_WAIT_S: i64 = 60;

/// The finding key of an `eventually` (or any) invariant's violation: `f1:invariant:` and the
/// first 10 hex digits of the sha256 of `VIOLATION [<id>]` (hydo_explore::findkey: a verdict that
/// names a bracketed property id is keyed by the id alone).
pub fn invariant_key(id: &str) -> String {
    use sha2::{Digest, Sha256};
    let h = Sha256::digest(format!("VIOLATION [{id}]").as_bytes());
    let hex: String = h.iter().map(|b| format!("{b:02x}")).collect();
    format!("f1:invariant:{}", &hex[..10])
}

/// One knob (manifest.sh's `HYDO_KNOB_<token>_*`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanKnob {
    pub token: String,
    pub default: String,
    pub set: String,
    pub name: String,
}

/// The core project model the controller drives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub name: String,
    /// Services in start order (depends_on).
    pub services: Vec<PlanService>,
    pub steps: i64,
    pub workload_run: String,
    /// "" = no retry command.
    pub workload_retry: String,
    /// What `pgrep -f` looks for to tell whether a client request is in flight.
    pub workload_pgrep: String,
    /// Seconds per workload call (busybox timeout).
    pub workload_timeout: i64,
    /// "" = no provisioning command.
    pub provision: String,
    /// The data disk's mount options, as written (`rw`, `rw,data=journal`, ...).
    pub data_opts: String,
    pub data_dirs: Vec<String>,
    pub clock_start: i64,
    /// `guest.clock_after_cut`: seconds the machine is off at a power cut; the recovery boot's
    /// clock continues from the first boot's (features/clock.rs).
    pub clock_after_cut: Option<i64>,
    /// `guest.outcomes_after_cut` (Milestone 184): the recovery boot after a power cut starts
    /// with the first boot's last outcome of every id in `$HYDO_OUTCOMES` (without it that file
    /// starts empty there). The manifest's value here; `agent::plan_of_image` puts in what an
    /// absent key means at the image's fingerprint epoch (on from epoch 6, Milestone 353,
    /// `hydo_image::EpochDefaults::outcomes_after_cut`). None or false: an empty file.
    pub outcomes_after_cut: Option<bool>,
    /// `guest.violation_logs` (Milestone 428): after a verdict that is not OK, the end of each
    /// service's log is read into the run's directory (`schedule.rs` `violation_logs`). None
    /// (the key is absent): the image's fingerprint epoch decides
    /// (`hydo_image::EpochDefaults::violation_logs`).
    pub violation_logs: Option<bool>,
    /// `guest.ready_as_user` (Milestone 431): each readiness check runs with
    /// `HYDO_PROBE=<service>` exported, so the service's `hydo-oci` helper runs the check's
    /// commands in its root as the service's user (`schedule.rs` `probe_ready`). None (the key
    /// is absent): the image's fingerprint epoch decides
    /// (`hydo_image::EpochDefaults::ready_as_user`).
    pub ready_as_user: Option<bool>,
    /// `guest.service_hostnames` (Milestone 488, tentative number): with network: bridge, each
    /// service runs in a UTS namespace of its own (`<dir>/uts/<service>`), whose host name is
    /// the service's [`PlanService::hostname`] (`schedule/netns.rs`). None (the key is absent):
    /// the image's fingerprint epoch decides
    /// (`hydo_image::EpochDefaults::service_hostnames`). Only with [`Plan::bridge`]
    /// ([`Plan::uts`]).
    pub service_hostnames: Option<bool>,
    /// `guest.container_sysctls` (Milestone 512, tentative number): Docker's two network
    /// settings (`hydo_manifest::sysctls::CONTAINER_DEFAULTS`) in each service's network
    /// namespace, or in the guest's with network: loopback (`schedule/netns.rs`). None (the key
    /// is absent): the image's fingerprint epoch decides
    /// (`hydo_image::EpochDefaults::container_sysctls`).
    pub container_sysctls: Option<bool>,
    /// `guest.reboot: true` (Milestone 263, docs/design/devices.md): a guest program may ask for
    /// a reboot with the console line `HYDO-REBOOT`.
    pub reboot: bool,
    /// `guest.cgroup2` (Milestone 283): mount the cgroup2 file system on `/sys/fs/cgroup` at the
    /// start of every boot. The manifest's value here; `agent::plan_of_image` puts in what an
    /// absent key means at the image's fingerprint epoch (on from epoch 4,
    /// `hydo_image::EpochDefaults::cgroup2`). None or false: no mount.
    pub cgroup2: Option<bool>,
    /// `guest.path` (Milestone 348): every command the controller starts gets `PATH` =
    /// [`hydo_image::COMMAND_PATH`] in its environment. The manifest's value here;
    /// `agent::plan_of_image` puts in what an absent key means at the image's fingerprint epoch
    /// (`hydo_image::EpochDefaults::command_path`, from epoch 6). None or false: no `PATH`.
    pub path: Option<bool>,
    /// `guest.faults_file: true` (Milestone 415): every command gets `$HYDO_FAULTS`, a file with
    /// one line per fault made so far in the run (schedule/faultlog.rs). false: no file, no
    /// variable, and the same commands as before.
    pub faults_file: bool,
    /// The names of the run's folder (`layout.dir`) that a power cut carries into the recovery
    /// boot (Milestone 528, tentative number; schedule/carry.rs): the image's `/etc/hydo/carry`,
    /// which `hydo build` writes with the files the test names when `guest.files_after_cut` is on
    /// (the default from the fingerprint epoch 10). Empty from the manifest; empty: nothing is
    /// read at a cut, and the same commands as before.
    pub carry: Vec<String>,
    /// A timed pause of threads (`P=workload/<thread>@...`) finds the workload's session as a
    /// reaction's freeze does and leaves out a thread that ended before its move (Milestone 338,
    /// `hydo_image::EpochDefaults::pause_largest_session`). False from the manifest;
    /// `agent::plan_of_image` puts in what the image's fingerprint epoch says (from epoch 5).
    pub pause_largest_session: bool,
    /// The services of a run of `start_after: started` start one after another, each
    /// [`hydo_image::START_SETTLE_MS`] after the one before it (Milestone 556, tentative number,
    /// `hydo_image::EpochDefaults::start_settle`). False from the manifest;
    /// `agent::plan_of_image` puts in what the image's fingerprint epoch says (from epoch 12).
    pub start_settle: bool,
    /// After a verdict that is not OK, `guest.violation_logs` reads the start of each service's
    /// log and the lines between that name an error too (Milestone 558, tentative number,
    /// `hydo_image::EpochDefaults::log_head`). False from the manifest; `agent::plan_of_image`
    /// puts in what the image's fingerprint epoch says (from epoch 12).
    pub log_head: bool,
    pub invariants: Vec<PlanInvariant>,
    pub knobs: Vec<PlanKnob>,
    /// `buggify: true`: a B= token is then written to /tmp/hydo-buggify (features/buggify.rs);
    /// without it B= is an unknown knob.
    pub buggify: bool,
    /// `checks:` (the history seam, M123).
    pub history: Vec<crate::schedule::history::HistCheck>,
    /// `errors:` (the error-logs seam, M123).
    pub errors: Option<crate::schedule::errlog::ErrPlan>,
    /// A test composer plan (`test:`; the composer seam, M123).
    pub compose: Option<crate::schedule::composer::ComposePlan>,
    /// `freeze` in `faults:`: the image has hydo-init-freeze.sh, so F= is the freeze at a packet
    /// (without it F= is an unknown knob).
    pub freeze: bool,
    /// `network: bridge`: every service in its own network namespace (hydo-init-netns.sh).
    pub bridge: bool,
    /// manifest.sh's HYDO_NET_EXTRA: the fake world's addresses on the bridge besides NET_GW.
    pub net_extra: Vec<String>,
    /// The fake outside world (`fakes:` / `proxies:`, driven by `schedule/fakes.rs`).
    pub world: Option<PlanWorld>,
    /// `services[].storage` (docs/design/storage-faults.md), in the manifest's order: the
    /// directories G= corrupts and the own file systems L= takes away (schedule/storage.rs).
    pub storage: Vec<PlanStorage>,
    /// `groups:` (Milestone 195): named sets of services that fault targets select from
    /// (`K=<group>.majority`, `N=<group>.halves`), in the manifest's order.
    pub groups: Vec<PlanGroup>,
    pub layout: Layout,
    /// `HYDO_COST` (an experiment, docs/design/cost-tracking.md): read the guest's work counters
    /// (`/proc`) as `HYDO-COST` report lines: 0 never, 1 after each conversation's verdict, 2 also
    /// at the workload's start and end and in a recovery boot before its checks. Not a manifest
    /// key: the host's choice, off by default, so nothing changes without it.
    pub cost: u8,
    /// `perf:` (Milestone 237): the run measures its workload for `hydo perf compare`.
    pub perf: Option<PlanPerf>,
    /// `browser:` (Milestone 254): the guest folder whose screenshots the controller copies out
    /// after the verdict (schedule/screens.rs); None without `browser:`.
    pub screens: Option<String>,
    /// `browser.explore` (Milestone 258): the workload is a walk, which gets the schedule's
    /// I= value as `$HYDO_WALK` and the schedule's guest part as `$HYDO_GUEST`.
    pub walk: bool,
    /// Milestone 270: the script of a recording replay (`I=...,rec`), the `walk-act` lines of the
    /// same schedule's run without `rec` ([`hydo_manifest::browser::walk_script`]). The controller
    /// writes it to [`hydo_manifest::browser::WALK_SCRIPT`] before the walk's first step, and the
    /// walker repeats those actions. Not a manifest key: the host sets it for a run whose walk
    /// records, and None leaves every run as it was.
    pub walk_script: Option<String>,
    /// Milestone 334: the image's walker keeps a filmstrip (`film.jsonl`, a small screenshot of
    /// every action) and a Playwright trace of every step. The controller then copies the
    /// filmstrip out of the guest after the verdict and at a power cut, the traces when the run
    /// fails, with the larger budget of [`crate::schedule::screens::BOOT_BYTES`]. Not a manifest
    /// key: `agent::plan_of_image` sets it when the image has the file
    /// [`hydo_manifest::browser::FILM_MARK`], which hydo-build stages with such a walker, so an
    /// image built before keeps every command and value it had.
    pub film: bool,
    /// Milestone 399: the command of the pass that opens the app's pages in the recovery boot of
    /// a failed run, after the verdict (`browser.explore.film: full`,
    /// [`hydo_manifest::browser::show_command`]); None for every other plan, whose runs send what
    /// they sent.
    pub show: Option<String>,
    /// Milestone 328: the sizes that decide whether an image's root fits into guest RAM, for an
    /// image whose root is its initramfs (the Mac engine's `*-arm64.cpio.gz`). The controller
    /// names them when the guest kernel says that it could not unpack the initramfs. Not a
    /// manifest key: the host reads them from the image; None leaves every run as it was.
    pub root_fit: Option<RootFit>,
}

/// The sizes of an image whose root is unpacked into guest RAM ([`Plan::root_fit`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RootFit {
    /// The initramfs unpacked, MiB (the gzip trailer's size).
    pub unpacked_mib: u64,
    /// The compressed initramfs, MiB, which the kernel holds in RAM while it unpacks.
    pub compressed_mib: u64,
    /// `guest.ram_mib`.
    pub ram_mib: u64,
}

impl RootFit {
    /// The sizes of `image` when it is a gzip-compressed initramfs (`*.cpio.gz`) whose trailer
    /// gives its unpacked size; None for any other image (hvx and KVM keep the root on a disk).
    pub fn of_image(image: &std::path::Path, ram_mib: u64) -> Option<RootFit> {
        use std::io::{Read, Seek, SeekFrom};
        if !image.to_string_lossy().ends_with(".gz") {
            return None;
        }
        let mut f = std::fs::File::open(image).ok()?;
        let len = f.metadata().ok()?.len();
        if len < 18 {
            return None;
        }
        f.seek(SeekFrom::End(-4)).ok()?;
        let mut b = [0u8; 4];
        f.read_exact(&mut b).ok()?;
        let mut isize = u32::from_le_bytes(b) as u64;
        // the trailer keeps the size modulo 4 GiB; a root that unpacks to less than its
        // compressed size wrapped around once (a guest has at most 8 GiB)
        if isize < len {
            isize += 1 << 32;
        }
        Some(RootFit {
            unpacked_mib: isize >> 20,
            compressed_mib: len >> 20,
            ram_mib,
        })
    }
}

/// `perf:` (Milestone 237, schedule/perf.rs).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanPerf {
    /// `perf.steps` (default true): one workload call per step, each measured.
    pub steps: bool,
    /// `perf.threshold` in hundredths of a percent (default 50, 0.5 %).
    pub threshold_bp: u64,
}

impl PlanPerf {
    fn of(d: &Value) -> Option<PlanPerf> {
        let p = get(d, "perf")?;
        Some(PlanPerf {
            steps: get(p, "steps").and_then(Value::as_bool).unwrap_or(true),
            threshold_bp: get(p, "threshold")
                .and_then(hydo_manifest::perf_threshold)
                .map(|t| (t * 100.0).round().max(0.0) as u64)
                .unwrap_or(50),
        })
    }
}

/// One group of services (`groups:`): its members in the manifest's order and the command that
/// prints the current primary's service name ("" = none).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanGroup {
    pub name: String,
    pub services: Vec<String>,
    pub primary: String,
    /// `restart: together` (Milestone 374): members that one fault killed come back together.
    pub together: bool,
    /// Milestone 401: the system's own commands that remove a member and add it again (`""` =
    /// none), for `J=`.
    pub remove: String,
    pub add: String,
}

impl PlanGroup {
    fn of(d: &Value) -> Vec<PlanGroup> {
        d.get("groups")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|g| PlanGroup {
                name: py::str_of(&g["name"]),
                services: g
                    .get("services")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .map(py::str_of)
                    .collect(),
                primary: get(g, "primary").map(py::str_of).unwrap_or_default(),
                together: get(g, "restart").and_then(Value::as_str) == Some("together"),
                remove: get(g, "remove").map(py::str_of).unwrap_or_default(),
                add: get(g, "add").map(py::str_of).unwrap_or_default(),
            })
            .collect()
    }
}

/// One service's storage: its directory, and its own file system's partition when it has one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanStorage {
    pub svc: String,
    /// The directory, absolute (under the data disk's mount point).
    pub dir: String,
    /// The own file system's partition number on the data disk (5, 6, ...), when it has one.
    pub part: Option<u32>,
}

impl PlanStorage {
    /// The own file system's device: the data partition's disk with the partition's number
    /// (/dev/vda2 -> /dev/vda5).
    pub fn dev(&self, l: &Layout) -> Option<String> {
        self.part.map(|n| {
            format!(
                "{}{n}",
                l.data_dev.trim_end_matches(|c: char| c.is_ascii_digit())
            )
        })
    }
}

/// The fake outside world of a manifest with `fakes:` or `proxies:` (M89): one `hydo-world`
/// process serves every fake service and every fault proxy (manifest.sh's HYDO_WORLD and
/// HYDO_WORLD_TARGETS; hydo-build writes what it serves).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanWorld {
    /// The program (`$HYDO_WORLD`).
    pub bin: String,
    /// What it serves (`/etc/hydo/world.json`).
    pub config: String,
    /// Every name an `H=` token may name: each fake, then each proxy, each followed by its
    /// routes as `<name>.<route>` (hydo-build's `world_targets`).
    pub targets: Vec<String>,
}

impl PlanWorld {
    /// hydo-build's `has_world` and `world_targets` of a validated manifest.
    pub fn of(d: &Value) -> Option<PlanWorld> {
        let has = |k: &str| get(d, k).is_some_and(py::truthy);
        if !has("fakes") && !has("proxies") {
            return None;
        }
        let list = |k: &str| {
            d.get(k)
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default()
        };
        let mut targets = Vec::new();
        for e in list("fakes").iter().chain(list("proxies").iter()) {
            let n = py::str_of(&e["name"]);
            targets.push(n.clone());
            for r in e
                .get("routes")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                targets.push(format!("{n}.{}", py::str_of(&r["name"])));
            }
        }
        Some(PlanWorld {
            bin: "/bin/hydo-world".into(),
            config: "/etc/hydo/world.json".into(),
            targets,
        })
    }
}

fn get<'a>(v: &'a Value, k: &str) -> Option<&'a Value> {
    v.get(k).filter(|x| !x.is_null())
}

fn truthy_str(v: &Value, k: &str) -> String {
    get(v, k)
        .filter(|x| py::truthy(x))
        .map(py::str_of)
        .unwrap_or_default()
}

/// Python's `int(x)` of a validated value.
fn int(v: &Value, what: &str) -> Result<i64, Unsupported> {
    let bad = || Unsupported::other(format!("{what}: {} is not a whole number", py::repr(v)));
    match v {
        Value::Bool(b) => Ok(*b as i64),
        Value::Number(_) => match py::int_of(v) {
            Some(i) => i64::try_from(i).map_err(|_| bad()),
            None => v
                .as_f64()
                .filter(|f| f.is_finite())
                .map(|f| f.trunc() as i64)
                .ok_or_else(bad),
        },
        Value::String(s) => s.trim().parse().map_err(|_| bad()),
        _ => Err(bad()),
    }
}

fn int_or(v: &Value, k: &str, dflt: i64, what: &str) -> Result<i64, Unsupported> {
    match get(v, k) {
        None => Ok(dflt),
        Some(x) => int(x, what),
    }
}

fn words(v: Option<&Value>) -> Vec<String> {
    match v {
        Some(Value::Array(a)) => a
            .iter()
            .map(py::str_of)
            .collect::<Vec<_>>()
            .join(" ")
            .split_whitespace()
            .map(str::to_string)
            .collect(),
        Some(x) if py::truthy(x) => py::str_of(x)
            .split_whitespace()
            .map(str::to_string)
            .collect(),
        _ => Vec::new(),
    }
}

/// Milestone 526 (tentative number): for each service of `services` (in the start order), the
/// other services that its texts name as a host: its `cmd:`, `setup:`, `ready:`, an image's
/// `command:` and `entrypoint:`, the values of its `env:`, and the same keys of its `versions:`.
/// A service is named by its name, its host name or its `addr:`, as the Compose import reads a
/// connection string (`postgres://u@db:5432/x`, `DB_HOST=db`, `--peer db`), or on the guest's
/// own loopback network (not with `network: bridge`) by `127.0.0.1:<port>` or
/// `localhost:<port>` of a port that no other service has.
fn uses_of(d: &Value, svcs: &[Value], services: &[PlanService]) -> Vec<Vec<String>> {
    use hydo_manifest::hostref::{command_names_host, host_key, names_host, names_local_port};
    let bridge = get(d, "network").map(py::str_of).as_deref() == Some("bridge");
    let joined = |v: &Value| match v {
        Value::Array(a) => a.iter().map(py::str_of).collect::<Vec<_>>().join(" "),
        v => py::str_of(v),
    };
    // (key, text): a key that names a host makes a whole value a host (`DB_HOST: db`)
    let texts = |o: &Value| -> Vec<(String, String)> {
        let mut out = Vec::new();
        for k in ["cmd", "setup", "ready", "command", "entrypoint"] {
            if let Some(v) = get(o, k).filter(|v| !v.is_null()) {
                out.push((String::new(), joined(v)));
            }
        }
        match get(o, "env") {
            Some(Value::Object(m)) => {
                for (k, v) in m {
                    out.push((k.clone(), py::str_of(v)));
                }
            }
            Some(Value::Array(a)) => {
                for e in a.iter().map(py::str_of) {
                    let (k, v) = e.split_once('=').unwrap_or(("", e.as_str()));
                    out.push((k.to_string(), v.to_string()));
                }
            }
            _ => {}
        }
        out
    };
    let port_once = |p: &str| services.iter().filter(|x| x.port == p).count() == 1;
    services
        .iter()
        .map(|me| {
            let Some(o) = svcs.iter().find(|x| py::str_of(&x["name"]) == me.name) else {
                return Vec::new();
            };
            let mut ts = texts(o);
            for v in get(o, "versions")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                ts.extend(texts(v));
            }
            services
                .iter()
                .filter(|other| other.name != me.name)
                .filter(|other| {
                    let mut names = vec![other.name.as_str(), other.hostname.as_str()];
                    if !other.addr.is_empty() && other.addr != "127.0.0.1" {
                        names.push(other.addr.as_str());
                    }
                    let port = (!bridge && port_once(&other.port)).then_some(other.port.as_str());
                    ts.iter().any(|(k, t)| {
                        names.iter().any(|n| {
                            command_names_host(t, n)
                                || (!k.is_empty() && names_host(t, n, host_key(k)))
                        }) || port.is_some_and(|p| names_local_port(t, p))
                    })
                })
                .map(|other| other.name.clone())
                .collect()
        })
        .collect()
}

impl Plan {
    /// Whether the test composer runs the workload (a plan with commands to compose). A plan
    /// of only checks or regressions keeps the manifest's own `workload.run`.
    pub fn composed(&self) -> bool {
        self.compose.as_ref().is_some_and(|c| c.composed)
    }

    /// The plan of a validated manifest (from `hydo_manifest::load`, `from_embedded` or
    /// `for_explorer`), with the layout of today's images.
    pub fn from_manifest(m: &Manifest) -> Result<Plan, Unsupported> {
        let d = &m.data;
        // The init extensions hydo-build splices for a manifest (hydo-build/src/init.rs
        // `any_extension`): each is a seam. `addr:` alone changes nothing without N=/O= (the
        // links extension only redefines known_svc and net_on), so it is not refused here.
        // Driven: `eventually` invariants (features/liveness.rs), guest.clock_after_cut
        // (features/clock.rs), `buggify: true` (features/buggify.rs); checks:, errors: and test:
        // (schedule/history.rs, errlog.rs, composer.rs); network: bridge, fakes:, freeze.
        let order = hydo_manifest::service_order(&d["services"])
            .map_err(|e| Unsupported::other(e.message))?;
        let svcs = d["services"].as_array().cloned().unwrap_or_default();
        let mut services = Vec::new();
        for n in &order {
            let s = svcs
                .iter()
                .find(|s| py::str_of(&s["name"]) == *n)
                .ok_or_else(|| Unsupported::other(format!("services: {n} not found")))?;
            let cmd = if get(s, "image").is_some() {
                // hydo-build (oci.rs) replaces an image service's cmd by its run script
                format!("/etc/hydo/oci/{n}/run")
            } else {
                get(s, "cmd")
                    .map(py::str_of)
                    .ok_or_else(|| Unsupported::other(format!("services: {n} has no cmd:")))?
            };
            services.push(PlanService {
                name: n.clone(),
                cmd: cmd.clone(),
                setup: truthy_str(s, "setup"),
                // `tcp:<port>` becomes the connect check it stands for (Milestone 239)
                ready: hydo_manifest::ready_command(
                    &get(s, "ready").map(py::str_of).unwrap_or_default(),
                    get(s, "addr").map(py::str_of).as_deref(),
                ),
                timeout: int_or(s, "ready_timeout", 120, "ready_timeout")?,
                ready_more: int_or(s, "ready_while_output", 0, "ready_while_output")?,
                port: get(s, "port").map(py::str_of).unwrap_or_default(),
                recovery: get(s, "recovery").map(py::truthy).unwrap_or(true),
                addr: get(s, "addr").map(py::str_of).unwrap_or_default(),
                restart: match get(s, "restart") {
                    Some(r) => Restart::parse(r)
                        .map_err(|m| Unsupported::other(format!("services: {n}: restart: {m}")))?,
                    None => Restart::No,
                },
                restart_may_fail: get(s, "restart_may_fail") == Some(&Value::Bool(true)),
                start_after_started: get(s, "start_after").map(py::str_of).as_deref()
                    == Some("started"),
                logs: {
                    let mut v: Vec<String> = Vec::new();
                    let lists = [
                        get(s, "logs"),
                        get(s, "errors").and_then(|e| get(e, "files")),
                    ];
                    for x in lists
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_array)
                        .flatten()
                    {
                        let x = py::str_of(x);
                        if !v.contains(&x) {
                            v.push(x);
                        }
                    }
                    v
                },
                version: get(s, "version").map(py::str_of).unwrap_or_default(),
                compare: truthy_str(s, "compare"),
                own_clock: get(s, "clock").map(py::str_of).as_deref() == Some("own"),
                // Milestone 492 (tentative number): else the name at its address in the
                // manifest's own /etc/hosts, else its name
                hostname: hydo_manifest::service_hostname(d, s),
                depends_on: get(s, "depends_on").map(|v| match v {
                    Value::Array(v) => v.iter().map(py::str_of).collect(),
                    Value::Object(m) => m.keys().cloned().collect(),
                    v => vec![py::str_of(v)],
                }),
                sysctls: match get(s, "sysctls") {
                    Some(u) => hydo_manifest::sysctls::parse(u)
                        .map_err(|m| Unsupported::other(format!("services: {n}: {m}")))?,
                    None => Vec::new(),
                },
                uses: Vec::new(),
                ulimits: match get(s, "ulimits") {
                    Some(u) => hydo_manifest::ulimits::shell(
                        &hydo_manifest::ulimits::parse(u)
                            .map_err(|m| Unsupported::other(format!("services: {n}: {m}")))?,
                    ),
                    None => String::new(),
                },
                versions: get(s, "versions")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .map(|v| {
                        let or = |k: &str, own: &str| {
                            get(v, k).map(py::str_of).unwrap_or_else(|| own.to_string())
                        };
                        let name = py::str_of(&v["name"]);
                        PlanVersion {
                            // Milestone 392: a version of an image service runs the launcher of
                            // its own image (hydo-build's oci::version_key)
                            cmd: if get(s, "image").is_some() {
                                format!("/etc/hydo/oci/{n}@{name}/run")
                            } else {
                                or("cmd", &cmd)
                            },
                            name,
                            setup: or("setup", &truthy_str(s, "setup")),
                            ready: or(
                                "ready",
                                &get(s, "ready").map(py::str_of).unwrap_or_default(),
                            ),
                        }
                    })
                    .collect(),
            });
        }
        // Milestone 526 (tentative number): the services each one names
        let uses = uses_of(d, &svcs, &services);
        for (sv, u) in services.iter_mut().zip(uses) {
            sv.uses = u;
        }
        let wl = &d["workload"];
        let run = get(wl, "run").map(py::str_of).unwrap_or_default();
        let pgrep = match get(wl, "process").filter(|p| py::truthy(p)) {
            Some(p) => py::str_of(p),
            None => py::split_ws(&run)
                .first()
                .map(|w| py::basename(w))
                .ok_or_else(|| Unsupported::other("workload.run is only blank space"))?,
        };
        let empty = Value::Object(Default::default());
        let data = get(d, "data").unwrap_or(&empty);
        let guest = get(d, "guest").unwrap_or(&empty);
        let mut invariants = Vec::new();
        for (i, v) in d["invariants"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .iter()
            .enumerate()
        {
            let every = get(v, "every");
            let kind = get(v, "type")
                .map(py::str_of)
                .unwrap_or_else(|| "always".into());
            let live = if kind == "eventually" {
                Some(PlanLive {
                    within: int(&v["within"], "invariants.within")?,
                    after: get(v, "after")
                        .map(py::str_of)
                        .unwrap_or_else(|| "heal".into()),
                    poll: int_or(v, "poll", 1, "invariants.poll")?,
                    known: false,
                })
            } else {
                None
            };
            invariants.push(PlanInvariant {
                key: format!("i{i}"),
                id: py::str_of(&v["id"]),
                kind,
                msg: py::str_of(get(v, "msg").unwrap_or(&v["id"])),
                cmd: py::str_of(&v["cmd"]),
                every: every
                    .filter(|e| py::truthy(e))
                    .map(py::str_of)
                    .unwrap_or_default(),
                // manifest.sh writes final=0 for an eventually invariant, whatever it says
                final_: live.is_none()
                    && match v.get("final") {
                        Some(f) => py::truthy(f),
                        None => every.is_none(),
                    },
                live,
            });
        }
        // hydo-build shell.rs: `faults:` as listed, and `faults or DEFAULT_FAULT_KINDS`
        let listed: Vec<String> = match get(d, "faults") {
            Some(Value::Array(a)) => a.iter().map(py::str_of).collect(),
            _ => Vec::new(),
        };
        let kinds: Vec<String> = if get(d, "faults").is_some_and(py::truthy) {
            listed.clone()
        } else {
            ["kill", "pause", "network", "oneway", "cut", "clock", "disk"]
                .iter()
                .map(|x| x.to_string())
                .collect()
        };
        let freeze = listed.iter().any(|f| f == "freeze");
        let bridge = get(d, "network").map(py::str_of).as_deref() == Some("bridge");
        // world_addrs: the addresses hydo-world listens on besides NET_GW (network: bridge)
        let mut net_extra: Vec<String> = Vec::new();
        if bridge {
            for kind in ["fakes", "proxies"] {
                for e in d[kind].as_array().cloned().unwrap_or_default() {
                    let a = get(&e, "addr")
                        .map(py::str_of)
                        .unwrap_or_else(|| NET_GW.into());
                    if a != NET_GW && !net_extra.contains(&a) {
                        net_extra.push(a);
                    }
                }
            }
        }
        let layout = Layout {
            // hydo-build x86.rs: tc when the fault kinds have network or oneway, iptables with
            // freeze, ip with network: bridge
            tc: if kinds.iter().any(|f| f == "network" || f == "oneway") {
                TC_PLACEHOLDER.into()
            } else {
                String::new()
            },
            ip: if bridge {
                IP_PLACEHOLDER.into()
            } else {
                String::new()
            },
            iptables: if freeze {
                IPTABLES_PLACEHOLDER.into()
            } else {
                String::new()
            },
            ..Layout::default()
        };
        let knobs = d["knobs"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .iter()
            .map(|k| PlanKnob {
                token: py::str_of(&k["token"]),
                default: py::str_of(&k["default"]),
                set: py::str_of(&k["set"]),
                name: get(k, "name")
                    .map(py::str_of)
                    .unwrap_or_else(|| py::str_of(&k["token"])),
            })
            .collect();
        Ok(Plan {
            name: py::str_of(&d["name"]),
            services,
            steps: int(&wl["steps"], "workload.steps")?,
            workload_run: run,
            workload_retry: truthy_str(wl, "retry"),
            workload_pgrep: pgrep,
            workload_timeout: int_or(wl, "timeout", 300, "workload.timeout")?,
            provision: truthy_str(d, "provision"),
            data_opts: get(data, "mount")
                .map(py::str_of)
                .unwrap_or_else(|| "rw".into()),
            data_dirs: words(get(data, "dirs")),
            clock_start: int_or(guest, "clock_start", 1767225600, "guest.clock_start")?,
            clock_after_cut: match get(guest, "clock_after_cut") {
                None => None,
                Some(c) => Some(int(c, "guest.clock_after_cut")?),
            },
            outcomes_after_cut: get(guest, "outcomes_after_cut").and_then(Value::as_bool),
            violation_logs: get(guest, "violation_logs").and_then(Value::as_bool),
            ready_as_user: get(guest, "ready_as_user").and_then(Value::as_bool),
            service_hostnames: get(guest, "service_hostnames").and_then(Value::as_bool),
            container_sysctls: get(guest, "container_sysctls").and_then(Value::as_bool),
            reboot: get(guest, "reboot").is_some_and(py::truthy),
            cgroup2: get(guest, "cgroup2").and_then(Value::as_bool),
            path: get(guest, "path").and_then(Value::as_bool),
            faults_file: get(guest, "faults_file").and_then(Value::as_bool) == Some(true),
            carry: Vec::new(),
            pause_largest_session: false,
            start_settle: false,
            log_head: false,
            cost: 0,
            perf: PlanPerf::of(d),
            screens: hydo_manifest::browser::screens_dir(d),
            walk: hydo_manifest::browser::walks(d),
            walk_script: None,
            film: false,
            show: hydo_manifest::browser::show_command(d),
            root_fit: None,
            invariants,
            knobs,
            buggify: m.buggify,
            history: crate::schedule::history::plan_of(d),
            errors: crate::schedule::errlog::ErrPlan::of(d, &order),
            compose: crate::schedule::composer::ComposePlan::of(d)?,
            freeze,
            bridge,
            net_extra,
            world: PlanWorld::of(d),
            storage: {
                let vols = hydo_manifest::storage::volumes(d);
                hydo_manifest::storage::of_manifest(d)
                    .into_iter()
                    .map(|(svc, st)| PlanStorage {
                        part: vols.iter().find(|(n, _, _)| *n == svc).map(|v| v.2),
                        dir: format!("{}/{}", layout.data_dir, st.dir),
                        svc,
                    })
                    .collect()
            },
            groups: PlanGroup::of(d),
            layout,
        })
    }

    pub fn service(&self, name: &str) -> Option<&PlanService> {
        self.services.iter().find(|s| s.name == name)
    }

    /// Whether each service has its own host name in a UTS namespace of its own (Milestone 488,
    /// tentative number): network: bridge and [`Plan::service_hostnames`].
    pub fn uts(&self) -> bool {
        self.bridge && self.service_hostnames == Some(true)
    }

    /// The UTS namespace file of a service with [`Plan::uts`] (`<dir>/uts/<service>`), else None.
    pub fn uts_file(&self, svc: &str) -> Option<String> {
        self.uts().then(|| format!("{}/uts/{svc}", self.layout.dir))
    }

    pub fn group(&self, name: &str) -> Option<&PlanGroup> {
        self.groups.iter().find(|g| g.name == name)
    }

    pub fn storage_of(&self, svc: &str) -> Option<&PlanStorage> {
        self.storage.iter().find(|s| s.svc == svc)
    }

    pub fn knob(&self, token: &str) -> Option<&PlanKnob> {
        self.knobs.iter().find(|k| k.token == token)
    }
}
