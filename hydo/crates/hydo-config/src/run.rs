//! Where the explorer and the benchmark find things, the pool, the benchmark, the host
//! controller and the `hydo` command.

use crate::registry::*;
use crate::Env;
use std::path::PathBuf;

/// The paths group (hydo-explore, hydo-bench; the `hydo` command sets the release's).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Paths {
    /// `HYDO_ROOT`: the folder with `hydo/` and `hv/` for the programs `hydo-explore` and
    /// `hydo-bench`; None (unset or empty): found from the program's own path.
    pub root: Option<PathBuf>,
    /// `HYDO_BUILD`: the images, `bzImage` and `initramfs-kafka.cpio.gz`. Default (unset or
    /// empty) `~/hydo/build`.
    pub build: PathBuf,
    /// `HYDO_HVX_RUN`: the shared-lock wrapper the engine program is started through. Default
    /// (unset or empty) `~/bin/hvx-run`.
    pub hvx_run: PathBuf,
}

impl Paths {
    pub fn from_env(e: &Env) -> Paths {
        let home = e.home();
        Paths {
            root: e.path_nonempty(HYDO_ROOT),
            build: e
                .path_nonempty(HYDO_BUILD)
                .unwrap_or_else(|| home.join("hydo").join("build")),
            hvx_run: e
                .path_nonempty(HYDO_HVX_RUN)
                .unwrap_or_else(|| home.join("bin").join("hvx-run")),
        }
    }
}

/// The explorer's worker pool (hydo-explore's pool, which hydo-bench uses too).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pool {
    /// `HYDO_QUIET_FILE`: while this file exists, start no new VM (wait, checking every 30 s,
    /// at most 2 hours). Default: none.
    pub quiet_file: Option<PathBuf>,
    /// `HYDO_EXPLORE_CACHE`: the result cache a deterministic exploration resumes from.
    /// Default: none.
    pub cache: Option<PathBuf>,
    /// `HYDO_SCRIPTED_ENGINE`: the explorer's tests' scripted engine program instead of the host
    /// controller over a real engine (M145). Default: none.
    pub scripted_engine: Option<PathBuf>,
    /// `HYDO_SHRINK_SNAPSHOTS`: `1` Some(true), `0` Some(false), else None (the engine's
    /// default) (Milestone 340).
    pub shrink_snapshots: Option<bool>,
    /// `HYDO_SHRINK_SNAPSHOTS_KEEP`: `<keep>,<per run>` (Milestone 340); None when unset or not
    /// two numbers.
    pub shrink_snapshots_keep: Option<(usize, usize)>,
    /// `HYDO_HOST_RETRY_S`: the seconds a worker waits before it runs a schedule again whose
    /// run the host's lack of memory ended, times the try (Milestone 420). Default 60 (0 in
    /// [`Pool::default`]).
    pub host_retry_s: u64,
}

impl Pool {
    pub fn from_env(e: &Env) -> Pool {
        Pool {
            quiet_file: e.path(HYDO_QUIET_FILE),
            cache: e.path(HYDO_EXPLORE_CACHE),
            scripted_engine: e.path_nonempty(HYDO_SCRIPTED_ENGINE),
            shrink_snapshots: match e.text(HYDO_SHRINK_SNAPSHOTS).as_deref() {
                Some("1") => Some(true),
                Some("0") => Some(false),
                _ => None,
            },
            shrink_snapshots_keep: e.text(HYDO_SHRINK_SNAPSHOTS_KEEP).and_then(|t| {
                let (a, b) = t.split_once(',')?;
                Some((a.trim().parse().ok()?, b.trim().parse().ok()?))
            }),
            host_retry_s: e
                .nonempty(HYDO_HOST_RETRY_S)
                .and_then(|t| t.trim().parse().ok())
                .unwrap_or(60),
        }
    }
}

/// The host controller of agent images (hydo-control).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Control {
    /// Not `HVM_SPIN_REWIND=0`: a SPIN of an agent image on hvm or kvm runs again in the rewind
    /// mode (M130; kvm since M161). Default on.
    pub spin_rewind: bool,
    /// `HYDO_COST`: whether the host controller reads the guest's work counters (an experiment,
    /// docs/design/cost-tracking.md): 0 off (unset, empty or `0`, the default), 2 `full` (also
    /// before the verdict), 1 any other value (only after the verdict).
    pub cost: u8,
    /// Not `HYDO_RESOURCES=0`: the host reads each service's resources and each file system's
    /// use from guest memory at each service's exit and at the verdict (Milestone 406,
    /// docs/design/resource-account.md). Default on.
    pub resources: bool,
    /// `HYDO_LEAKS`: the leak finder's readings, one after every this many commands of the
    /// workload (Milestone 568, tentative number, docs/design/leak-finder.md); `on` is 1. None
    /// (unset, empty, `0` or not a number): off.
    pub leaks: Option<u64>,
    /// Not `HYDO_QUIET_STOPS=0`: the host lets the engine go on without asking at the stops where
    /// it would only continue (`QUIET`, Milestone 467). Default on.
    pub quiet_stops: bool,
    /// `HYDO_CHAN_SPIN_US`: microseconds a receive on the channels between an engine in this
    /// process and its host looks for the next value before its thread sleeps (Milestone 472,
    /// tentative number); the host's receive after a CONT or a run's request sleeps at once
    /// (Milestone 534, tentative number). None: the engine crate's default.
    pub chan_spin_us: Option<u64>,
    /// `HYDO_LOOP_CLOCK`: whether a SPIN at a loop of user code runs again with the loop's
    /// address in `loop=` (Milestone 514, tentative number). None: the image's fingerprint epoch
    /// decides (`hydo_image::EpochDefaults::loop_clock`).
    pub loop_clock: Option<bool>,
}

impl Default for Control {
    fn default() -> Control {
        Control::from_env(&Env::default())
    }
}

impl Control {
    pub fn from_env(e: &Env) -> Control {
        Control {
            spin_rewind: !e.is(HVM_SPIN_REWIND, "0"),
            cost: match e.text(HYDO_COST).as_deref() {
                None | Some("") | Some("0") => 0,
                Some("full") => 2,
                Some(_) => 1,
            },
            resources: !e.is(HYDO_RESOURCES, "0"),
            leaks: leaks_every(e.text(HYDO_LEAKS).as_deref()),
            quiet_stops: !e.is(HYDO_QUIET_STOPS, "0"),
            loop_clock: e
                .text(HYDO_LOOP_CLOCK)
                .filter(|v| !v.is_empty())
                .map(|v| v != "0"),
            chan_spin_us: e
                .text(HYDO_CHAN_SPIN_US)
                .and_then(|v| v.trim().parse().ok()),
        }
    }
}

/// Milestone 568 (tentative number): the commands between two readings of the leak finder that
/// `HYDO_LEAKS` (or `--leaks=`) names: a whole number from 1, or `on` for 1; None for anything
/// else.
pub fn leaks_every(v: Option<&str>) -> Option<u64> {
    match v.map(str::trim) {
        Some("on") => Some(1),
        Some(n) => n.parse().ok().filter(|&n: &u64| n > 0),
        None => None,
    }
}

/// The platform the `hydo` command acts as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    Linux,
    Mac,
}

/// The `hydo` command.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cli {
    /// `HYDO_CLI_PLATFORM=linux|mac`: act as that platform's command; None: this binary's.
    pub platform: Option<Platform>,
    /// `HYDO_CLI_HOST_ROOT`: the directory read in place of `/` for the host's kernel-module
    /// state (`/proc/modules`, `/proc/locks`, `/sys/module`, `/dev`, `/etc/udev/rules.d`);
    /// None (unset or empty): `/`. Printed paths and writes are unchanged.
    pub host_root: Option<PathBuf>,
    /// The install cache (Milestone 162).
    pub cache: Cache,
    /// `HYDO_RELEASE_DIR`: the release tree a hydo built in a source tree uses (Milestone 301);
    /// None (unset or empty): the install cache's version directory.
    pub release_dir: Option<PathBuf>,
    /// `HYDO_INIT_CLOCK_START`: the `guest.clock_start` a new project gets from `hydo init` and
    /// `hydo compose`; None (unset, empty or not a whole number): today at 00:00 UTC.
    pub init_clock_start: Option<i64>,
    /// `HYDO_FINDINGS_STORE`: the findings store (Milestone 365). Default (unset or empty): the
    /// folder `findings` of the install cache's root (`~/.hydo/findings`).
    pub findings_store: PathBuf,
    /// `HYDO_CHROME`: the browser `hydo report --video` draws with (Milestone 399); None (unset or
    /// empty): Google Chrome or Chromium of this machine.
    pub chrome: Option<PathBuf>,
    /// `HYDO_FFMPEG`: the encoder of `hydo report --video` (Milestone 399); None (unset or
    /// empty): `ffmpeg` on PATH.
    pub ffmpeg: Option<PathBuf>,
    /// `HYDO_FETCH_IMAGE`: the `hydo-fetch-image` that `hydo/fetch-images.sh` runs (Milestone
    /// 509, tentative number); None (unset or empty): the script finds it on PATH.
    pub fetch_image: Option<PathBuf>,
    /// `HYDO_RUN_EXIT_ZERO`: `hydo run` exits with status 0 whenever its run finished, whatever
    /// its verdict (Milestone 506; the status before it). False: the verdict's status.
    pub run_exit_zero: bool,
    /// `HYDO_STOP_STATUS`: the exit status of a command that stops before it could do what was
    /// asked (Milestone 520): 2, or 1 when the variable is `1` (the status before hydo 0.15.0).
    pub stop_status: i32,
}

/// The default of `HYDO_RELEASE_URL`: the project's GitHub releases.
pub const RELEASE_URL: &str = "https://github.com/kakoc/hydo/releases/download";

/// The default of `HYDO_RELEASE_API`: the project's releases as JSON (GitHub's API), where
/// `hydo update` and `hydo skill update` find the newest release, which carries the skill.
pub const RELEASE_API: &str = "https://api.github.com/repos/kakoc/hydo/releases";

/// The install cache of the `hydo` command (Milestone 162, docs/design/install-cache.md).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cache {
    /// `HYDO_HOME`: the cache's root. Default (unset or empty) `~/.hydo`.
    pub home: PathBuf,
    /// `HYDO_RELEASE_URL`: releases are fetched from `<url>/v<version>/<file>`. Default (unset
    /// or empty) [`RELEASE_URL`].
    pub release_url: String,
    /// `HYDO_RELEASE_API`: the list of releases (JSON). Default (unset or empty)
    /// [`RELEASE_API`].
    pub release_api: String,
    /// `HYDO_OFFLINE` set and not `0`: never use the network. Default off.
    pub offline: bool,
    /// `HYDO_UPDATE_CHECK`: `hydo doctor` looks for a newer release once a day; `0` turns it
    /// off. Default on.
    pub update_check: bool,
    /// `CLAUDE_CONFIG_DIR`: Claude Code's configuration folder, which `hydo update` also
    /// updates; None (unset or empty): only the folders found in the home directory.
    pub claude_config_dir: Option<PathBuf>,
    /// `GH_TOKEN`, else `GITHUB_TOKEN`: a GitHub token for GitHub's API (Milestone 322); None
    /// (both unset or empty).
    pub github_token: Option<Secret>,
    /// `HYDO_GITHUB_API_STANDIN`: a loopback origin that stands for GitHub's API in tests.
    pub github_api_standin: Option<String>,
}

/// A value that is never shown: its `Debug` prints `<hidden>`, and it has no `Display`.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(s: impl Into<String>) -> Secret {
        Secret(s.into())
    }

    /// The value itself, for the one place that sends it.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("<hidden>")
    }
}

impl Cache {
    pub fn from_env(e: &Env) -> Cache {
        Cache {
            home: e
                .path_nonempty(HYDO_HOME)
                .unwrap_or_else(|| e.home().join(".hydo")),
            release_url: e
                .nonempty(HYDO_RELEASE_URL)
                .unwrap_or_else(|| RELEASE_URL.to_string()),
            release_api: e
                .nonempty(HYDO_RELEASE_API)
                .unwrap_or_else(|| RELEASE_API.to_string()),
            offline: e.set_not_0(HYDO_OFFLINE),
            update_check: e.not_0(HYDO_UPDATE_CHECK),
            claude_config_dir: e.path_nonempty(CLAUDE_CONFIG_DIR),
            github_token: e
                .nonempty(GH_TOKEN)
                .or_else(|| e.nonempty(GITHUB_TOKEN))
                .map(|t| Secret(t.trim().to_string()))
                .filter(|t| !t.0.is_empty()),
            github_api_standin: e.nonempty(HYDO_GITHUB_API_STANDIN),
        }
    }
}

impl Cli {
    pub fn from_env(e: &Env) -> Cli {
        Cli {
            platform: match e.text(HYDO_CLI_PLATFORM).as_deref() {
                Some("linux") => Some(Platform::Linux),
                Some("mac") => Some(Platform::Mac),
                _ => None,
            },
            host_root: e.path_nonempty(HYDO_CLI_HOST_ROOT),
            release_dir: e.path_nonempty(HYDO_RELEASE_DIR),
            chrome: e.path_nonempty(HYDO_CHROME),
            ffmpeg: e.path_nonempty(HYDO_FFMPEG),
            fetch_image: e.path_nonempty(HYDO_FETCH_IMAGE),
            run_exit_zero: e.set_not_0(HYDO_RUN_EXIT_ZERO),
            stop_status: if e.is(HYDO_STOP_STATUS, "1") { 1 } else { 2 },
            findings_store: e
                .path_nonempty(HYDO_FINDINGS_STORE)
                .unwrap_or_else(|| Cache::from_env(e).home.join("findings")),
            cache: Cache::from_env(e),
            init_clock_start: e
                .nonempty(HYDO_INIT_CLOCK_START)
                .and_then(|v| v.trim().parse().ok()),
        }
    }
}
