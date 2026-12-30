//! The leak finder (Milestone 568, tentative number, docs/design/leak-finder.md): with
//! `--leaks`, the host reads each service's counts after every few commands of the workload, from
//! guest memory as the resource account does ([`crate::resources`]), and judges at the verdict
//! whether a count grew with the commands after the warm-up.
//!
//! A reading sends nothing to the guest, so a run without a leak keeps its fingerprint and its
//! control transcript. Every count is the kernel's own and repeats bit for bit, so the test can
//! ask for a rise in every window of the run's second half, with no allowance for noise.
//!
//! The test, for one count of one service:
//!
//! 1. The readings of the service's last process generation count: a reading where the service
//!    has no process is left out, and a new lowest process id (a restart) starts the series
//!    again.
//! 2. The first half of those readings is the warm-up. Connection pools, caches and thread
//!    pools fill there.
//! 3. The second half is cut into [`WINDOWS`] windows of consecutive readings. A window's lowest
//!    value leaves out the requests in flight at a reading.
//! 4. The count leaks when its lowest value rose from each window to the next, by at least
//!    [`Count::min_growth`] in all, at least [`Count::min_per_op`] per command, and the last rise
//!    is at least a quarter of the first: a warm-up slows down, a leak per command does not.
//!    Memory's rises must also be even ([`Count::even`]): it grows in steps when a worker starts
//!    or a heap expands.
//! 5. The reading at the verdict, after the faults healed and the commands ended (`settled`),
//!    confirms it: the count there is still at least the last window's lowest value. Requests
//!    that waited in threads of their own during a pause of a store end when it answers again.
//!
//! Threads, processes, sockets and open files fail a run. Anonymous memory fails it from
//! [`MEMORY_FAIL_KIB`] per command over at least [`MEMORY_FAIL_READINGS`] readings, and is
//! reported below that: a store's page cache and a runtime's heap grow with the commands too.
//! The disk's use and its files are reported only: a database's data grows with its writes.

use crate::resources::{by_pid, service_of, Setup};
use hydo_contracts::stacks::resources as res;
use hydo_results::{DiskCounts, LeakFinding, ResourceSample, ServiceCounts};

/// The windows of the judged half of the readings.
pub const WINDOWS: usize = 4;

/// The fewest readings of one series that the test judges: the warm-up half and two readings in
/// each window.
pub const MIN_READINGS: usize = 4 * WINDOWS;

/// How many times another window's rise the largest rise of memory may be ([`Count::even`]).
pub const EVEN: i128 = 3;

/// The growth of anonymous memory per command, in KiB, from which it fails a run.
pub const MEMORY_FAIL_KIB: f64 = 64.0;

/// The fewest readings from which a growth of anonymous memory fails a run.
pub const MEMORY_FAIL_READINGS: usize = 64;

/// The prefix of a leak's verdict, before the count's key.
pub const VERDICT_PREFIX: &str = "HYDO-ORACLE: VIOLATION [leak.";

/// The leak finder's reading of the stop whose account is `a`.
pub fn sample(setup: &Setup, a: &res::Account, point: String, at: u64, ops: u64) -> ResourceSample {
    let mut services: Vec<(ServiceCounts, Option<u64>)> = setup
        .services
        .iter()
        .map(|(s, _)| {
            (
                ServiceCounts {
                    service: s.clone(),
                    ..ServiceCounts::default()
                },
                None,
            )
        })
        .collect();
    let pids = by_pid(a);
    for p in &a.procs {
        let Some(s) = service_of(&setup.services, &setup.run_dir, &pids, p) else {
            continue;
        };
        if let Some((x, low)) = services.iter_mut().find(|(x, _)| x.service == s) {
            x.processes += 1;
            x.threads += p.threads;
            x.open_files += p.open_files.unwrap_or(0);
            x.rss_kib += p.rss_kib.unwrap_or(0);
            if let Some(n) = p.sockets {
                x.sockets = Some(x.sockets.unwrap_or(0) + n);
            }
            if let Some(n) = p.anon_kib {
                x.anon_kib = Some(x.anon_kib.unwrap_or(0) + n);
            }
            *low = Some(low.map_or(p.pid, |l: u64| l.min(p.pid)));
        }
    }
    let filesystems = setup
        .fs
        .iter()
        .filter_map(|place| {
            let f = a.fs.iter().find(|f| f.dev == place.dev)?;
            Some(DiskCounts {
                dir: place.dir.clone(),
                dev: f.dev.clone(),
                used_kib: f.used_kib,
                inodes_used: f.inodes_used,
            })
        })
        .collect();
    ResourceSample {
        point,
        at,
        ops,
        services: services
            .into_iter()
            .map(|(mut x, low)| {
                x.pid = low;
                x
            })
            .collect(),
        filesystems,
    }
}

/// One kind of count the test judges.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Count {
    Threads,
    Processes,
    Sockets,
    OpenFiles,
    AnonMemory,
    DiskUse,
    DiskFiles,
}

impl Count {
    /// Every count, in the order the verdict names them: the more specific first.
    pub const ALL: [Count; 7] = [
        Count::Threads,
        Count::Processes,
        Count::Sockets,
        Count::OpenFiles,
        Count::AnonMemory,
        Count::DiskUse,
        Count::DiskFiles,
    ];

    /// The words of the count in a sentence.
    pub fn words(self) -> &'static str {
        match self {
            Count::Threads => "threads",
            Count::Processes => "processes",
            Count::Sockets => "sockets",
            Count::OpenFiles => "open files",
            Count::AnonMemory => "anonymous memory",
            Count::DiskUse => "disk use",
            Count::DiskFiles => "files on disk",
        }
    }

    /// The key of the count in the verdict's id (`leak.<service>.<key>`).
    pub fn key(self) -> &'static str {
        match self {
            Count::Threads => "threads",
            Count::Processes => "processes",
            Count::Sockets => "sockets",
            Count::OpenFiles => "open_files",
            Count::AnonMemory => "anon_memory",
            Count::DiskUse => "disk_use",
            Count::DiskFiles => "disk_files",
        }
    }

    fn unit(self) -> &'static str {
        match self {
            Count::Threads => "threads",
            Count::Processes => "processes",
            Count::Sockets => "sockets",
            Count::OpenFiles => "files",
            Count::AnonMemory | Count::DiskUse => "KiB",
            Count::DiskFiles => "files",
        }
    }

    /// Whether a growth of the count fails the run. A file system's use grows with the data a
    /// system stores, so it is reported only.
    pub fn fails(self) -> bool {
        !matches!(self, Count::DiskUse | Count::DiskFiles)
    }

    /// The least growth of the lowest value over the judged half.
    pub fn min_growth(self) -> u64 {
        match self {
            Count::AnonMemory | Count::DiskUse => 1024,
            _ => WINDOWS as u64 - 1,
        }
    }

    /// Whether the rises must be even: memory grows in steps (an allocator's arena, a runtime's
    /// heap, a new worker process), so a growth of memory counts only when no window's rise is
    /// more than [`EVEN`] times another's, as a leak per command rises.
    pub fn even(self) -> bool {
        matches!(self, Count::AnonMemory | Count::DiskUse)
    }

    /// The least growth per command over the judged half that the test reports: a page.
    pub fn min_per_op(self) -> f64 {
        match self {
            Count::AnonMemory | Count::DiskUse => 4.0,
            _ => 0.0,
        }
    }

    /// Whether growth `g` of the count, from a series of `readings`, fails the run. Memory does
    /// only at [`MEMORY_FAIL_KIB`] per command over at least [`MEMORY_FAIL_READINGS`] readings:
    /// a store's page cache follows its data and a runtime's heap fills for a hundred commands
    /// or more, at up to about 30 KiB per command in the measurements (docs/design/leak-finder.md).
    pub fn fails_with(self, g: &Growth, readings: usize) -> bool {
        match self {
            Count::AnonMemory => g.per_op >= MEMORY_FAIL_KIB && readings >= MEMORY_FAIL_READINGS,
            c => c.fails(),
        }
    }

    fn of_service(self, s: &ServiceCounts) -> Option<u64> {
        match self {
            Count::Threads => Some(s.threads),
            Count::Processes => Some(s.processes),
            Count::Sockets => s.sockets,
            Count::OpenFiles => Some(s.open_files),
            Count::AnonMemory => s.anon_kib,
            Count::DiskUse | Count::DiskFiles => None,
        }
    }

    fn of_disk(self, d: &DiskCounts) -> Option<u64> {
        match self {
            Count::DiskUse => Some(d.used_kib),
            Count::DiskFiles => Some(d.inodes_used),
            _ => None,
        }
    }
}

/// One reading of one count: the stop, the commands ended, the value.
#[derive(Clone, Debug, PartialEq)]
pub struct Point {
    pub point: String,
    pub ops: u64,
    pub value: u64,
}

/// What [`test`] found in one series.
#[derive(Clone, Debug, PartialEq)]
pub struct Growth {
    pub from: u64,
    pub to: u64,
    pub ops_from: u64,
    pub ops_to: u64,
    pub point_from: String,
    pub point_to: String,
    pub readings: u64,
    pub windows_up: u64,
    pub per_op: f64,
    /// The lowest value of the last window.
    pub floor: u64,
}

/// The test of one series (the module's documentation): Some when the count grew with the
/// commands after the warm-up.
pub fn test(c: Count, series: &[Point]) -> Option<Growth> {
    if series.len() < MIN_READINGS {
        return None;
    }
    let tail = &series[series.len() / 2..];
    let n = tail.len();
    let mins: Vec<u64> = (0..WINDOWS)
        .map(|j| {
            tail[j * n / WINDOWS..(j + 1) * n / WINDOWS]
                .iter()
                .map(|p| p.value)
                .min()
                .unwrap_or(0)
        })
        .collect();
    let rises: Vec<i128> = mins
        .windows(2)
        .map(|w| w[1] as i128 - w[0] as i128)
        .collect();
    let up = rises.iter().filter(|&&r| r > 0).count() as u64;
    let last = &tail[n - 1];
    let first = &tail[0];
    let growth = mins[WINDOWS - 1].saturating_sub(mins[0]);
    let ops = last.ops.saturating_sub(first.ops).max(1);
    let per_op = last.value.saturating_sub(mins[0]) as f64 / ops as f64;
    let leak = up == WINDOWS as u64 - 1
        && growth >= c.min_growth()
        && per_op >= c.min_per_op()
        && rises[WINDOWS - 2] * 4 >= rises[0]
        && (!c.even() || rises.iter().max() <= rises.iter().min().map(|m| m * EVEN).as_ref());
    leak.then(|| Growth {
        from: mins[0],
        to: last.value,
        ops_from: first.ops,
        ops_to: last.ops,
        point_from: first.point.clone(),
        point_to: last.point.clone(),
        readings: n as u64,
        windows_up: up,
        per_op,
        floor: mins[WINDOWS - 1],
    })
}

/// The readings of `service`'s last process generation (the module's documentation, step 1),
/// and the generation's lowest process id.
fn service_series(
    samples: &[ResourceSample],
    service: &str,
    c: Count,
) -> (Vec<Point>, Option<u64>) {
    let mut out: Vec<Point> = Vec::new();
    let mut gen: Option<u64> = None;
    for s in samples {
        let Some(x) = s
            .services
            .iter()
            .find(|x| x.service == service && x.processes > 0)
        else {
            continue;
        };
        if x.pid != gen {
            out.clear();
            gen = x.pid;
        }
        if let Some(v) = c.of_service(x) {
            out.push(Point {
                point: s.point.clone(),
                ops: s.ops,
                value: v,
            });
        }
    }
    (out, gen)
}

fn disk_series(samples: &[ResourceSample], dir: &str, c: Count) -> Vec<Point> {
    samples
        .iter()
        .filter_map(|s| {
            let d = s.filesystems.iter().find(|d| d.dir == dir)?;
            Some(Point {
                point: s.point.clone(),
                ops: s.ops,
                value: c.of_disk(d)?,
            })
        })
        .collect()
}

/// A number of the count for people: KiB as they are, other counts as whole numbers.
fn rate(per_op: f64) -> String {
    if per_op >= 10.0 {
        format!("{per_op:.0}")
    } else {
        format!("{per_op:.2}")
    }
}

/// Why a growth that the test found does not fail the run; None when it does.
fn reported_only(c: Count, g: &Growth, readings: usize, settled: Option<u64>) -> Option<String> {
    if !c.fails() {
        return Some("a store's data grows its file system too".into());
    }
    if !c.fails_with(g, readings) {
        return Some(format!(
            "memory fails a run from {MEMORY_FAIL_KIB:.0} KiB per command over \
             {MEMORY_FAIL_READINGS} readings; a cache or a runtime's heap grows slower"
        ));
    }
    match settled {
        None => {
            Some("no reading at the verdict of the same processes, which would confirm it".into())
        }
        Some(v) if v < g.floor => Some(format!(
            "it was back to {v} at the verdict, after the faults healed and the commands ended: \
             work that waited, not a leak"
        )),
        Some(_) => None,
    }
}

fn finding(what: &str, c: Count, g: Growth, readings: usize, settled: Option<u64>) -> LeakFinding {
    let why = reported_only(c, &g, readings, settled);
    let fails = why.is_none();
    let whose = if what.starts_with('/') {
        format!("the file system at {what}:")
    } else {
        format!("{what}'s")
    };
    let message = format!(
        "{whose} {} grew from {} to {} {} while {} commands ended after the warm-up ({} {} per \
         command; the lowest value rose in each of the {WINDOWS} windows), from {} to {}",
        c.words(),
        g.from,
        g.to,
        c.unit(),
        g.ops_to - g.ops_from,
        rate(g.per_op),
        c.unit(),
        g.point_from,
        g.point_to
    );
    LeakFinding {
        what: what.to_string(),
        count: c.words().to_string(),
        unit: c.unit().to_string(),
        from: g.from,
        to: g.to,
        ops_from: g.ops_from,
        ops_to: g.ops_to,
        point_from: g.point_from,
        point_to: g.point_to,
        readings: g.readings,
        windows: WINDOWS as u64,
        windows_up: g.windows_up,
        key: format!("{what}.{}", c.key()),
        fails,
        settled,
        reported_only: why,
        message,
    }
}

/// The counts of `samples` that grew with the commands, each service's in the manifest's order
/// and each count in [`Count::ALL`]'s, then the file systems'; and a note when there were too
/// few readings to judge. A socket leak grows the open files too: only the sockets are named.
///
/// `settled` is the reading at the verdict, after the faults healed and the commands ended. A
/// growth fails the run only when the count there is still at least the last window's lowest
/// value: a pause of a store makes each request wait in a thread of its own, and those threads
/// end when the store answers again.
pub fn judge(
    samples: &[ResourceSample],
    settled: Option<&ResourceSample>,
) -> (Vec<LeakFinding>, Vec<String>) {
    let mut out = Vec::new();
    let mut notes = Vec::new();
    if samples.len() < MIN_READINGS {
        notes.push(format!(
            "the leak finder judged nothing: the run had {} readings, and the test needs at least \
             {MIN_READINGS} (a longer workload, or readings after fewer commands with --leaks=N)",
            samples.len()
        ));
        return (out, notes);
    }
    let services: Vec<String> = samples[0]
        .services
        .iter()
        .map(|s| s.service.clone())
        .collect();
    for s in &services {
        let mut sockets = false;
        for c in Count::ALL.iter().filter(|c| c.fails()) {
            if *c == Count::OpenFiles && sockets {
                continue;
            }
            let (series, gen) = service_series(samples, s, *c);
            if let Some(g) = test(*c, &series) {
                sockets |= *c == Count::Sockets;
                let end = settled
                    .and_then(|e| e.services.iter().find(|x| x.service == *s))
                    .filter(|x| x.processes > 0 && x.pid == gen)
                    .and_then(|x| c.of_service(x));
                out.push(finding(s, *c, g, series.len(), end));
            }
        }
    }
    let dirs: Vec<String> = samples[0]
        .filesystems
        .iter()
        .map(|d| d.dir.clone())
        .collect();
    for d in &dirs {
        for c in [Count::DiskUse, Count::DiskFiles] {
            let series = disk_series(samples, d, c);
            if let Some(g) = test(c, &series) {
                let end = settled
                    .and_then(|e| e.filesystems.iter().find(|x| x.dir == *d))
                    .and_then(|x| c.of_disk(x));
                out.push(finding(d, c, g, series.len(), end));
            }
        }
    }
    (out, notes)
}

/// The verdict of a run whose verdict was `OK` and whose counts leaked: the first finding that
/// fails a run. None when none does.
pub fn verdict(found: &[LeakFinding]) -> Option<String> {
    let f = found.iter().find(|f| f.fails)?;
    Some(format!("{VERDICT_PREFIX}{}] {}", f.key, f.message))
}

/// The lines `hydo run` prints for the leak finder's readings and findings.
pub fn lines(r: &hydo_results::RunResources) -> Vec<String> {
    let Some(every) = r.leak_every else {
        return Vec::new();
    };
    let mut out = vec![format!(
        "leaks: {} readings, one after every {every} command{} of the workload",
        r.samples.len(),
        if every == 1 { "" } else { "s" }
    )];
    if r.leaks.is_empty() && r.samples.len() >= MIN_READINGS {
        out.push("leaks: no count grew with the commands after the warm-up".into());
    }
    for f in &r.leaks {
        let why = match &f.reported_only {
            Some(w) => format!(" (reported only: {w})"),
            None => String::new(),
        };
        out.push(format!("leaks: {}{why}", f.message));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn series(values: &[u64]) -> Vec<Point> {
        values
            .iter()
            .enumerate()
            .map(|(i, v)| Point {
                point: format!("run:{}", 100 + i),
                ops: i as u64 + 1,
                value: *v,
            })
            .collect()
    }

    #[test]
    fn a_step_of_memory_is_no_growth() {
        // a worker that starts late: Kanboard's PHP after a restart, rises of 12, 36 and 7,720 KiB
        let mut v: Vec<u64> = (0..120).map(|i| 28_000 + i).collect();
        for x in v.iter_mut().skip(100) {
            *x += 7_700;
        }
        assert_eq!(test(Count::AnonMemory, &series(&v)), None);
        // the same step in open files is a growth (and the reading at the verdict judges it)
        let f: Vec<u64> = (0..40)
            .map(|i| 10 + i / 5 + if i >= 35 { 8 } else { 0 })
            .collect();
        assert!(test(Count::OpenFiles, &series(&f)).is_some());
    }

    #[test]
    fn a_growth_back_down_at_the_verdict_is_reported_only() {
        let samples: Vec<ResourceSample> = (0..40u64)
            .map(|i| ResourceSample {
                point: format!("run:{}", 1000 + i * 10),
                at: i,
                ops: i + 1,
                services: vec![ServiceCounts {
                    threads: if i < 20 { 2 } else { i - 17 },
                    ..counts(50, 10)
                }],
                filesystems: vec![],
            })
            .collect();
        let mut end = samples[39].clone();
        end.services[0].threads = 2;
        let (f, _) = judge(&samples, Some(&end));
        assert_eq!(f.len(), 1);
        assert!(!f[0].fails);
        assert_eq!(f[0].settled, Some(2));
        assert!(f[0]
            .reported_only
            .as_deref()
            .unwrap()
            .starts_with("it was back to 2"));
        assert_eq!(verdict(&f), None);
        let (f, _) = judge(&samples, None);
        assert!(!f[0].fails, "nothing confirms it");
        let (f, _) = judge(&samples, samples.last());
        assert!(f[0].fails);
    }

    #[test]
    fn one_file_per_command_is_a_leak() {
        // warm-up, then one more file per command, with a request in flight now and then
        let v: Vec<u64> = (0..32)
            .map(|i| 10 + i + if i % 3 == 0 { 1 } else { 0 })
            .collect();
        let g = test(Count::OpenFiles, &series(&v)).expect("a leak");
        assert_eq!((g.from, g.to, g.windows_up), (26, 41, 3));
        assert_eq!((g.ops_from, g.ops_to), (17, 32));
    }

    #[test]
    fn a_warm_up_and_requests_in_flight_are_no_leak() {
        // a pool that fills to 20 and stays there, with 0 to 3 requests in flight
        let v: Vec<u64> = (0..40).map(|i| (5 + i).min(20) + (i * 7) % 4).collect();
        assert_eq!(test(Count::OpenFiles, &series(&v)), None);
        // a warm-up that slows down: 10 per window, then 4, 2, 1
        let mut v = Vec::new();
        for (w, step) in [(0, 0), (1, 10), (2, 4), (3, 2), (4, 1)] {
            let _ = w;
            let base = v.last().copied().unwrap_or(100);
            for _ in 0..8 {
                v.push(base + step);
            }
        }
        assert_eq!(v.len(), 40);
        assert_eq!(test(Count::Threads, &series(&v)), None);
        assert_eq!(
            test(Count::Threads, &series(&v[..10])),
            None,
            "too few readings"
        );
    }

    #[test]
    fn memory_fails_only_at_64_kib_per_command_over_64_readings() {
        let page: Vec<u64> = (0..32).map(|i| 50_000 + i * 2).collect();
        assert_eq!(
            test(Count::AnonMemory, &series(&page)),
            None,
            "less than a page"
        );
        // a cache that follows the data: reported, does not fail
        let cache: Vec<u64> = (0..80).map(|i| 50_000 + i * 40).collect();
        let g = test(Count::AnonMemory, &series(&cache)).expect("a growth");
        assert!(!Count::AnonMemory.fails_with(&g, 80));
        // a buffer of 128 KiB per command fails a long run, not a short one
        let leak: Vec<u64> = (0..80).map(|i| 50_000 + i * 128).collect();
        let g = test(Count::AnonMemory, &series(&leak)).expect("a growth");
        assert!(Count::AnonMemory.fails_with(&g, 80));
        let g = test(Count::AnonMemory, &series(&leak[..32])).expect("a growth");
        assert!(!Count::AnonMemory.fails_with(&g, 32));
    }

    fn counts(pid: u64, files: u64) -> ServiceCounts {
        ServiceCounts {
            service: "front".into(),
            processes: 1,
            threads: 4,
            open_files: files,
            sockets: Some(files - 5),
            rss_kib: 4096,
            anon_kib: Some(1024),
            pid: Some(pid),
        }
    }

    #[test]
    fn a_restart_starts_the_series_again_and_sockets_are_named_before_open_files() {
        let mut samples: Vec<ResourceSample> = (0..40u64)
            .map(|i| ResourceSample {
                point: format!("run:{}", 1000 + i * 10),
                at: i,
                ops: i + 1,
                services: vec![counts(if i < 10 { 50 } else { 90 }, 10 + i)],
                filesystems: vec![],
            })
            .collect();
        let end = samples.last().cloned();
        let (f, notes) = judge(&samples, end.as_ref());
        assert!(notes.is_empty());
        assert_eq!(f.len(), 1, "{f:?}");
        assert_eq!(f[0].key, "front.sockets");
        assert_eq!(
            (f[0].ops_from, f[0].ops_to),
            (26, 40),
            "the second generation's half"
        );
        let v = verdict(&f).unwrap();
        assert!(
            v.starts_with(
                "HYDO-ORACLE: VIOLATION [leak.front.sockets] front's sockets grew from 30 to 44 \
                 sockets while 14 commands ended after the warm-up (1.00 sockets per command"
            ),
            "{v}"
        );
        // a restart late in the run leaves too few readings of the last generation
        samples[35].services[0].pid = Some(91);
        assert!(judge(&samples, end.as_ref()).0.is_empty());
        let (f, notes) = judge(&samples[..5], None);
        assert!(f.is_empty());
        assert!(notes[0].starts_with("the leak finder judged nothing: the run had 5 readings"));
    }
}
