//! The explorer's options: explore.py's argparse options, with the same names, defaults and
//! choices (argparse's unambiguous prefixes and `--opt=value` too). `--workers` has no fixed
//! default any more: without it the pool is sized from the machine ([`hydo_engine::Engine::max_workers`]).

pub const USAGE: &str = "usage: hydo explore [--seeds A-B] [--strategy random|swarm|swarm-pos|process|races] [--races-every N] [--workers N]
       --image IMG --out DIR [--schedule S] [--sweep KIND] [--manifest hydo.yaml] [--backend hvx|hvm|kvm]
       [--timing] [--new-faults | --no-new-faults] [--durable-only] [--concurrency] [--more-faults] [--preempt] [--buggify]
       [--freeze-call] [--protocol-faults] [--protocol-cover] [--grpc-faults] [--answer-faults] [--link-cuts] [--setup-faults]
       [--vcpus N --turns [--bursts]] [--cpu v2|v3] [--run-limit SECS]
       [--no-faults] [--live [--port N] [--live-against DIR] [--showcase] [--live-entries FILE]]
       [--vcpus N --sweep turns [--sweep-with S] [--turn-range LO-HI] [--turn-points N] [--turn-resolution N]]
       [--without KIND[,KIND...]] [--known-findings FILE] [--ram-mib N] [--known-errors FILE] [--errors report|fail] [--shrink-causes N]
       [--shrink-detected-damage] [--rerun-repeats] [--repro-each] [--shrink-later]
       [--shrink-from-snapshots | --shrink-from-s1] [--check-continued]
       [--reactive fault|heal|both [--react-events ID,...] [--heal-events ID,...] [--kill-now]]
       [--reactive-at EVENT[#K][@STEP][,...] [--react-delays A..B[/STEP]] [--react-actions kill-now,kill,cut,...]]
       [--storage-faults [--corrupt-several]] [--block-faults] [--upgrades] [--service-clocks] [--pause-workload] [--pause-thread NAME[,NAME...]] [--pause-min MS] [--pause-max MS]
       [--pause-lengths MS[,MS...]]
       [--steer ID | --steer-match REGEX [--steer-goal min|max] [--steer-mix N]
        [--steer-batch N] [--steer-corpus N] [--steer-stop]]
       [--search state [--state-mix N] [--state-corpus N] [--state-rare N] [--state-snaps N]
        [--state-stop]] [--time-limit SECONDS] [--shard I/N] [--no-diagnose] [--leaks[=N]]
       [--contrast [--contrast-budget SECONDS]]
       [--first-run S --first-out DIR] ...
       hydo explore --merge DIR [DIR...] --out DIR   (one exploration from the --shard parts)";

/// The refusal without `--image` (Milestone 146: explore.py's default, `explore-disk.img`, is a
/// shell-init image, which hydo has not run since Milestone 145).
pub const NO_IMAGE: &str = "the following arguments are required: --image (an agent image built with hydo build: a file name in $HYDO_BUILD, or a path; the old default explore-disk.img was a shell-init image and was removed in Milestone 146)";

#[derive(Clone, Debug)]
pub struct Args {
    pub seeds: String,
    pub workers: Option<usize>,
    pub image: String,
    pub out: String,
    pub schedule: Option<String>,
    pub no_shrink: bool,
    pub timing: bool,
    pub tj_pm: String,
    pub strategy: String,
    pub sweep: Option<String>,
    pub fc_pairs: Option<String>,
    pub fc_dirs: String,
    pub fc_steps: Option<String>,
    pub fc_match: String,
    pub fc_durs: String,
    pub fc_margin: i64,
    pub fc_traces: Option<String>,
    pub sweep_every: i64,
    pub sweep_with: Option<String>,
    pub sweep_dry: bool,
    pub repro: Option<i64>,
    pub fc_adaptive: bool,
    pub fc_stage1: String,
    pub fc_stride: i64,
    pub fc_window: i64,
    pub fc_links: String,
    pub fc_centres: String,
    pub knob_rule: String,
    pub durable_only: bool,
    pub new_faults: bool,
    /// `--no-new-faults` (Milestone 530, tentative number): the strategies `random` and `swarm`
    /// draw without pauses, clock jumps and one-way network faults, as they drew by default
    /// before the fingerprint epoch 10 (`hydo_image::EpochDefaults::explore_new_faults`).
    pub no_new_faults: bool,
    /// Not an option: `hydo explore` set [`Args::new_faults`] because the image's fingerprint
    /// epoch draws those kinds by default (`run::new_faults_by_default`).
    pub new_faults_default: bool,
    /// `--races-every N` (Milestone 565, tentative number; docs/design/race-finder.md): with the
    /// strategy `random`, every N-th seed (N, 2N, ...) is a schedule of `--strategy races`: no
    /// fault, lockstep slots and as many commands at once as the plan allows. 0: no such seed.
    /// None: the image's fingerprint epoch decides (`run::races_every_of`).
    pub races_every: Option<i64>,
    pub concurrency: bool,
    pub more_faults: bool,
    /// `--storage-faults`: draw G= (corruption) and L= (one service's power loss) for the
    /// services with `storage:` (docs/design/storage-faults.md).
    pub storage_faults: bool,
    /// `--corrupt-several` (Milestone 245, with `--storage-faults`): a drawn G= on several
    /// services at once, a list or a group's selector.
    pub corrupt_several: bool,
    /// `--block-faults` (Milestone 313, docs/design/block-faults.md): draw a torn write at a
    /// power cut (`torn=`), a misdirected write (`mis=`), a request that never completes or
    /// completes late with an error (`hang=`), or a latent sector error under a file of a
    /// service's storage (`G=...:bad|rot`). The Mac and KVM engines only.
    pub block_faults: bool,
    /// `--cluster-faults` (M195): draw kills, pauses and partitions of the manifest's `groups:`.
    pub cluster_faults: bool,
    /// `--upgrades` (Milestone 238): draw upgrades (`U=`) of the services with `versions:`.
    pub upgrades: bool,
    /// `--service-clocks` (Milestone 375): draw steps and drifts of one service's own clock
    /// (`T=<svc>@<at>:<change>`) for the services with `clock: own`.
    pub service_clocks: bool,
    /// `--answer-faults` (Milestone 393): draw answers in another order (`H=...:order=<k>`) on
    /// the GET routes of the fakes and HTTP proxies, and requests sent twice (`H=...:twice`) on
    /// the others.
    pub answer_faults: bool,
    /// `--link-cuts` (Milestone 393): draw cuts of the browser's link while a step runs
    /// (`N=<browser>@<at>~<off>:<dur>`).
    pub link_cuts: bool,
    /// `--setup-faults` (Milestone 401): draw a power cut or a kill right after the k-th write
    /// that the server answered during a walk's setup steps (`A=walk.setup_acked#<k>...`).
    pub setup_faults: bool,
    /// `--pause-workload` (Milestone 216): draw pauses of the workload's own process tree
    /// (`P=workload@<at>~<off>:<dur>`), at most `--pause-max` ms after the step's start.
    pub workload_pauses: bool,
    pub pause_max: i64,
    /// `--pause-thread NAME[,NAME...]` (Milestone 226): draw pauses of those threads of the
    /// workload (`P=workload/<name>@<at>~<off>:<dur>`) instead of the whole workload.
    pub pause_threads: Option<String>,
    /// `--pause-min` and `--pause-lengths` (Milestone 226): the earliest start and the lengths
    /// of a drawn pause.
    pub pause_min: i64,
    pub pause_lengths: Option<String>,
    pub freeze_call: bool,
    pub protocol_faults: bool,
    /// `--protocol-cover` (Milestone 257): one `H=` token per schedule from a walk over every
    /// (route, step, rule kind) of the fakes and proxies, the routes a probe run saw called
    /// in a step first ([`crate::cover`]).
    pub protocol_cover: bool,
    pub grpc_faults: bool,
    pub fc_nmax: i64,
    pub cf_range: String,
    pub pct_exits: String,
    pub preempt: bool,
    pub buggify: bool,
    /// `--no-faults` (Milestone 306): each seed's workload (its composition and walk) without a
    /// fault: what the workload reaches by itself, for `hydo report --paths --against`.
    pub no_faults: bool,
    /// `--live` (Milestone 394, docs/design/live-map.md): serve the live map of which functions
    /// the runs reach on 127.0.0.1 while the exploration runs, at `--port` (default
    /// [`crate::live::PORT`]).
    pub live: bool,
    pub port: Option<u16>,
    /// `--live-against DIR`: what a baseline exploration (one made with `--no-faults`) reached
    /// counts as reached without a fault on the live map.
    pub live_against: Option<String>,
    /// `--showcase` (Milestone 397): the live page for people new to hydo, with the map and
    /// the flow of calls from the entry points.
    pub showcase: bool,
    /// `--live-entries FILE` (Milestone 397): the entry points of the flow, a JSON file of
    /// routes that `hydo explore --live-routes DIR` writes from `hydo rules scan --kind writes`.
    pub live_entries: Option<String>,
    pub backend: String,
    pub hvm_kernel: Option<String>,
    pub manifest: Option<String>,
    pub cpu: Option<String>,
    pub vcpus: i64,
    pub turns: bool,
    pub no_compose: bool,
    pub bursts: bool,
    pub turn_margin: Option<i64>,
    /// `--run-limit SECS` (Milestone 461, tentative number): the host time each phase of a run
    /// may take (hvx's `HVX_EXPLORE_WALL_SECS`, None: its default, 900; since Milestone 462 the
    /// KVM engine's `HYDO_KVM_WALL_SECS` and the Mac engine's `HVM_WALL_SECS`, None: no limit).
    pub run_limit: Option<i64>,
    /// `--sweep turns` (M205): the turn lengths searched, `LO-HI` (None: the engine's default,
    /// [`crate::turns::range_of`]).
    pub turn_range: Option<String>,
    /// `--sweep turns`: the coarse grid's size.
    pub turn_points: i64,
    /// `--sweep turns`: a boundary is narrowed until its lengths are at most this far apart
    /// (None: the engine's default, [`crate::turns::resolution_of`]).
    pub turn_resolution: Option<i64>,
    pub ram_mib: Option<i64>,
    pub known_errors: Option<String>,
    /// `--without KIND[,KIND...]` (Milestone 400): fault kinds of `faults:` the exploration
    /// draws none of ([`crate::space::Space::leave_out`]).
    pub without: Vec<String>,
    /// `--known-findings FILE` (Milestone 400): a `hydo/known-findings.yaml`; a failure whose
    /// finding key it names is counted as known, and neither re-run nor shrunk.
    pub known_findings: Option<String>,
    pub errors: Option<String>,
    pub errors_shrink: i64,
    /// `--shrink-causes N` (Milestone 225): shrink up to N failures of one class and signature
    /// whose schedules have different fault kinds (default 1: the first failure only).
    pub shrink_causes: i64,
    /// M139: `--reactive fault|heal|both` (None: no reactions).
    pub reactive: Option<String>,
    pub react_events: Option<String>,
    pub heal_events: Option<String>,
    /// `--kill-now` (Milestone 305): the fault reactions kill with `kill-now-<svc>` (at the
    /// event's moment) where they would kill with `kill-<svc>`.
    pub kill_now: bool,
    /// `--reactive-at EVENT[#K][@STEP][,...]` (Milestone 345, [`crate::aim`]): every schedule is
    /// one reaction of a grid over these events, the delays of `--react-delays` and the actions
    /// of `--react-actions`, tried in turn.
    pub reactive_at: Option<String>,
    /// `--react-delays A..B[/STEP]` or `A,B,C` (Milestone 345; default [`crate::aim::DELAYS_DEFAULT`]).
    pub react_delays: Option<String>,
    /// `--react-actions LIST` (Milestone 345; default `kill-now,kill,cut`).
    pub react_actions: Option<String>,
    /// Whether `--seeds` was given (Milestone 345: an aimed exploration's default seeds are its
    /// grid).
    pub seeds_given: bool,
    /// `--rerun-repeats` (Milestone 339): run a first run or a shrink candidate whose schedule
    /// the exploration already ran in a VM again, instead of answering it with the earlier
    /// result ([`crate::repeats`]).
    pub rerun_repeats: bool,
    /// Milestone 450 (tentative number): run every failure again, not one of each finding.
    pub repro_each: bool,
    /// `--first-run S` (Milestone 453, tentative number): run the schedule S on the first worker
    /// that has booted, before the exploration's schedules, into `--first-out`; the exploration
    /// goes on only when it passes (`hydo onboard --auto`'s run without faults).
    pub first_run: Option<String>,
    /// `--first-out DIR`: the folder of `--first-run`'s run, as `hydo run --out DIR` makes it.
    pub first_out: Option<String>,
    /// `--shrink-detected-damage` (Milestone 339): shrink also a service that does not start
    /// again after hydo damaged its files or its disk's blocks, the system's detection of the
    /// damage ([`crate::report::shrinks`]).
    pub shrink_detected_damage: bool,
    /// `--shrink-later` (Milestone 387): write the report after the first runs and their
    /// re-runs, and shrink nothing; `hydo shrink <explore dir> --problem N` shrinks one problem
    /// later. Without it the explorer writes the same first report and then shrinks.
    pub shrink_later: bool,
    /// `--shrink-from-snapshots` (Some(true)) or `--shrink-from-s1` (Some(false)), Milestone 340
    /// (docs/design/shrink-snapshots.md): shrink candidates continue from snapshots that earlier
    /// runs of their worker took at their step ranges, or every one runs from S1. None: the
    /// engine's default ([`crate::run`]'s `shrink_snapshots_default`).
    pub shrink_snapshots: Option<bool>,
    /// `--check-continued` (Milestone 340): every run that took or used such a snapshot runs again
    /// from S1, and the two must give the same RESULT, consoles and control transcripts.
    pub check_continued: bool,
    /// `--steer ID` (M209): steer the search by the value an SDK id (`HYDO-STEER` records) or a
    /// manifest `steer:` entry reports ([`crate::steer`]).
    pub steer: Option<String>,
    /// `--steer-match REGEX`: steer by the first capture group of a regular expression over the
    /// consoles' lines (for an image whose manifest has no `steer:` entry).
    pub steer_match: Option<String>,
    /// `--steer-goal min|max` (default: the record's or the entry's goal, else `min`).
    pub steer_goal: Option<String>,
    /// `--steer-mix N`: mutants per thousand schedules once the corpus has an entry.
    pub steer_mix: i64,
    /// `--steer-batch N`: schedules per round.
    pub steer_batch: i64,
    /// `--steer-corpus N`: the most schedules the corpus keeps.
    pub steer_corpus: i64,
    /// `--steer-stop`: stop after the round of the first failure.
    pub steer_stop: bool,
    /// `--search state` (docs/design/state-search.md): explore from mid-run snapshots.
    pub search: Option<String>,
    /// `--state-mix N`: branches per thousand schedules once the corpus has an entry (0: the
    /// plain exploration's schedules with the search's bookkeeping and no snapshots).
    pub state_mix: i64,
    /// `--state-corpus N`: the most states the corpus keeps (default: 4 on hvx, 32 otherwise).
    pub state_corpus: Option<i64>,
    /// `--state-rare N`: a feature is rare when at most N runs showed it.
    pub state_rare: i64,
    /// `--state-snaps N`: the most snapshots one run takes.
    pub state_snaps: i64,
    /// `--state-stop`: stop after the round of the first failure.
    pub state_stop: bool,
    /// `--time-limit SECONDS` (stage 2 of docs/design/ci.md): stop drawing first runs once this
    /// many seconds have passed since the explorer started, at a seed boundary in seed order (the
    /// runs already made are re-run and shrunk as usual). Only for a plain seed range.
    pub time_limit: Option<f64>,
    /// `--shard I/N` (Milestone 304): explore only the I-th of N contiguous parts of `--seeds`
    /// (the split of `hydo ci run --shard`). After [`parse`], `seeds` is the part, and this
    /// names the part and the whole range; `hydo explore --merge` combines the parts.
    pub shard: Option<hydo_results::ConfigShard>,
}

impl Default for Args {
    fn default() -> Args {
        Args {
            seeds: "1-200".into(),
            workers: None,
            // no default since M146 (explore.py's `explore-disk.img` is a shell-init image,
            // refused since M145): parse refuses an empty one with NO_IMAGE
            image: String::new(),
            out: String::new(),
            schedule: None,
            no_shrink: false,
            timing: false,
            tj_pm: "50,100,200".into(),
            strategy: "random".into(),
            sweep: None,
            fc_pairs: None,
            fc_dirs: "<>".into(),
            fc_steps: None,
            fc_match: "all,manifest".into(),
            fc_durs: "150000".into(),
            fc_margin: 2,
            fc_traces: None,
            sweep_every: 1,
            sweep_with: None,
            sweep_dry: false,
            repro: None,
            fc_adaptive: false,
            fc_stage1: "auto".into(),
            fc_stride: 8,
            fc_window: 16,
            fc_links: "svc".into(),
            fc_centres: "fail".into(),
            knob_rule: "cut".into(),
            durable_only: false,
            new_faults: false,
            no_new_faults: false,
            new_faults_default: false,
            races_every: None,
            concurrency: false,
            more_faults: false,
            storage_faults: false,
            corrupt_several: false,
            block_faults: false,
            cluster_faults: false,
            workload_pauses: false,
            upgrades: false,
            service_clocks: false,
            answer_faults: false,
            link_cuts: false,
            setup_faults: false,
            pause_max: crate::gen::WP_MAX,
            pause_threads: None,
            pause_min: 0,
            pause_lengths: None,
            freeze_call: false,
            protocol_faults: false,
            protocol_cover: false,
            grpc_faults: false,
            fc_nmax: 64,
            cf_range: "auto".into(),
            pct_exits: "3000,10000".into(),
            preempt: false,
            buggify: false,
            no_faults: false,
            live: false,
            port: None,
            live_against: None,
            showcase: false,
            live_entries: None,
            backend: "hvx".into(),
            hvm_kernel: None,
            manifest: None,
            cpu: None,
            vcpus: 1,
            turns: false,
            no_compose: false,
            bursts: false,
            turn_margin: None,
            run_limit: None,
            turn_range: None,
            turn_points: crate::turns::POINTS as i64,
            turn_resolution: None,
            ram_mib: None,
            known_errors: None,
            without: Vec::new(),
            known_findings: None,
            errors: None,
            errors_shrink: 8,
            shrink_causes: 1,
            reactive: None,
            react_events: None,
            heal_events: None,
            kill_now: false,
            reactive_at: None,
            react_delays: None,
            react_actions: None,
            seeds_given: false,
            rerun_repeats: false,
            repro_each: false,
            first_run: None,
            first_out: None,
            shrink_detected_damage: false,
            shrink_later: false,
            shrink_snapshots: None,
            check_continued: false,
            steer: None,
            steer_match: None,
            steer_goal: None,
            steer_mix: crate::steer::MIX as i64,
            steer_batch: crate::steer::BATCH as i64,
            steer_corpus: crate::steer::CORPUS as i64,
            steer_stop: false,
            search: None,
            state_mix: 500,
            state_corpus: None,
            state_rare: 2,
            state_snaps: 2,
            state_stop: false,
            time_limit: None,
            shard: None,
        }
    }
}

const FLAGS: [&str; 41] = [
    "setup-faults",
    "no-shrink",
    "timing",
    "sweep-dry",
    "fc-adaptive",
    "durable-only",
    "new-faults",
    "no-new-faults",
    "concurrency",
    "more-faults",
    "storage-faults",
    "corrupt-several",
    "block-faults",
    "cluster-faults",
    "upgrades",
    "service-clocks",
    "answer-faults",
    "link-cuts",
    "pause-workload",
    "freeze-call",
    "protocol-faults",
    "protocol-cover",
    "grpc-faults",
    "preempt",
    "buggify",
    "no-faults",
    "live",
    "showcase",
    "turns",
    "no-compose",
    "bursts",
    "steer-stop",
    "state-stop",
    "kill-now",
    "rerun-repeats",
    "repro-each",
    "shrink-detected-damage",
    "shrink-later",
    "shrink-from-snapshots",
    "shrink-from-s1",
    "check-continued",
];

const VALUED: [&str; 73] = [
    "seeds",
    "races-every",
    "first-run",
    "first-out",
    "port",
    "live-against",
    "live-entries",
    "shard",
    "workers",
    "image",
    "out",
    "schedule",
    "tj-pm",
    "strategy",
    "sweep",
    "fc-pairs",
    "fc-dirs",
    "fc-steps",
    "fc-match",
    "fc-durs",
    "fc-margin",
    "fc-traces",
    "sweep-every",
    "sweep-with",
    "repro",
    "fc-stage1",
    "fc-stride",
    "fc-window",
    "fc-links",
    "fc-centres",
    "knob-rule",
    "fc-nmax",
    "cf-range",
    "pause-max",
    "pause-thread",
    "pause-min",
    "pause-lengths",
    "pct-exits",
    "backend",
    "hvm-kernel",
    "manifest",
    "cpu",
    "vcpus",
    "turn-margin",
    "run-limit",
    "turn-range",
    "turn-points",
    "turn-resolution",
    "ram-mib",
    "known-errors",
    "without",
    "known-findings",
    "errors",
    "errors-shrink",
    "shrink-causes",
    "reactive",
    "react-events",
    "heal-events",
    "reactive-at",
    "react-delays",
    "react-actions",
    "steer",
    "steer-match",
    "steer-goal",
    "steer-mix",
    "steer-batch",
    "steer-corpus",
    "search",
    "state-mix",
    "state-corpus",
    "state-rare",
    "state-snaps",
    "time-limit",
];

fn choice(name: &str, v: &str, ok: &[&str]) -> Result<String, String> {
    if ok.contains(&v) {
        Ok(v.to_string())
    } else {
        Err(format!(
            "argument --{name}: invalid choice: '{v}' (choose from {})",
            ok.iter()
                .map(|x| format!("'{x}'"))
                .collect::<Vec<_>>()
                .join(", ")
        ))
    }
}

fn int(name: &str, v: &str) -> Result<i64, String> {
    crate::py::py_int(v).ok_or_else(|| format!("argument --{name}: invalid int value: '{v}'"))
}

/// Parse the explorer's command line. Err: argparse's message (the caller prints the usage).
pub fn parse(argv: &[String]) -> Result<Args, String> {
    let mut a = Args::default();
    let mut out_given = false;
    let names: Vec<&str> = FLAGS.iter().chain(VALUED.iter()).copied().collect();
    let mut i = 0;
    while i < argv.len() {
        let arg = &argv[i];
        let Some(body) = arg.strip_prefix("--") else {
            return Err(format!("unrecognized arguments: {arg}"));
        };
        let (key, inline) = match body.split_once('=') {
            Some((k, v)) => (k, Some(v.to_string())),
            None => (body, None),
        };
        if key == "branch" || key == "variants" {
            return Err(format!(
                "--{key} was removed in Milestone 145: mid-run timing branches were a run of the \
                 shell-init images (it found nothing tick jitter does not, Milestone 43); use \
                 --timing"
            ));
        }
        let name = if names.contains(&key) {
            key.to_string()
        } else {
            let m: Vec<&&str> = names.iter().filter(|n| n.starts_with(key)).collect();
            match m.len() {
                1 => m[0].to_string(),
                0 => return Err(format!("unrecognized arguments: {arg}")),
                _ => {
                    return Err(format!(
                        "ambiguous option: --{key} could match {}",
                        m.iter()
                            .map(|n| format!("--{n}"))
                            .collect::<Vec<_>>()
                            .join(", ")
                    ))
                }
            }
        };
        let is_flag = FLAGS.contains(&name.as_str());
        let val = if is_flag {
            if inline.is_some() {
                return Err(format!("argument --{name}: ignored explicit argument"));
            }
            String::new()
        } else if let Some(v) = inline {
            v
        } else {
            i += 1;
            match argv.get(i) {
                Some(v) if !(v.starts_with("--") && v.len() > 2) => v.clone(),
                _ => return Err(format!("argument --{name}: expected one argument")),
            }
        };
        let v = val.as_str();
        match name.as_str() {
            "no-shrink" => a.no_shrink = true,
            "timing" => a.timing = true,
            "sweep-dry" => a.sweep_dry = true,
            "fc-adaptive" => a.fc_adaptive = true,
            "durable-only" => a.durable_only = true,
            "kill-now" => a.kill_now = true,
            "rerun-repeats" => a.rerun_repeats = true,
            "repro-each" => a.repro_each = true,
            "shrink-detected-damage" => a.shrink_detected_damage = true,
            "shrink-later" => a.shrink_later = true,
            "shrink-from-snapshots" => a.shrink_snapshots = Some(true),
            "shrink-from-s1" => a.shrink_snapshots = Some(false),
            "check-continued" => a.check_continued = true,
            "new-faults" => a.new_faults = true,
            "no-new-faults" => a.no_new_faults = true,
            "concurrency" => a.concurrency = true,
            "more-faults" => a.more_faults = true,
            "storage-faults" => a.storage_faults = true,
            "corrupt-several" => a.corrupt_several = true,
            "block-faults" => a.block_faults = true,
            "cluster-faults" => a.cluster_faults = true,
            "pause-workload" => a.workload_pauses = true,
            "upgrades" => a.upgrades = true,
            "service-clocks" => a.service_clocks = true,
            "answer-faults" => a.answer_faults = true,
            "link-cuts" => a.link_cuts = true,
            "setup-faults" => a.setup_faults = true,
            "pause-max" => a.pause_max = int("pause-max", v)?,
            "pause-thread" => a.pause_threads = Some(val),
            "pause-min" => a.pause_min = int("pause-min", v)?,
            "pause-lengths" => a.pause_lengths = Some(val),
            "freeze-call" => a.freeze_call = true,
            "protocol-faults" => a.protocol_faults = true,
            "protocol-cover" => a.protocol_cover = true,
            "grpc-faults" => a.grpc_faults = true,
            "preempt" => a.preempt = true,
            "buggify" => a.buggify = true,
            "no-faults" => a.no_faults = true,
            "live" => a.live = true,
            "live-against" => a.live_against = Some(val),
            "showcase" => a.showcase = true,
            "live-entries" => a.live_entries = Some(val),
            "port" => {
                a.port = Some(v.parse().map_err(|_| {
                    format!(
                        "argument --port: invalid value: '{v}' (a TCP port, 0 for any free one)"
                    )
                })?)
            }
            "turns" => a.turns = true,
            "no-compose" => a.no_compose = true,
            "bursts" => a.bursts = true,
            "seeds" => {
                a.seeds = val;
                a.seeds_given = true;
            }
            "shard" => {
                let (index, count) = hydo_manifest::ci::parse_shard(v).ok_or_else(|| {
                    format!("argument --shard: invalid value: '{v}' (I/N with 1 <= I <= N)")
                })?;
                a.shard = Some(hydo_results::ConfigShard {
                    index,
                    count,
                    range: String::new(),
                });
            }
            "workers" => a.workers = Some(int("workers", v)?.max(1) as usize),
            "image" => a.image = val,
            "out" => {
                a.out = val;
                out_given = true;
            }
            // Milestone 374: the canonical text (`T=10:+120` is `T=10:120`)
            "schedule" => {
                a.schedule = Some(hydo_schedule::Schedule::canonical(&val).unwrap_or(val))
            }
            "first-run" => {
                a.first_run = Some(hydo_schedule::Schedule::canonical(&val).unwrap_or(val))
            }
            "first-out" => a.first_out = Some(val),
            "tj-pm" => a.tj_pm = val,
            "strategy" => {
                a.strategy = choice(
                    "strategy",
                    v,
                    &["process", "races", "random", "swarm", "swarm-pos"],
                )?
            }
            "sweep" => a.sweep = Some(val),
            "fc-pairs" => a.fc_pairs = Some(val),
            "fc-dirs" => a.fc_dirs = val,
            "fc-steps" => a.fc_steps = Some(val),
            "fc-match" => a.fc_match = val,
            "fc-durs" => a.fc_durs = val,
            "fc-margin" => a.fc_margin = int("fc-margin", v)?,
            "fc-traces" => a.fc_traces = Some(val),
            "sweep-every" => a.sweep_every = int("sweep-every", v)?,
            "sweep-with" => a.sweep_with = Some(val),
            "repro" => a.repro = Some(int("repro", v)?),
            "fc-stage1" => a.fc_stage1 = val,
            "fc-stride" => a.fc_stride = int("fc-stride", v)?,
            "fc-window" => a.fc_window = int("fc-window", v)?,
            "fc-links" => a.fc_links = choice("fc-links", v, &["pair", "svc"])?,
            "fc-centres" => a.fc_centres = val,
            "knob-rule" => a.knob_rule = choice("knob-rule", v, &["cut", "any"])?,
            "fc-nmax" => a.fc_nmax = int("fc-nmax", v)?,
            "cf-range" => a.cf_range = val,
            "pct-exits" => a.pct_exits = val,
            "backend" => a.backend = choice("backend", v, &["hvx", "hvm", "kvm"])?,
            "hvm-kernel" => a.hvm_kernel = Some(val),
            "manifest" => a.manifest = Some(val),
            "cpu" => a.cpu = Some(choice("cpu", v, &["v2", "v3"])?),
            "vcpus" => a.vcpus = int("vcpus", v)?,
            "turn-margin" => a.turn_margin = Some(int("turn-margin", v)?),
            "run-limit" => a.run_limit = Some(int("run-limit", v)?),
            "races-every" => a.races_every = Some(int("races-every", v)?),
            "turn-range" => a.turn_range = Some(val),
            "turn-points" => a.turn_points = int("turn-points", v)?,
            "turn-resolution" => a.turn_resolution = Some(int("turn-resolution", v)?),
            "ram-mib" => a.ram_mib = Some(int("ram-mib", v)?),
            "known-errors" => a.known_errors = Some(val),
            "known-findings" => a.known_findings = Some(val),
            "without" => {
                for k in val.split(',').map(str::trim).filter(|k| !k.is_empty()) {
                    if !a.without.iter().any(|w| w == k) {
                        a.without.push(k.to_string());
                    }
                }
            }
            "errors" => a.errors = Some(choice("errors", v, &["report", "fail"])?),
            "errors-shrink" => a.errors_shrink = int("errors-shrink", v)?,
            "shrink-causes" => {
                a.shrink_causes = int("shrink-causes", v)?;
                if !(1..=16).contains(&a.shrink_causes) {
                    return Err("argument --shrink-causes: a number from 1 to 16".into());
                }
            }
            "reactive" => a.reactive = Some(choice("reactive", v, &["both", "fault", "heal"])?),
            "react-events" => a.react_events = Some(val),
            "heal-events" => a.heal_events = Some(val),
            "reactive-at" => a.reactive_at = Some(val),
            "react-delays" => a.react_delays = Some(val),
            "react-actions" => a.react_actions = Some(val),
            "steer-stop" => a.steer_stop = true,
            "steer" => a.steer = Some(val),
            "steer-match" => a.steer_match = Some(val),
            "steer-goal" => a.steer_goal = Some(choice("steer-goal", v, &["max", "min"])?),
            "steer-mix" => a.steer_mix = int("steer-mix", v)?,
            "steer-batch" => a.steer_batch = int("steer-batch", v)?,
            "steer-corpus" => a.steer_corpus = int("steer-corpus", v)?,
            "state-stop" => a.state_stop = true,
            "search" => a.search = Some(choice("search", v, &["plain", "state"])?),
            "state-mix" => a.state_mix = int("state-mix", v)?,
            "state-corpus" => a.state_corpus = Some(int("state-corpus", v)?),
            "state-rare" => a.state_rare = int("state-rare", v)?,
            "state-snaps" => a.state_snaps = int("state-snaps", v)?,
            "time-limit" => {
                a.time_limit = Some(
                    v.parse::<f64>()
                        .ok()
                        .filter(|x| x.is_finite() && *x > 0.0)
                        .ok_or_else(|| {
                            format!(
                            "argument --time-limit: invalid value: '{v}' (seconds, more than 0)"
                        )
                        })?,
                )
            }
            other => return Err(format!("unrecognized arguments: --{other}")),
        }
        i += 1;
    }
    if !out_given {
        return Err("the following arguments are required: --out".into());
    }
    if a.first_run.is_some() != a.first_out.is_some() {
        return Err(
            "argument --first-run: goes with --first-out DIR (the folder of its run)".into(),
        );
    }
    if let Some(n) = a.races_every {
        if !(0..=1000).contains(&n) {
            return Err(format!(
                "argument --races-every: {n}: every N-th seed looks for races, N from 1 to 1000 \
                 (0: no seed)"
            ));
        }
        if n > 0 && a.strategy != "random" {
            return Err(format!(
                "argument --races-every: goes with the strategy random (got --strategy {}); \
                 --strategy races makes every seed look for races",
                a.strategy
            ));
        }
    }
    if a.new_faults && a.no_new_faults {
        return Err("argument --no-new-faults: not allowed with argument --new-faults".into());
    }
    if a.steer.is_some() && a.steer_match.is_some() {
        return Err("argument --steer-match: not allowed with argument --steer (the value comes from one source)".into());
    }
    if !(0..=1000).contains(&a.steer_mix) {
        return Err(format!(
            "argument --steer-mix: {}: mutants per thousand schedules, 0 to 1000",
            a.steer_mix
        ));
    }
    if !(1..=64).contains(&a.steer_batch) || !(1..=1024).contains(&a.steer_corpus) {
        return Err("argument --steer-batch: 1 to 64 schedules per round; --steer-corpus: 1 to 1024 schedules".into());
    }
    if !(0..=1000).contains(&a.state_mix) {
        return Err(format!(
            "argument --state-mix: {}: branches per thousand schedules, 0 to 1000",
            a.state_mix
        ));
    }
    if !(0..=8).contains(&a.state_snaps) || a.state_corpus.is_some_and(|c| !(1..=48).contains(&c)) {
        return Err(
            "argument --state-snaps: 0 to 8 snapshots per run; --state-corpus: 1 to 48 states"
                .into(),
        );
    }
    if a.time_limit.is_some()
        && (a.sweep.is_some()
            || a.schedule.is_some()
            || a.steer.is_some()
            || a.steer_match.is_some()
            || a.search.as_deref() == Some("state"))
    {
        return Err("argument --time-limit: only for a plain seed range (not with --sweep, --schedule, --steer, --steer-match or --search state)".into());
    }
    if a.shard.is_some() && a.reactive_at.is_some() && !a.seeds_given {
        return Err("argument --shard: give --seeds with --reactive-at (the parts of its grid, for example --seeds 1-153)".into());
    }
    if let Some(sh) = a.shard.as_mut() {
        if a.sweep.is_some()
            || a.schedule.is_some()
            || a.steer.is_some()
            || a.steer_match.is_some()
            || a.search.as_deref() == Some("state")
        {
            return Err("argument --shard: only for a plain seed range (not with --sweep, --schedule, --steer, --steer-match or --search state)".into());
        }
        let (lo, hi) = hydo_manifest::ci::parse_seeds(&a.seeds)
            .ok_or_else(|| format!("argument --shard: --seeds {}: lo-hi", a.seeds))?;
        let (pa, pb) =
            hydo_manifest::ci::shard_of(lo, hi, sh.index, sh.count).ok_or_else(|| {
                format!(
                    "argument --shard {}/{}: the range {lo}-{hi} has fewer than {} seeds",
                    sh.index, sh.count, sh.count
                )
            })?;
        sh.range = format!("{lo}-{hi}");
        a.seeds = format!("{pa}-{pb}");
    }
    if a.image.is_empty() {
        return Err(NO_IMAGE.into());
    }
    Ok(a)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(x: &[&str]) -> Result<Args, String> {
        parse(&x.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn like_argparse() {
        let a = p(&[
            "--out",
            "o",
            "--image",
            "i.img",
            "--seeds",
            "1-5",
            "--strategy=swarm",
            "--timing",
            "--work",
            "2",
        ])
        .unwrap();
        assert_eq!(
            (a.seeds.as_str(), a.strategy.as_str(), a.timing, a.workers),
            ("1-5", "swarm", true, Some(2))
        );
        assert!(p(&["--seeds", "1-5"]).is_err());
        let i = ["--image", "i.img"];
        assert!(p(&[&i[..], &["--out", "o", "--strategy", "bogus"]].concat()).is_err());
        assert!(p(&[&i[..], &["--out", "o", "--fc"]].concat()).is_err());
        assert!(
            p(&[&i[..], &["--out", "o", "--bursts"]].concat())
                .unwrap()
                .bursts
        );
    }

    #[test]
    fn the_image_has_no_default() {
        assert_eq!(p(&["--out", "o"]).unwrap_err(), NO_IMAGE);
        assert_eq!(
            p(&["--out", "o", "--image", "x.img"]).unwrap().image,
            "x.img"
        );
    }
}
