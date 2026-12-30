//! The resource account of a run (Milestone 406, docs/design/resource-account.md): at each
//! service's exit and at the stop where the verdict is given, the engine writes the stop's state
//! (`DUMP`, which only reads the guest) and the host reads each service's processes, threads,
//! resident memory and open files, and each `storage:` file system's use, from it
//! (`hydo_contracts::stacks::resources`). No command reaches the guest and the control transcript
//! does not change, so no fingerprint moves.
//!
//! It needs the guest kernel's `System.map` beside the kernel (`<kernel>.System.map`, as
//! `hydo inspect stacks` does) and, for a kernel without BTF in its image (KVM's), its layouts
//! (`<kernel>.btf`). Without the map the account is not taken. `HYDO_RESOURCES=0` turns it off.

use crate::plan::Plan;
use hydo_agent_proto::msg::Exit;
use hydo_contracts::stacks::resources as res;
use hydo_engine::lockstep::Lockstep;
use hydo_engine::EngineError;
use hydo_results::{
    FileSystemUse, Inspect, ResourceAccount, RunPoint, RunResources, ServiceResources,
};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The most stops one run reads (each writes the guest's RAM to a file once).
pub const MAX_ACCOUNTS: usize = 8;

/// The file of a run's accounts beside its other files (`<prefix>resources.json`).
pub fn file_name(prefix: &str) -> String {
    format!("{prefix}resources.json")
}

/// Milestone 466: the file of the stacks at the engine's end beside a run's other files
/// (`<prefix>stacks-at-end.json`), an `inspect` document of the op `stacks`.
pub fn stacks_file_name(prefix: &str) -> String {
    format!("{prefix}{STACKS_AT_END}")
}

/// Milestone 466: the name of the stacks at the engine's end in a run's directory.
pub const STACKS_AT_END: &str = "stacks-at-end.json";

/// Milestone 484 (tentative number): the name of the summary of a phase's last exits where it
/// used up the engine's exit budget, in a run's directory ([`Taker::with_engine_log`]).
pub const BUDGET_AT_END: &str = "budget-at-end.json";

/// The most frames of one stack at the engine's end (`hydo inspect stacks`'s default).
pub const STACK_FRAMES: usize = 48;

/// Milestone 466: the note of the stacks at the engine's end.
pub const STACKS_NOTE: &str =
    "read where the engine ended the run (a SPIN, its exit budget or its \
     time limit), from the guest's memory at that stop; nothing was sent to the guest";

/// Milestone 484 (tentative number): the name of a user-mode address `pc` from the stacks at the
/// engine's end: the function of a frame there, else the program of the thread that a vCPU ran
/// in user mode (`in <program> (<comm>)`).
fn user_pc_name(s: &hydo_results::InspectStacks, pc: u64) -> Option<String> {
    let same = |a: &str| u64::from_str_radix(a.trim_start_matches("0x"), 16).ok() == Some(pc);
    if let Some(f) = s
        .threads
        .iter()
        .flat_map(|t| t.user.iter())
        .find(|f| same(&f.pc) && f.function.is_some())
    {
        return f.function.clone();
    }
    let v = s.vcpus.iter().find(|v| v.mode == "user")?;
    let t = s.threads.iter().find(|t| t.tid == v.tid)?;
    Some(match &t.program {
        Some(p) => format!("in {p} ({})", t.comm),
        None => format!("in {}", t.comm),
    })
}

/// One file system the account names: its device, its mount point and the services whose
/// storage is on it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FsPlace {
    pub dev: String,
    pub dir: String,
    pub services: Vec<String>,
    /// A service's own file system (`storage: {dir:, size_mib:}`); else the data disk's.
    pub own: bool,
}

/// Milestone 511 (tentative number): the line that says a command's runs take no resource
/// account, with the reason `why` ([`Setup::of`]'s).
pub fn off_line(why: &str) -> String {
    format!(
        "no resource account (each service's processes, memory and open files at its exit and at \
         the verdict) in these runs: {why}. A release's guest kernels have it beside them; \
         HYDO_RESOURCES=0 turns the account and this line off"
    )
}

/// What the account needs of an image and its kernel, read once per engine.
#[derive(Clone, Debug)]
pub struct Setup {
    kernel_map: String,
    kernel_btf: Option<Vec<u8>>,
    /// Each service and its log.
    pub(crate) services: Vec<(String, String)>,
    pub(crate) fs: Vec<FsPlace>,
    /// Milestone 568 (tentative number): the run directory (`$H`, `/tmp/hydo`), where the
    /// workload's commands write their output (`compose/log.<entry>`).
    pub(crate) run_dir: String,
    /// Milestone 466: the image's root tree on the host (`<name>-root`, which `hydo build`
    /// keeps), whose programs name the frames of the stacks at the engine's end.
    root: Option<PathBuf>,
}

/// The kernel's name of a device (`/dev/vda5` -> `vda5`).
fn dev_name(dev: &str) -> String {
    dev.rsplit('/').next().unwrap_or(dev).to_string()
}

impl Setup {
    /// The setup of `plan` on `kernel`; Err(why) when the kernel has no `System.map` beside it.
    pub fn of(plan: &Plan, kernel: &Path) -> Result<Setup, String> {
        let beside = |ext: &str| {
            let mut k = kernel.as_os_str().to_owned();
            k.push(ext);
            PathBuf::from(k)
        };
        let map = beside(".System.map");
        let kernel_map = std::fs::read_to_string(&map).map_err(|_| {
            format!(
                "the guest kernel's symbols are not beside it ({} is missing)",
                map.display()
            )
        })?;
        let kernel_btf = std::fs::read(beside(".btf")).ok();
        let l = &plan.layout;
        let services = plan
            .services
            .iter()
            .map(|s| (s.name.clone(), l.log_of(&s.name)))
            .collect();
        let mut fs = vec![FsPlace {
            dev: dev_name(&l.data_dev),
            dir: l.data_dir.clone(),
            services: Vec::new(),
            own: false,
        }];
        for st in &plan.storage {
            match st.dev(l) {
                Some(d) => fs.push(FsPlace {
                    dev: dev_name(&d),
                    dir: st.dir.clone(),
                    services: vec![st.svc.clone()],
                    own: true,
                }),
                None => fs[0].services.push(st.svc.clone()),
            }
        }
        Ok(Setup {
            kernel_map,
            kernel_btf,
            services,
            fs,
            run_dir: l.dir.clone(),
            root: None,
        })
    }

    /// Milestone 466: the image whose root tree names the programs' frames.
    pub fn with_image(mut self, image: &Path) -> Setup {
        self.root = hydo_contracts::stacks::root_of(image);
        self
    }

    /// For tests: a setup with these services (name, log) and file systems.
    pub fn with(services: Vec<(String, String)>, fs: Vec<FsPlace>) -> Setup {
        Setup {
            kernel_map: String::new(),
            kernel_btf: None,
            services,
            fs,
            run_dir: "/tmp/hydo".into(),
            root: None,
        }
    }
}

/// Milestone 568 (tentative number): whether `out`, a path within its file system, is in the run
/// directory `dir` (`/tmp/hydo` reads `/hydo/...` when `/tmp` is a mount of its own).
fn in_run_dir(dir: &str, out: &str) -> bool {
    let dir = dir.trim_end_matches('/');
    dir.char_indices()
        .filter(|(_, c)| *c == '/')
        .any(|(i, _)| out.starts_with(&format!("{}/", &dir[i..])))
}

/// What a process's standard output says about it.
enum Out<'a> {
    /// It is the service's log.
    Service(&'a str),
    /// It is another log or another file of the run directory: hydo's own process, such as a
    /// command of the workload (`compose/log.<entry>`).
    Hydo,
    /// A pipe, `/dev/null`, or a file elsewhere: its parent may tell.
    Unknown,
}

fn by_output<'a>(services: &'a [(String, String)], run_dir: &str, p: &res::Proc) -> Out<'a> {
    let Some(out) = &p.stdout else {
        return Out::Unknown;
    };
    // the path within its file system: a log under a mount point reads without it
    if let Some((s, _)) = services
        .iter()
        .find(|(s, log)| out.ends_with(&format!("/{s}.log")) && log.ends_with(out.as_str()))
    {
        return Out::Service(s);
    }
    if out.ends_with(".log") || in_run_dir(run_dir, out) {
        return Out::Hydo;
    }
    Out::Unknown
}

/// The service of process `p` among `procs` (the processes of one stop, by process id): the
/// service whose log it writes, or, when its output says nothing (a pipe, `/dev/null`), the
/// nearest ancestor's whose output does (Milestone 568, tentative number). A process whose
/// output, or whose nearest such ancestor's output, is another file of the run directory
/// `run_dir` is hydo's own: a command of the workload writes `compose/log.<entry>` there. When
/// no ancestor tells, its environment's `HYDO_SVC` names the service, as for a daemon that
/// closed its output (Milestone 406). Every process hydo starts inherits `HYDO_SVC` of the last
/// service started, so a process of busybox, hydo's own shell and tools, is named by its output
/// only.
pub(crate) fn service_of<'a>(
    services: &'a [(String, String)],
    run_dir: &str,
    procs: &std::collections::BTreeMap<u64, &res::Proc>,
    p: &res::Proc,
) -> Option<&'a str> {
    let mut at = p;
    for _ in 0..64 {
        match by_output(services, run_dir, at) {
            Out::Service(s) => return Some(s),
            Out::Hydo => return None,
            Out::Unknown => {}
        }
        match at.ppid.filter(|&pp| pp > 1).and_then(|pp| procs.get(&pp)) {
            Some(parent) => at = parent,
            None => break,
        }
    }
    if p.program
        .as_deref()
        .is_some_and(|x| x.ends_with("/busybox"))
    {
        return None;
    }
    let env = p.service_env.as_deref()?;
    services
        .iter()
        .find(|(s, _)| s == env)
        .map(|(s, _)| s.as_str())
}

/// The processes of an account by process id, for [`service_of`].
pub(crate) fn by_pid(a: &res::Account) -> std::collections::BTreeMap<u64, &res::Proc> {
    a.procs.iter().map(|p| (p.pid, p)).collect()
}

/// The account of one stop from what the dump gave: every service of the setup, in its order,
/// and every file system it names that is mounted.
pub fn account(setup: &Setup, a: &res::Account) -> (Vec<ServiceResources>, Vec<FileSystemUse>) {
    let mut svcs: Vec<ServiceResources> = setup
        .services
        .iter()
        .map(|(s, _)| ServiceResources {
            service: s.clone(),
            ..ServiceResources::default()
        })
        .collect();
    let mut most: std::collections::BTreeMap<String, u64> = std::collections::BTreeMap::new();
    let pids = by_pid(a);
    for p in &a.procs {
        let Some(s) = service_of(&setup.services, &setup.run_dir, &pids, p) else {
            continue;
        };
        if let Some(x) = svcs.iter_mut().find(|x| x.service == s) {
            if x.processes == 0 || p.threads > most.get(s).copied().unwrap_or(0) {
                most.insert(s.to_string(), p.threads);
                x.program = p.program.clone().or_else(|| Some(p.comm.clone()));
            }
            x.processes += 1;
            x.threads += p.threads;
            x.rss_kib += p.rss_kib.unwrap_or(0);
            x.open_files += p.open_files.unwrap_or(0);
        }
    }
    let mut fs = Vec::new();
    for place in &setup.fs {
        let Some(f) = a.fs.iter().find(|f| f.dev == place.dev) else {
            continue;
        };
        fs.push(FileSystemUse {
            services: place.services.clone(),
            own: place.own,
            dir: place.dir.clone(),
            dev: f.dev.clone(),
            size_kib: f.size_kib,
            used_kib: f.used_kib,
            avail_kib: f.avail_kib,
            inodes: f.inodes,
            inodes_used: f.inodes_used,
            full: is_full(f.size_kib, f.used_kib, f.inodes, f.inodes_used),
        });
    }
    (svcs, fs)
}

/// At least 95 % used (ext4 keeps 5 % for privileged writers by default), or no inode free.
pub fn is_full(size: u64, used: u64, inodes: u64, inodes_used: u64) -> bool {
    (size > 0 && used * 100 >= size * 95) || (inodes > 0 && inodes_used >= inodes)
}

/// Whether the host asks the engine `kind` to read each account itself (`RESOURCES`): the Mac
/// engine since Milestone 511, hvx since Milestone 537 and the KVM engine since Milestone 534
/// (tentative numbers). An engine that refuses (an older program, or one whose reading fails)
/// gets `DUMP`s for the rest of the run, so an older engine keeps working.
pub fn reads_in_engine(kind: hydo_engine::EngineKind) -> bool {
    matches!(
        kind,
        hydo_engine::EngineKind::Hvm | hydo_engine::EngineKind::Hvx | hydo_engine::EngineKind::Kvm
    )
}

/// The accounts of one engine run, taken at its stops.
pub struct Taker {
    setup: Arc<Setup>,
    /// Where the engine writes the dump (removed after each reading).
    dump: PathBuf,
    pub out: RunResources,
    /// The engine refused a dump: no more are asked for.
    off: bool,
    /// The (conversation, service, status) of each exit read: a service that ends the same way
    /// again in the same conversation is not read again.
    exits: BTreeSet<(String, String, u64)>,
    more: usize,
    /// Milestone 449: false for a taker that reads only the logs at the engine's end (a
    /// worker's boot), and takes no account.
    accounts: bool,
    /// Milestone 466: where the stacks at the engine's end go ([`Taker::at_engine_end`]).
    stacks: Option<PathBuf>,
    /// Milestone 484 (tentative number): the engine's diagnostics and their length when the
    /// run started ([`Taker::with_engine_log`]).
    engine_log: Option<(PathBuf, u64)>,
    /// Milestone 511 (tentative number): the engine reads the account itself (`RESOURCES`)
    /// instead of writing the guest's RAM to a file ([`Taker::in_engine`]).
    in_engine: bool,
    /// Milestone 568 (tentative number): the leak finder reads the counts after every this many
    /// of the workload's commands ([`Taker::with_leaks`]); None: off.
    leak_every: Option<u64>,
}

/// Milestone 563 (tentative number): what a [`Taker`] read up to a stop of its run, kept with a
/// snapshot taken there. A run that continues from the snapshot starts its taker from it
/// ([`Taker::resume`]). Its account then holds the readings before the snapshot, which its engine
/// does not run again, and is the account of its run from S1.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Progress {
    out: RunResources,
    off: bool,
    exits: BTreeSet<(String, String, u64)>,
    more: usize,
    in_engine: bool,
}

impl Taker {
    /// Milestone 568 (tentative number): the leak finder's readings, one after every `every`
    /// commands of the workload ([`Taker::ops`]); 0 or None: off.
    pub fn with_leaks(mut self, every: Option<u64>) -> Taker {
        self.leak_every = every.filter(|&e| e > 0);
        self.out.leak_every = self.leak_every;
        self
    }

    /// Milestone 568 (tentative number): the leak finder's reading at the stop where the verdict
    /// is given (`settled`), after the faults healed and the commands ended. Read once.
    pub fn settle(
        &mut self,
        ls: &mut Lockstep<'_>,
        conv: &str,
        n: u64,
        at: u64,
    ) -> Result<(), EngineError> {
        if self.leak_every.is_none() || self.out.settled.is_some() {
            return Ok(());
        }
        let ops = self.out.samples.last().map(|s| s.ops).unwrap_or(0);
        if let Some(a) = self.read(ls)? {
            self.out.settled = Some(crate::leaks::sample(
                &self.setup,
                &a,
                format!("{conv}:{n}"),
                at,
                ops,
            ));
        }
        Ok(())
    }

    /// Milestone 568: whether the leak finder reads at the workload's commands.
    pub fn leaks_on(&self) -> bool {
        self.leak_every.is_some()
    }

    /// Milestone 568 (tentative number): the verdict in place of `v` when `v` is OK and a count
    /// leaked ([`crate::leaks::verdict`]); None otherwise.
    pub fn leak_verdict(&self, v: &str) -> Option<String> {
        self.leak_every?;
        if !v.contains("HYDO-ORACLE: OK") {
            return None;
        }
        crate::leaks::verdict(&crate::leaks::judge(&self.out.samples, self.out.settled.as_ref()).0)
    }

    /// Milestone 568 (tentative number): the host saw the `ops`-th command of the workload end at
    /// this stop of conversation `conv`: read the counts when `ops` reached the next multiple of
    /// the leak finder's `every`. Only the run's conversation is read: a recovery boot runs no
    /// workload command. The readings are not among the [`MAX_ACCOUNTS`] accounts.
    pub fn ops(
        &mut self,
        ls: &mut Lockstep<'_>,
        conv: &str,
        n: u64,
        at: u64,
        ops: u64,
    ) -> Result<(), EngineError> {
        let Some(every) = self.leak_every else {
            return Ok(());
        };
        if conv != "run" || self.off || !self.accounts {
            return Ok(());
        }
        let last = self.out.samples.last().map(|s| s.ops).unwrap_or(0);
        if ops / every <= last / every {
            return Ok(());
        }
        if let Some(a) = self.read(ls)? {
            self.out.samples.push(crate::leaks::sample(
                &self.setup,
                &a,
                format!("{conv}:{n}"),
                at,
                ops,
            ));
        }
        Ok(())
    }

    /// Milestone 563 (tentative number): what this taker read so far ([`Progress`]).
    pub fn progress(&self) -> Progress {
        Progress {
            out: self.out.clone(),
            off: self.off,
            exits: self.exits.clone(),
            more: self.more,
            in_engine: self.in_engine,
        }
    }

    /// Milestone 563 (tentative number): this taker goes on from `p`, the progress of the run
    /// whose snapshot its run continues from.
    pub fn resume(mut self, p: &Progress) -> Taker {
        self.out = p.out.clone();
        self.off = p.off;
        self.exits = p.exits.clone();
        self.more = p.more;
        self.in_engine = p.in_engine;
        self
    }

    pub fn new(setup: Arc<Setup>, dump: PathBuf) -> Taker {
        Taker {
            setup,
            dump,
            out: RunResources::default(),
            off: false,
            exits: BTreeSet::new(),
            more: 0,
            accounts: true,
            stacks: None,
            engine_log: None,
            in_engine: false,
            leak_every: None,
        }
    }

    /// Milestone 511 (tentative number): ask the engine to read each account from the guest RAM
    /// it maps (`RESOURCES`, every engine: [`reads_in_engine`]) instead of writing the RAM to a
    /// file (`DUMP`) that
    /// this host reads and deletes. On the Mac those writes and deletes were about half of a
    /// short run. The reading is the same code over the same bytes, so every account is the
    /// same. An engine that refuses (one without it, or a reading that fails) gets `DUMP`s from
    /// then on, as before.
    pub fn in_engine(mut self, on: bool) -> Taker {
        self.in_engine = on;
        self
    }

    /// Milestone 484 (tentative number): the engine writes its diagnostics to `log`; at a stop
    /// where the engine ended the run, the summary of the phase's last exits that it wrote
    /// there since now ([`hydo_engine::budget`]) goes beside the stacks file as
    /// [`BUDGET_AT_END`], with the guest kernel's names of its addresses.
    pub fn with_engine_log(mut self, log: PathBuf) -> Taker {
        let len = std::fs::metadata(&log).map(|m| m.len()).unwrap_or(0);
        self.engine_log = Some((log, len));
        self
    }

    /// Milestone 466: at a stop where the engine ended the run, every thread's stack goes to
    /// `file` too ([`Taker::at_engine_end`]).
    pub fn with_stacks(mut self, file: PathBuf) -> Taker {
        self.stacks = Some(file);
        self
    }

    /// Milestone 449: a taker that only reads the logs at the engine's end
    /// ([`Taker::at_engine_end`]).
    pub fn logs_only(mut self) -> Taker {
        self.accounts = false;
        self
    }

    /// The accounts and notes of the run, with a note of the exits that were not read.
    pub fn finish(mut self) -> RunResources {
        if self.leak_every.is_some() {
            let (found, notes) = crate::leaks::judge(&self.out.samples, self.out.settled.as_ref());
            self.out.leaks = found;
            for n in notes {
                if !self.out.notes.contains(&n) {
                    self.out.notes.push(n);
                }
            }
        }
        if self.more > 0 {
            self.out.notes.push(format!(
                "{} more stops were not read (at most {MAX_ACCOUNTS} a run)",
                self.more
            ));
        }
        self.out
    }

    /// A service's process ended (`exit` at this stop of conversation `conv`).
    pub fn exit(
        &mut self,
        ls: &mut Lockstep<'_>,
        conv: &str,
        n: u64,
        e: &Exit,
    ) -> Result<(), EngineError> {
        if !self.setup.services.iter().any(|(s, _)| *s == e.h) {
            return Ok(());
        }
        let key = (conv.to_string(), e.h.clone(), e.status as u64);
        if !self.exits.insert(key) {
            return Ok(());
        }
        let mut acc = ResourceAccount {
            at: "exit".into(),
            point: format!("{conv}:{n}"),
            service: Some(e.h.clone()),
            status: Some(e.status as u64),
            signal: e.sig.map(u64::from),
            ..ResourceAccount::default()
        };
        if self.take(ls, &mut acc)? {
            self.out.accounts.push(acc);
        }
        Ok(())
    }

    /// The stop where the verdict is given.
    pub fn end(&mut self, ls: &mut Lockstep<'_>, conv: &str, n: u64) -> Result<(), EngineError> {
        let mut acc = ResourceAccount {
            at: "end".into(),
            point: format!("{conv}:{n}"),
            ..ResourceAccount::default()
        };
        // the end is read even when the exits used up the run's readings
        if self.out.accounts.len() >= MAX_ACCOUNTS {
            self.out.accounts.remove(0);
            self.more += 1;
        }
        if self.take(ls, &mut acc)? {
            self.out.accounts.push(acc);
        }
        Ok(())
    }

    /// Milestone 449: the end of each file of `paths` (the services' logs) in the state of a stop
    /// where the engine ended the run, read from the page cache ([`hydo_contracts::stacks::files`]):
    /// (the path, the file's size, its last [`crate::outputs::KEEP`] bytes). A run whose boot
    /// spent the engine's exit budget saved no log before (Firefly III's in campaign O), because
    /// the guest's agent cannot read a file once the guest does not run. What fails is a note.
    ///
    /// Milestone 466: the same state gives every thread's stack, written to the taker's stacks
    /// file ([`Taker::with_stacks`]) as `hydo inspect stacks` answers at the stop `at`. A run
    /// that ended as a SPIN has no later stop where a replay could read them.
    pub fn at_engine_end(
        &mut self,
        ls: &mut Lockstep<'_>,
        paths: &[String],
        at: RunPoint,
    ) -> Vec<(String, u64, Vec<u8>)> {
        if self.off || (paths.is_empty() && self.stacks.is_none()) {
            return Vec::new();
        }
        // read before the dump, which can fail: the summary needs only the engine's lines
        let budget = self.budget_summary();
        let r = self.engine_end_read(ls, paths, at.clone());
        if let Some(b) = budget {
            self.budget_at_end(b, at);
        }
        r
    }

    fn engine_end_read(
        &mut self,
        ls: &mut Lockstep<'_>,
        paths: &[String],
        at: RunPoint,
    ) -> Vec<(String, u64, Vec<u8>)> {
        let path = self.dump.display().to_string();
        match ls.dump(&path) {
            Ok(Ok(_)) => {}
            Ok(Err(why)) => {
                self.out
                    .notes
                    .push(format!("the engine wrote no state of its last stop: {why}"));
                return Vec::new();
            }
            Err(e) => {
                self.out
                    .notes
                    .push(format!("the engine wrote no state of its last stop: {e}"));
                return Vec::new();
            }
        }
        if let Some(f) = self.stacks.clone() {
            self.stacks_at_end(&f, at);
        }
        if paths.is_empty() {
            let _ = std::fs::remove_file(&self.dump);
            return Vec::new();
        }
        let r = hydo_contracts::stacks::files::read_tails(
            &self.dump,
            &self.setup.kernel_map,
            self.setup.kernel_btf.as_deref(),
            paths,
            crate::outputs::KEEP as u64,
        );
        let _ = std::fs::remove_file(&self.dump);
        match r {
            Ok((tails, notes)) => {
                for n in notes {
                    let n = format!("the logs at the engine's end: {n}");
                    if !self.out.notes.contains(&n) {
                        self.out.notes.push(n);
                    }
                }
                tails
                    .into_iter()
                    .map(|t| (t.path, t.size, t.data))
                    .collect()
            }
            Err(why) => {
                self.out.notes.push(format!(
                    "the logs at the engine's end could not be read: {why}"
                ));
                Vec::new()
            }
        }
    }

    /// Milestone 484 (tentative number): the summary of the phase's last exits that the engine
    /// wrote to its diagnostics since the run started, and which engine wrote it; None when the
    /// engine ended the run for another reason (a SPIN, a halted guest).
    fn budget_summary(
        &self,
    ) -> Option<(hydo_engine::budget::Summary, hydo_engine::budget::Engine)> {
        use hydo_engine::budget::{Summary, DATA_WORDS, HVM, HVX, KVM};
        let (log, from) = self.engine_log.as_ref()?;
        let b = std::fs::read(log).ok()?;
        let text = String::from_utf8_lossy(b.get(*from as usize..)?);
        let line = text.lines().rev().find(|l| l.contains(DATA_WORDS))?;
        let e = if line.starts_with(KVM.name) {
            KVM
        } else if line.starts_with(HVX.name) {
            // Milestone 491 (tentative number): the hvx engine's summary of a phase that ran out
            // of its host time
            HVX
        } else {
            HVM
        };
        Some((Summary::find(line)?, e))
    }

    /// Milestone 484 (tentative number): the summary `b` with the names of its addresses, the
    /// kernel's from its `System.map` and a program's from the stacks at the engine's end, into
    /// [`BUDGET_AT_END`] beside the stacks file.
    fn budget_at_end(
        &mut self,
        b: (hydo_engine::budget::Summary, hydo_engine::budget::Engine),
        at: RunPoint,
    ) {
        let (mut sum, e) = b;
        let Some(stacks) = self.stacks.clone() else {
            return;
        };
        let file = stacks.with_file_name(
            stacks
                .file_name()
                .map(|n| n.to_string_lossy().replace(STACKS_AT_END, BUDGET_AT_END))
                .unwrap_or_else(|| BUDGET_AT_END.into()),
        );
        let ks = hydo_contracts::stacks::linux::KSyms::parse(&self.setup.kernel_map);
        let read: Option<Inspect> = std::fs::read_to_string(&stacks)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok());
        for p in &mut sum.pcs {
            p.name = if p.kernel {
                ks.name(p.pc)
            } else {
                read.as_ref()
                    .and_then(|i| i.stacks.as_ref())
                    .and_then(|s| user_pc_name(s, p.pc))
            };
        }
        let class = match sum.class() {
            hydo_engine::budget::Class::Stuck => "stuck",
            hydo_engine::budget::Class::Busy => "busy",
        };
        let doc = serde_json::json!({
            "point": at.point,
            "class": class,
            "phase": sum.phase,
            "budget": sum.budget,
            "exits": sum.exits,
            "clock_ns": sum.clock_ns,
            "timer_taken": sum.timer_taken,
            "timer_due": sum.timer_due,
            "interrupts": sum.irqs,
            "idle": sum.idle,
            "user": sum.user,
            "kinds": sum.kinds.iter().map(|(k, n)| serde_json::json!({
                "kind": k, "words": hydo_engine::budget::kind_words(k), "count": n,
            })).collect::<Vec<_>>(),
            "pcs": sum.pcs.iter().map(|p| serde_json::json!({
                "pc": format!("{:#x}", p.pc),
                "mode": if p.kernel { "kernel" } else { "user" },
                "count": p.count,
                "name": p.name,
            })).collect::<Vec<_>>(),
            "measured": sum.measured(),
            "sources": sum.sources(),
            "advice": sum.advice(e),
        });
        if let Ok(mut text) = serde_json::to_string_pretty(&doc) {
            text.push('\n');
            let _ = std::fs::write(file, text);
        }
    }

    /// Milestone 466: the stacks of the dump at the engine's end into `file`, as the answer of
    /// `hydo inspect stacks` at the stop `at` (the user threads, [`STACK_FRAMES`] frames each).
    fn stacks_at_end(&mut self, file: &Path, at: RunPoint) {
        let root = self.setup.root.clone();
        let find = |g: &str| hydo_contracts::stacks::find_program(root.as_deref(), &[], g);
        let inp = hydo_contracts::stacks::Inputs {
            kernel_map: &self.setup.kernel_map,
            kernel_btf: self.setup.kernel_btf.as_deref(),
            find_program: &find,
            pid: None,
            kernel_threads: false,
            max_frames: STACK_FRAMES,
        };
        let mut s = match hydo_contracts::stacks::read(&self.dump, &inp) {
            Ok(s) => s,
            Err(why) => {
                self.out.notes.push(format!(
                    "the stacks at the engine's end could not be read: {why}"
                ));
                return;
            }
        };
        if root.is_none() {
            s.notes.push(
                "the image's root tree is not beside it, so the programs' frames are not named"
                    .into(),
            );
        }
        let doc = Inspect {
            op: "stacks".into(),
            at: Some(at),
            notes: vec![STACKS_NOTE.into()],
            stacks: Some(s),
            ..Inspect::default()
        };
        if let Ok(mut text) = serde_json::to_string_pretty(&doc) {
            text.push('\n');
            let _ = std::fs::write(file, text);
        }
    }

    /// Milestone 511 (tentative number): the account of this stop as the engine read it
    /// (`RESOURCES`); None when the engine does not read it (then this run takes `DUMP`s).
    fn in_engine_read(
        &mut self,
        ls: &mut Lockstep<'_>,
    ) -> Result<Option<Result<res::Account, String>>, EngineError> {
        if !self.in_engine {
            return Ok(None);
        }
        let file = self.account_file();
        let path = file.display().to_string();
        if ls.resources(&path)?.is_err() {
            // a refusal says nothing the DUMP that follows would not say better
            self.in_engine = false;
            let _ = std::fs::remove_file(&file);
            return Ok(None);
        }
        let text = std::fs::read_to_string(&file);
        let _ = std::fs::remove_file(&file);
        Ok(Some(
            text.map_err(|e| format!("{}: {e}", file.display()))
                .and_then(|t| {
                    serde_json::from_str(&t)
                        .map_err(|e| format!("the engine's account {}: {e}", file.display()))
                }),
        ))
    }

    /// Where the engine writes an account it read (`<dump>.json` beside the dump's place).
    fn account_file(&self) -> PathBuf {
        let mut p = self.dump.as_os_str().to_owned();
        p.push(".json");
        PathBuf::from(p)
    }

    /// Dump this stop and read it into `acc`; Ok(false) when it was not read.
    fn take(
        &mut self,
        ls: &mut Lockstep<'_>,
        acc: &mut ResourceAccount,
    ) -> Result<bool, EngineError> {
        if self.off || !self.accounts {
            return Ok(false);
        }
        if acc.at == "exit" && self.out.accounts.len() >= MAX_ACCOUNTS - 1 {
            self.more += 1;
            return Ok(false);
        }
        let Some(a) = self.read(ls)? else {
            return Ok(false);
        };
        let (s, f) = account(&self.setup, &a);
        acc.services = s;
        acc.filesystems = f;
        acc.memory = a.mem.map(|m| hydo_results::GuestMemoryUse {
            total_kib: m.total_kib,
            available_kib: m.available_kib,
        });
        Ok(true)
    }

    /// The guest's account at this stop, in the engine or from its dump; None when it was not
    /// read (the reason is a note, and a failure turns the account off).
    fn read(&mut self, ls: &mut Lockstep<'_>) -> Result<Option<res::Account>, EngineError> {
        if self.off || !self.accounts {
            return Ok(None);
        }
        let r = match self.in_engine_read(ls)? {
            Some(r) => r,
            None => {
                let path = self.dump.display().to_string();
                if let Err(why) = ls.dump(&path)? {
                    self.off = true;
                    self.out
                        .notes
                        .push(format!("the engine wrote no state of a stop: {why}"));
                    return Ok(None);
                }
                let r = res::read(
                    &self.dump,
                    &self.setup.kernel_map,
                    self.setup.kernel_btf.as_deref(),
                );
                let _ = std::fs::remove_file(&self.dump);
                r
            }
        };
        match r {
            Ok(mut a) => {
                for n in std::mem::take(&mut a.notes) {
                    if !self.out.notes.contains(&n) {
                        self.out.notes.push(n);
                    }
                }
                Ok(Some(a))
            }
            Err(why) => {
                // a kernel the reading does not fit fails the same way at every stop
                self.off = true;
                self.out
                    .notes
                    .push(format!("the stop's state could not be read: {why}"));
                Ok(None)
            }
        }
    }
}

/// Write a run's accounts beside its other files; nothing when there is nothing to say.
pub fn write(dir: &Path, prefix: &str, r: &RunResources) {
    if r.accounts.is_empty() && r.notes.is_empty() {
        return;
    }
    if let Ok(t) = serde_json::to_string_pretty(r) {
        let _ = std::fs::write(dir.join(file_name(prefix)), t + "\n");
    }
}

/// A run's accounts from its files (`<prefix>resources.json` in `dir`).
pub fn read(dir: &Path, prefix: &str) -> Option<RunResources> {
    let t = std::fs::read_to_string(dir.join(file_name(prefix))).ok()?;
    serde_json::from_str(&t).ok()
}

/// A size in KiB for people: whole MiB (rounded down), KiB below 1 MiB, GiB from 10 GiB on.
pub fn mib(kib: u64) -> String {
    if kib >= 10 << 20 {
        format!("{:.1} GiB", kib as f64 / (1 << 20) as f64)
    } else if kib < 1024 {
        format!("{kib} KiB")
    } else {
        format!("{} MiB", kib / 1024)
    }
}

/// The lines for people of one account.
pub fn lines(a: &ResourceAccount) -> Vec<String> {
    let mut out = Vec::new();
    let head = match (a.at.as_str(), &a.service) {
        ("exit", Some(s)) => format!(
            "at {s}'s exit (status {}{}, {})",
            a.status.unwrap_or(0),
            a.signal
                .map(|g| format!(", signal {g}"))
                .unwrap_or_default(),
            a.point
        ),
        _ => format!("at the verdict ({})", a.point),
    };
    out.push(format!("resources {head}:"));
    for s in &a.services {
        if s.processes == 0 {
            out.push(format!("  {:<14} no process", s.service));
        } else {
            out.push(format!(
                "  {:<14} {} resident, {} threads, {} open files ({} process{})",
                s.service,
                mib(s.rss_kib),
                s.threads,
                s.open_files,
                s.processes,
                if s.processes == 1 { "" } else { "es" }
            ));
        }
    }
    for f in &a.filesystems {
        let whose = if f.own {
            format!("{}'s own file system", f.services.join(", "))
        } else {
            "the data disk's file system".to_string()
        };
        out.push(format!(
            "  {} ({}, {}): {} of {} used, {} free{}",
            whose,
            f.dir,
            f.dev,
            mib(f.used_kib),
            mib(f.size_kib),
            mib(f.avail_kib),
            if f.full { ", FULL" } else { "" }
        ));
    }
    out
}

/// What the accounts say for the diagnosis: a full file system, and a service whose threads are
/// far more than those of the other services that run the same program (the members of a
/// cluster). One sentence each, the stop named.
pub fn findings(r: &RunResources) -> Vec<String> {
    let mut out = full_filesystems(r);
    // the threads at the last account
    if let Some(a) = r.accounts.last() {
        out.extend(thread_outliers(a));
    }
    out
}

/// Each file system that was full at a stop read, once, at the first such stop.
pub fn full_filesystems(r: &RunResources) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen_full: BTreeSet<String> = BTreeSet::new();
    for a in &r.accounts {
        let when = match (a.at.as_str(), &a.service) {
            ("exit", Some(s)) => format!(
                "when {s} exited with status {} ({})",
                a.status.unwrap_or(0),
                a.point
            ),
            _ => format!("at the verdict ({})", a.point),
        };
        for f in a.filesystems.iter().filter(|f| f.full) {
            if !seen_full.insert(f.dev.clone()) {
                continue;
            }
            let whose = if f.own {
                format!("{}'s own file system ({})", f.services.join(", "), f.dir)
            } else {
                format!("the data disk's file system ({})", f.dir)
            };
            let what = if f.inodes > 0 && f.inodes_used >= f.inodes {
                format!("every one of its {} inodes is used", f.inodes)
            } else {
                format!("{} of {} used", mib(f.used_kib), mib(f.size_kib))
            };
            out.push(format!(
                "{whose} was full {when}: {what}, {} free; a service that cannot write stops or \
                 fails (give it more room: storage.size_mib, or data.size_mib)",
                mib(f.avail_kib)
            ));
        }
    }
    out
}

/// The run's warnings from its accounts: each full file system, and each service whose error
/// log says `no space left on device` while its file system was not full at the verdict (a
/// single write or preallocation larger than the free space, as Prometheus's 512 MB chunk files
/// on a file system of 488 MiB). `findings` are the run's, whose `error-log` kinds name a
/// service and a template.
pub fn warnings(r: &RunResources, findings: &[hydo_results::Finding]) -> Vec<String> {
    let mut out = full_filesystems(r);
    let Some(last) = r.accounts.iter().rev().find(|a| a.at == "end") else {
        return out;
    };
    let mut named: BTreeSet<String> = BTreeSet::new();
    for f in findings.iter().filter(|f| f.kind == "error-log") {
        let text = |k: &str| f.details.get(k).and_then(|v| v.as_str()).unwrap_or("");
        let (svc, tpl) = (text("service"), text("template"));
        if !tpl.to_lowercase().contains("no space left on device") || !named.insert(svc.into()) {
            continue;
        }
        let fs = last
            .filesystems
            .iter()
            .find(|x| x.own && x.services.iter().any(|s| s == svc))
            .or_else(|| last.filesystems.iter().find(|x| !x.own));
        let Some(fs) = fs.filter(|x| !x.full) else {
            continue;
        };
        let lines = f.details.get("lines").and_then(|v| v.as_u64()).unwrap_or(0);
        let whose = if fs.own {
            "its own file system"
        } else {
            "the data disk's file system"
        };
        out.push(format!(
            "{svc}'s log says `no space left on device` ({lines} line{}), but at the verdict \
             ({}) {whose} ({}) had {} of {} free: one write or preallocation asked for more \
             than was free (give it more room, or make the service allocate less), or the \
             service wrote elsewhere, such as an image service's root in guest RAM (give it \
             `writable: overlay` with a data disk)",
            if lines == 1 { "" } else { "s" },
            last.point,
            fs.dir,
            mib(fs.avail_kib),
            mib(fs.size_kib)
        ));
    }
    out
}

/// The last name of a program's path (`/oci/g1/app/GarnetServer` -> `GarnetServer`): the
/// members of a cluster run one program, each from its own root.
fn program_name(s: &ServiceResources) -> &str {
    let p = s.program.as_deref().unwrap_or("");
    p.rsplit('/').next().unwrap_or(p)
}

/// A service with at least twice the threads of the median of the other services that run the
/// same program (at least two of them), and 16 more.
fn thread_outliers(a: &ResourceAccount) -> Vec<String> {
    let running: Vec<&ServiceResources> = a
        .services
        .iter()
        .filter(|s| s.processes > 0 && !program_name(s).is_empty())
        .collect();
    let mut out = Vec::new();
    for s in &running {
        let mut others: Vec<u64> = running
            .iter()
            .filter(|o| o.service != s.service && program_name(o) == program_name(s))
            .map(|o| o.threads)
            .collect();
        if others.len() < 2 {
            continue;
        }
        others.sort_unstable();
        let med = others[others.len() / 2];
        if s.threads >= 2 * med && s.threads >= med + 16 {
            let (lo, hi) = (others[0], others[others.len() - 1]);
            let range = if lo == hi {
                lo.to_string()
            } else {
                format!("{lo} to {hi}")
            };
            out.push(format!(
                "{} had {} threads at the verdict ({}), far more than the {range} of the other services that run {}: \
                 threads that wait and do not end (`hydo inspect stacks <run dir> --at end` \
                 shows where each one waits)",
                s.service,
                s.threads,
                a.point,
                program_name(s)
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(stdout: &str, env: Option<&str>, threads: u64) -> res::Proc {
        res::Proc {
            pid: 1,
            program: Some(format!("/oci/{}/app/GarnetServer", threads)),
            threads,
            rss_kib: Some(1024),
            open_files: Some(5),
            stdout: (!stdout.is_empty()).then(|| stdout.to_string()),
            service_env: env.map(str::to_string),
            ..res::Proc::default()
        }
    }

    fn setup() -> Setup {
        Setup::with(
            ["g1", "g2", "g3", "g4"]
                .iter()
                .map(|s| (s.to_string(), format!("/tmp/hydo/{s}.log")))
                .collect(),
            vec![
                FsPlace {
                    dev: "vda2".into(),
                    dir: "/data".into(),
                    services: vec![],
                    own: false,
                },
                FsPlace {
                    dev: "vda5".into(),
                    dir: "/data/vol/g1".into(),
                    services: vec!["g1".into()],
                    own: true,
                },
            ],
        )
    }

    #[test]
    fn processes_count_for_the_service_whose_log_they_write() {
        let a = res::Account {
            procs: vec![
                p("/hydo/g1.log", Some("g4"), 18),
                // a child of g1 with its output elsewhere: its environment names the service
                p("/dev/null", Some("g1"), 1),
                p("/tmp/hydo/g2.log", None, 19),
                p("/hydo/g3.log", None, 18),
                p("/hydo/g4.log", None, 80),
                // the workload: another log, though its environment names the last service
                p("/hydo/workload.log", Some("g4"), 3),
                // a command of the composer, its output in the run directory (Milestone 568)
                p("/hydo/compose/log.12", Some("g4"), 1),
                res::Proc {
                    pid: 6,
                    ..p("/tmp/hydo/compose/log.13", Some("g4"), 1)
                },
                // its child with its output in a pipe, and a timer of hydo's shell
                res::Proc {
                    pid: 7,
                    ppid: Some(6),
                    stdout: Some("pipe:[123]".into()),
                    service_env: Some("g4".into()),
                    threads: 1,
                    ..res::Proc::default()
                },
                res::Proc {
                    pid: 8,
                    program: Some("/bin/busybox".into()),
                    stdout: Some("/dev/null".into()),
                    service_env: Some("g4".into()),
                    threads: 1,
                    ..res::Proc::default()
                },
            ],
            fs: vec![
                res::Fs {
                    dev: "vda5".into(),
                    fstype: "ext4".into(),
                    size_kib: 614 << 10,
                    used_kib: 601 << 10,
                    avail_kib: 0,
                    ..res::Fs::default()
                },
                res::Fs {
                    dev: "vda1".into(),
                    ..res::Fs::default()
                },
            ],
            ..res::Account::default()
        };
        let (s, f) = account(&setup(), &a);
        let t: Vec<(u64, u64)> = s.iter().map(|x| (x.processes, x.threads)).collect();
        assert_eq!(t, vec![(2, 19), (1, 19), (1, 18), (1, 80)]);
        assert_eq!(s[0].rss_kib, 2048);
        assert_eq!(
            f.len(),
            1,
            "the data disk is not mounted, the root is not named"
        );
        assert!(f[0].full);
        let r = RunResources {
            accounts: vec![ResourceAccount {
                at: "end".into(),
                point: "recovery:412".into(),
                services: s,
                filesystems: f,
                ..ResourceAccount::default()
            }],
            ..RunResources::default()
        };
        let found = findings(&r);
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(found[0].starts_with(
            "g1's own file system (/data/vol/g1) was full at the verdict (recovery:412): 601 MiB \
             of 614 MiB used"
        ));
        assert!(
            found[1].starts_with("g4 had 80 threads at the verdict (recovery:412), far more than the 18 to 19 of the other services that run GarnetServer"),
            "{}",
            found[1]
        );
        let l = lines(&r.accounts[0]);
        assert_eq!(l[0], "resources at the verdict (recovery:412):");
        assert!(l.iter().any(|x| x.contains("g1's own file system (/data/vol/g1, vda5): 601 MiB of 614 MiB used, 0 KiB free, FULL")), "{l:?}");
    }

    #[test]
    fn threads_compare_only_among_services_of_one_program() {
        let svc = |n: &str, prog: &str, threads: u64| ServiceResources {
            service: n.into(),
            program: Some(prog.into()),
            processes: 1,
            threads,
            ..ServiceResources::default()
        };
        let mut a = ResourceAccount {
            at: "end".into(),
            point: "run:9".into(),
            services: vec![
                svc("kafka", "/usr/bin/java", 60),
                svc("redis", "/usr/bin/redis-server", 5),
                svc("front", "/bin/front", 25),
            ],
            ..ResourceAccount::default()
        };
        assert!(thread_outliers(&a).is_empty());
        // two members of one program are too few to compare
        a.services.push(svc("kafka2", "/usr/bin/java", 20));
        assert!(thread_outliers(&a).is_empty());
        a.services.push(svc("kafka3", "/oci/k3/usr/bin/java", 21));
        let f = thread_outliers(&a);
        assert_eq!(f.len(), 1);
        assert!(f[0].starts_with("kafka had 60 threads"), "{}", f[0]);
    }

    #[test]
    fn no_space_with_room_left_names_the_file_system() {
        let fs = FileSystemUse {
            services: vec!["prometheus".into()],
            own: true,
            dir: "/data/vol/prom".into(),
            dev: "vda5".into(),
            size_kib: 488 << 10,
            used_kib: 2 << 10,
            avail_kib: 451 << 10,
            ..FileSystemUse::default()
        };
        let r = RunResources {
            accounts: vec![ResourceAccount {
                at: "end".into(),
                point: "run:391538".into(),
                filesystems: vec![fs],
                ..ResourceAccount::default()
            }],
            ..RunResources::default()
        };
        let mut d = serde_json::Map::new();
        d.insert("service".into(), "prometheus".into());
        d.insert(
            "template".into(),
            "msg='compaction failed' err='... preallocate: no space left on device'".into(),
        );
        d.insert("lines".into(), 8.into());
        let f = hydo_results::Finding {
            kind: "error-log".into(),
            id: "4c5cad9edd7f".into(),
            status: "new".into(),
            message: String::new(),
            details: d,
        };
        let w = warnings(&r, &[f.clone(), f]);
        assert_eq!(w.len(), 1, "{w:?}");
        assert!(w[0].starts_with(
            "prometheus's log says `no space left on device` (8 lines), but at the verdict \
             (run:391538) its own file system (/data/vol/prom) had 451 MiB of 488 MiB free"
        ));
    }

    #[test]
    fn fullness() {
        assert!(!is_full(100, 94, 0, 0));
        assert!(is_full(100, 95, 0, 0));
        assert!(is_full(100, 1, 10, 10));
        assert!(!is_full(0, 0, 0, 0));
    }
}
