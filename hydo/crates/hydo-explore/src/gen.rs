//! Schedule generation, printing, parsing and shrink candidates: the port of explore.py's
//! generators (random, swarm M42, swarm-pos and process M56), the option streams (each from its
//! own splitmix64 stream, so turning one on leaves every other field of a seed's schedule as it
//! was), the sweeps, `render`/`parse`, the finding classes and the shrinker's candidates.
//!
//! [`Ex`] holds what explore.py keeps in module globals: the fault space (the stack's names, or a
//! manifest's after [`crate::space::Space::apply`]), the options and the engine's capabilities.

use crate::compose;
use crate::cover::{self, Cover};
use crate::py::{fdiv, isdigit, py_hex, py_int};
use crate::rng::{mix64, SplitMix, GOLDEN};
use crate::sched::{netem_args, render_fc, render_h, render_preempt, render_tj, render_turns};
use crate::sched::{parse_a, render_a, Fc, Kinds, Pause, Ra, Tj, H, KV, RV, S};
use crate::space::{PfTarget, Space};
use hydo_schedule::ServiceClockChange;
use regex::Regex;
use std::sync::OnceLock;

pub const NORDERS: i64 = 30;
pub const TJ_MAX: i64 = 500000;
pub const TJ_EXPLICIT_MAX: usize = 32;
pub const NF_SALT: u64 = 0x4E46A17C0FFEE046;
pub const BG_SALT: u64 = 0xB0661F7ED5EED0B6;
pub const CC_SALT: u64 = 0x51C0C0C0C0C0C051;
pub const MF_SALT: u64 = 0x3F7A11C0FFEE3F7A;
pub const X_OFF_MAX: i64 = 250;
pub const TURNS_SALT: u64 = 0x7A4E5C0FFEE7A4E5;
pub const BURSTS_SALT: u64 = 0xB0B5EED5C0FFEE77;
pub const Q_DEFAULT: i64 = 1 << 20;
/// The KVM engine's default turn with several vCPUs, in counted exits (`hydo_kvm::smp::Q_DEFAULT`).
pub const KVM_Q_DEFAULT: i64 = 256;
pub const CLOCK_DELTAS: [i64; 10] = [
    -30 * 86400,
    -86400,
    -3600,
    -300,
    -30,
    30,
    300,
    3600,
    86400,
    365 * 86400,
];
pub const FC_SALT: u64 = 0xF2EE2EC0FFEEF2EE;
pub const FC_P: i64 = 50;
pub const FC_NMAX: i64 = 64;
pub const FC_DURS: [i64; 9] = [100, 300, 1000, 3000, 10000, 30000, 60000, 90000, 150000];
pub const FC_MATCH_NMAX: i64 = 32;
pub const PF_SALT: u64 = 0x4854505F46414B45;
pub const PF_P: [i64; 2] = [60, 25];
pub const PF_DELAYS: [i64; 4] = [300, 1000, 3000, 10000];
pub const PF_LATES: [i64; 3] = [1000, 5000, 20000];
pub const PF_LENS: [i64; 5] = [1, 1, 2, 3, 0];
pub const CW_SALT: u64 = 0xC0390538C0FFEE57;
pub const SWARM_SALT: u64 = 0x5A4A5A4A5A4A5A4A;
pub const POS_SALT: u64 = 0x9051710E9051710E;
pub const PROC_SALT: u64 = 0x7E5751A47E5751A4;
/// Milestone 559 (tentative number): `--strategy races`, its slots and its composition.
pub const RACE_SALT: u64 = 0x5ACE_5107_C0FF_E559;
pub const RACE_W_SALT: u64 = 0x5ACE_C0B5_C0FF_E559;
/// The slot lengths `--strategy races` draws, in ms (docs/design/race-finder.md).
pub const RACE_SLOTS_MS: [i64; 4] = [5, 10, 20, 40];
pub const TIMING_SALT: u64 = 0x7417D1CE7417D1CE;
pub const PREEMPT_SALT: u64 = 0x9EE397C0FFEE9EE3;
pub const GF_SALT: u64 = 0x475250435F464C54;
pub const HVM_TJ_MAX: i64 = 1000;
/// M139: the reactions' own stream (`--reactive`).
pub const REACT_SALT: u64 = 0xA5EAC7C0FFEEA5EA;
/// The storage faults' own stream (`--storage-faults`, docs/design/storage-faults.md).
pub const STORAGE_SALT: u64 = 0x5701A6EC0FFEE570;
/// The stream of `--corrupt-several` (Milestone 245): G= on several services at once.
pub const CORRUPT_SEVERAL_SALT: u64 = 0xC0BB5E7E2A1C0FFE;
/// The block faults' own stream (`--block-faults`, Milestone 313, docs/design/block-faults.md).
pub const BLOCK_SALT: u64 = 0xB10C_FA17_5EC7_0313;
/// The workload pauses' own stream (`--pause-workload`, Milestone 216).
pub const WP_SALT: u64 = 0x57A11C0FFEE57A11;
/// How long a drawn pause stops the workload, ms of guest time.
pub const WP_DURS: [i64; 6] = [10, 20, 50, 100, 200, 500];
/// The latest drawn pause start after its step's start, ms of guest time (`--pause-max`).
pub const WP_MAX: i64 = 1000;
/// The walks' own stream (`browser.explore`, Milestone 258).
pub const WALK_SALT: u64 = 0x57A1_4B5E_EDC0_FFEE;
/// Milestone 390: the stream of the faults inside a step of a walk ([`Ex::add_walk_faults`]).
pub const WALK_FAULT_SALT: u64 = 0x57A1_4BFA_C0FF_E390;
/// The share of a walk's schedules that get a fault inside a step, in percent.
pub const WALK_FAULT_PCT: i64 = 40;
/// The delays after the walk's record, in ms of guest time: after an action's start, and after a
/// write that the server answered.
pub const WALK_ACTION_DELAYS: [i64; 5] = [0, 0, 100, 300, 1000];
pub const WALK_WRITE_DELAYS: [i64; 4] = [0, 10, 50, 200];
/// Milestone 401: the stream of `--setup-faults`: in [`SETUP_FAULT_PCT`] percent of a walking
/// image's schedules, a reaction to the k-th write that the server answered during the walk's
/// setup steps (`A=walk.setup_acked#<k>[+<ms>]:<action>`), a power cut (two in three) or a kill
/// of a service, `ms` from [`SETUP_FAULT_DELAYS`].
pub const SETUP_FAULT_SALT: u64 = 0x5E70_FA17_C0FF_E401;
pub const SETUP_FAULT_PCT: i64 = 50;
pub const SETUP_FAULT_DELAYS: [i64; 6] = [0, 10, 200, 1000, 5000, 20000];
/// The upgrades' own stream (`--upgrades`, Milestone 238).
pub const UPGRADE_SALT: u64 = 0x0B6EADEC0FFEE0B6;
/// Milestone 392: how far into its step a drawn upgrade of a web app's backend comes, in ms of
/// guest time: while the step's walk has its pages open. A walk's browser opens its first page
/// some seconds into the step (about 5 s for Vikunja's steps of 12 actions), so an earlier switch
/// meets no open page.
pub const UPGRADE_OFFSETS_MS: [u64; 4] = [3000, 6000, 9000, 12000];
/// The service clocks' own stream (`--service-clocks`, Milestone 375).
pub const SERVICE_CLOCK_SALT: u64 = 0x5C10_C4E5_C0FF_E375;
/// The answer faults' own stream (`--answer-faults`, Milestone 393).
pub const ANSWER_SALT: u64 = 0xA45E_0D3E_5C0F_F393;
/// The link cuts' own stream (`--link-cuts`, Milestone 393).
pub const LINK_CUT_SALT: u64 = 0x11C0_7C07_C0FF_E393;
/// How many answers a drawn `order=` holds, and how long it holds the first (None: the default
/// 3000 ms).
const ORDER_KS: [i64; 4] = [2, 2, 2, 3];
const ORDER_WAITS: [Option<i64>; 3] = [None, Some(1500), Some(6000)];
/// When a drawn link cut starts after its step's start, and how long it lasts, ms of guest time.
const CUT_OFFS: [i64; 6] = [0, 200, 500, 1000, 2000, 4000];
const CUT_DURS: [i64; 4] = [500, 2000, 5000, 15_000];
/// What a drawn `T=<svc>@<at>:<change>` does to one service's clock (Milestone 375,
/// `docs/design/service-clocks.md`): a step of 250 ms, 1.5 s, 5 s, 30 s or 5 minutes either way,
/// as NTP corrects a node or an operator sets it, or a drift of 200 ppm (a poor oscillator) or
/// 50,000 ppm (a node whose clock runs 5 % off, as after a paused VM's catch-up) either way.
pub const SERVICE_CLOCK_CHANGES: [ServiceClockChange; 14] = [
    ServiceClockChange::Step(250),
    ServiceClockChange::Step(-250),
    ServiceClockChange::Step(1500),
    ServiceClockChange::Step(-1500),
    ServiceClockChange::Step(5000),
    ServiceClockChange::Step(-5000),
    ServiceClockChange::Step(30_000),
    ServiceClockChange::Step(-30_000),
    ServiceClockChange::Step(300_000),
    ServiceClockChange::Step(-300_000),
    ServiceClockChange::Drift(200),
    ServiceClockChange::Drift(-200),
    ServiceClockChange::Drift(50_000),
    ServiceClockChange::Drift(-50_000),
];
/// The cluster faults' own stream (`--cluster-faults`, Milestone 195).
pub const CLUSTER_SALT: u64 = 0xC1B57E5C0FFEEC1B;
/// The selectors a cluster kill or pause draws (`primary` only for a group with a probe).
const CLUSTER_SELECTORS: [&str; 5] = ["one", "minority", "majority", "all", "primary"];
/// The partition shapes a cluster network fault draws.
const CLUSTER_SHAPES: [&str; 5] = ["halves", "isolate", "ring", "bridge", "primary"];
/// How many bits a drawn G=...:flip changes, and how many bytes a drawn zero clears.
const G_FLIPS: [i64; 4] = [1, 1, 4, 32];
const G_LENS: [i64; 3] = [512, 4096, 65536];
/// The stack's assertion events a fault reaction waits for (the order service's and its client's
/// `sometimes`/`reachable` assertions that fire during the workload; hydo/stack/main.go).
pub const STACK_REACT_EVENTS: [&str; 9] = [
    "server.store_error",
    "server.kafka_recheck",
    "server.cache_write_skipped",
    "server.not_applied",
    "server.outcome_unknown",
    "server.redis_redialed",
    "client.place_failed",
    "client.definite_failure",
    "client.outcome_unknown",
];
/// The stack's "no progress" events a heal reaction waits for: a client request that failed or
/// whose outcome the client could not know.
pub const STACK_HEAL_EVENTS: [&str; 2] = ["client.outcome_unknown", "client.place_failed"];
/// A fault reaction's delay after its event, ms of guest time.
pub const REACT_DELAYS: [i64; 7] = [0, 0, 10, 50, 200, 1000, 5000];
/// Milestone 305: a `kill-now-<svc>` reaction's delay after its event (`--kill-now`), ms of
/// guest time. A kill at the event's moment meets a window of a few milliseconds that the work
/// the event announced opens, so the delays are short and dense.
pub const REACT_NOW_DELAYS: [i64; 10] = [0, 1, 2, 3, 5, 8, 13, 20, 30, 50];
/// Milestone 309: the stream of `--kill-now`'s own choice. In [`NOW_TAKE_PCT`] percent of the
/// schedules with a fault reaction, the reaction is `kill-now-<svc>` of a service drawn from all
/// the services, and a `K=` or `P=` on that service is left out of the schedule. Without
/// `--kill-now` nothing is drawn from it.
pub const NOW_SALT: u64 = 0x4B11_1A0F_C0FF_EE09;
/// The share, in percent, of the fault reactions that `--kill-now` takes for a kill at the
/// event's moment.
pub const NOW_TAKE_PCT: i64 = 50;
/// Milestone 360: the stream of the power losses of one service that `--reactive` draws. In
/// [`POWERLOSS_TAKE_PCT`] percent of the schedules with a fault reaction, the reaction is
/// `powerloss-<svc>` of a service with `storage:`. Nothing is drawn from it for a manifest
/// without such a service or without `powerloss` in `faults:`, so such an exploration draws the
/// schedules it drew before.
pub const POWERLOSS_SALT: u64 = 0x504C_0551_C0FF_E360;
/// The share, in percent, of the fault reactions that take a power loss of one service.
pub const POWERLOSS_TAKE_PCT: i64 = 25;
/// Milestone 401: the stream of the graceful stops. For a manifest whose `faults:` has `term`,
/// [`TERM_K_PCT`] percent of the schedules with a `K=` make it `K=...:term`, and in
/// [`TERM_TAKE_PCT`] percent of the schedules with a fault reaction that neither `--kill-now` nor
/// a power loss took, the reaction is `term-<svc>` with a short delay of [`REACT_NOW_DELAYS`]: a
/// graceful stop right after an acknowledgement meets the work that the service has answered and
/// not yet finished. Nothing is drawn from it for a manifest without `term`.
pub const TERM_SALT: u64 = 0x7E2A_5709_C0FF_E401;
pub const TERM_K_PCT: i64 = 40;
pub const TERM_TAKE_PCT: i64 = 50;
/// Milestone 401: the stream of the membership changes (`J=`) that `--cluster-faults` draws for a
/// group with `remove:`. In [`MEMBER_PCT`] percent of the schedules a member is removed; half of
/// those aim at a member that the schedule has down then (an operator removes a node that
/// failed), the others at a member that a selector picks, at any step. With `add:` half of the
/// removals add the member again 1 to 4 steps later. Nothing is drawn from it for a manifest
/// without `remove:`.
pub const MEMBER_SALT: u64 = 0x4D3B_E125_C0FF_E401;
pub const MEMBER_PCT: i64 = 40;
/// A heal reaction's delay after its event.
pub const HEAL_DELAYS: [i64; 5] = [0, 100, 500, 2000, 10000];
/// How long a `stop-<svc>-<ms>` reaction stops its service.
pub const REACT_STOP_MS: [i64; 5] = [300, 1000, 3000, 10000, 30000];

const CATEGORIES: [&str; 5] = ["kill", "net", "cut", "disk", "knob"];
const POSITIONS: [&str; 4] = ["early", "middle", "late", "end"];
const POS_CATEGORIES: [&str; 8] = [
    "kill", "pause", "net", "oneway", "clock", "cut", "disk", "knob",
];
const NETEM_KINDS: [&str; 5] = ["delay", "loss", "duplicate", "reorder", "corrupt"];
const GF_P: [i64; 2] = [60, 20];
const GF_KINDS: [&str; 9] = [
    "drop", "drop", "status", "acted", "delay", "reset", "conn", "cut", "hold",
];
const GF_STATUS: [&str; 5] = [
    "UNAVAILABLE",
    "DEADLINE_EXCEEDED",
    "RESOURCE_EXHAUSTED",
    "INTERNAL",
    "ABORTED",
];
const GF_DELAYS: [i64; 3] = [500, 3000, 30000];
const GF_NMSG: [i64; 5] = [0, 1, 1, 2, 5];
const GF_LENS: [i64; 5] = [1, 1, 2, 3, 0];
const GF_SEL: [&str; 4] = ["all", "all", "call", "share"];
const GRPC_KEYS: [&str; 6] = ["rpc", "call", "seed", "cut", "hold", "dir"];

/// The shrinker's "add this variant" callback: it applies a change to a copy of the schedule.
type Var<'a> = &'a mut dyn FnMut(&dyn Fn(&mut S));

/// The engine the schedules are for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend {
    Hvx,
    Hvm,
}

/// What explore.py keeps in module globals.
#[derive(Clone, Debug)]
pub struct Ex {
    pub norders: i64,
    pub svcs: Vec<String>,
    pub net_svcs: Vec<String>,
    pub pause_svcs: Vec<String>,
    pub knobs: Vec<(String, KV)>,
    pub knob_tokens: Vec<String>,
    pub space: Option<Space>,
    pub knob_rule_any: bool,
    pub timing: bool,
    pub tj_pm: Vec<i64>,
    pub new_faults: bool,
    pub preempt: bool,
    pub pct_points: Vec<i64>,
    pub pct_exits: Vec<i64>,
    pub pp_values: Vec<i64>,
    pub xt_rates: Vec<i64>,
    pub buggify: bool,
    /// `--no-faults` (Milestone 306): each seed's workload (its composition and walk) without a
    /// fault: what the workload reaches by itself, for `hydo report --paths --against`.
    pub no_faults: bool,
    pub concurrency: bool,
    pub more_faults: bool,
    /// `--storage-faults`: G= and L= from their own stream (STORAGE_SALT).
    pub storage_faults: bool,
    /// `--corrupt-several` (Milestone 245): a drawn G= on several services, from its own stream
    /// (CORRUPT_SEVERAL_SALT).
    pub corrupt_several: bool,
    /// `--block-faults` (Milestone 313): one block fault per drawn schedule, from its own
    /// stream (BLOCK_SALT).
    pub block_faults: bool,
    /// `--cluster-faults` (M195): kills and pauses of a group's members and partitions of a
    /// group, from their own stream (CLUSTER_SALT).
    pub cluster_faults: bool,
    /// `--pause-workload` (Milestone 216): a timed pause of the workload's own process tree
    /// (`P=workload@<at>~<off>:<dur>`) from its own stream (WP_SALT), starting at most
    /// `pause_max` ms after its step's start.
    pub workload_pauses: bool,
    /// `--upgrades` (Milestone 238): upgrades of the services with `versions:` (`U=`) from
    /// their own stream (UPGRADE_SALT).
    pub upgrades: bool,
    /// `--service-clocks` (Milestone 375): steps and drifts of one service's own clock
    /// (`T=<svc>@<at>:<change>`) for the services with `clock: own`, from their own stream
    /// (SERVICE_CLOCK_SALT).
    pub service_clocks: bool,
    /// `--answer-faults` (Milestone 393): answers in another order and requests sent twice on
    /// the fakes' and HTTP proxies' routes, from their own stream (ANSWER_SALT).
    pub answer_faults: bool,
    /// `--link-cuts` (Milestone 393): cuts of the browser's link while a step runs, from their
    /// own stream (LINK_CUT_SALT).
    pub link_cuts: bool,
    /// `--setup-faults` (Milestone 401): a power cut or a kill right after a write of the walk's
    /// setup steps, from its own stream (SETUP_FAULT_SALT).
    pub setup_faults: bool,
    pub pause_max: i64,
    /// `--pause-thread` (Milestone 226): the targets a drawn pause names, `workload/<name>`
    /// (and `workload` with `--pause-workload`); empty: `workload` only.
    pub pause_targets: Vec<String>,
    /// `--pause-min` (Milestone 226): the earliest start of a drawn pause (default 0).
    pub pause_min: i64,
    /// `--pause-lengths` (Milestone 226): the lengths a drawn pause takes; empty: WP_DURS.
    pub pause_lengths: Vec<i64>,
    pub cf_range: Option<(i64, i64)>,
    pub backend: Backend,
    /// hvm: the image has a data disk / tc (hvm_backend.configure).
    pub hvm_disk: bool,
    pub hvm_tc: bool,
    /// Milestone 565 (tentative number): with the strategy `random`, every `races_every`-th seed
    /// is a schedule of `--strategy races` ([`Ex::race_seed`]); 0: none. `hydo explore` sets it
    /// from `--races-every` or the image's fingerprint epoch, and only when the races can run
    /// ([`Ex::races_refusal`]).
    pub races_every: u64,
    pub turns: bool,
    pub bursts: bool,
    /// The KVM engine with several vCPUs (docs/design/kvm-vcpus.md): its turns `q=` count VM
    /// exits (default [`KVM_Q_DEFAULT`]), so `--turns` draws their lengths from exit ranges, and
    /// `render` keeps `q=` and `qs=`, which the one-vCPU engines refuse.
    pub turns_in_exits: bool,
    pub freeze_call: bool,
    pub fc_nmax: i64,
    pub fc_pairs: Vec<(String, String)>,
    pub fc_match: Vec<(String, Option<char>)>,
    pub protocol_faults: bool,
    pub pf_targets: Vec<PfTarget>,
    /// `--protocol-cover` (Milestone 257): the walk over every (target, step, kind) cell, set
    /// after the probe run ([`crate::cover`]); `None` draws exactly as before.
    pub pf_cover: Option<Cover>,
    pub grpc_on: bool,
    pub grpc_targets: Vec<(String, Vec<String>)>,
    pub compose: bool,
    /// M139 `--reactive fault|heal|both`: add a fault reaction (A=...:cut|kill-|stop-) and/or
    /// turn a counted pause into one healed at the first sign of no progress (A=...:cont-).
    pub react_fault: bool,
    pub react_heal: bool,
    /// The assertion ids a fault reaction waits for (`--react-events`; the stack's by default).
    pub react_events: Vec<String>,
    /// The assertion ids a heal reaction waits for (`--heal-events`).
    pub heal_events: Vec<String>,
    /// `--kill-now` (Milestone 305): a fault reaction's kill is `kill-now-<svc>`, with its delay
    /// from [`REACT_NOW_DELAYS`]. False: exactly the old draws.
    pub react_kill_now: bool,
    /// The manifest's `clock_points:` (Milestone 225): clock steps to a time (`T=<at>:@...`)
    /// drawn beside the fixed amounts of [`CLOCK_DELTAS`]. Empty: exactly the old draws.
    pub clock_points: Vec<String>,
    /// `--reactive-at` (Milestone 345): every schedule is one cell of this grid of aimed
    /// reactions ([`crate::aim`]) instead of a drawn one. None: exactly the old draws.
    pub aim: Option<crate::aim::Aim>,
}

impl Default for Ex {
    fn default() -> Ex {
        let svcs: Vec<String> = ["mysql", "kafka", "redis"].map(String::from).to_vec();
        let mut pause = svcs.clone();
        pause.push("front".into());
        Ex {
            norders: NORDERS,
            net_svcs: svcs.clone(),
            svcs,
            pause_svcs: pause,
            knobs: vec![
                ("M".into(), KV::Int(2)),
                ("M".into(), KV::Int(0)),
                ("R".into(), KV::Str("everysec".into())),
                ("R".into(), KV::Str("no".into())),
            ],
            knob_tokens: vec!["M".into(), "R".into()],
            space: None,
            knob_rule_any: false,
            timing: false,
            tj_pm: vec![50, 100, 200],
            new_faults: false,
            preempt: false,
            pct_points: vec![10, 40],
            pct_exits: vec![3000, 10000],
            pp_values: vec![1 << 16, 1 << 14],
            xt_rates: vec![4, 16],
            buggify: false,
            no_faults: false,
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
            pause_max: WP_MAX,
            pause_targets: Vec::new(),
            pause_min: 0,
            pause_lengths: Vec::new(),
            cf_range: None,
            backend: Backend::Hvx,
            hvm_disk: false,
            hvm_tc: false,
            races_every: 0,
            turns: false,
            bursts: false,
            turns_in_exits: false,
            freeze_call: false,
            fc_nmax: FC_NMAX,
            fc_pairs: Vec::new(),
            fc_match: Vec::new(),
            protocol_faults: false,
            pf_targets: Vec::new(),
            pf_cover: None,
            grpc_on: false,
            grpc_targets: Vec::new(),
            clock_points: Vec::new(),
            compose: true,
            react_fault: false,
            react_heal: false,
            react_events: STACK_REACT_EVENTS.map(String::from).to_vec(),
            heal_events: STACK_HEAL_EVENTS.map(String::from).to_vec(),
            react_kill_now: false,
            aim: None,
        }
    }
}

fn kinds_draw(r: &mut SplitMix) -> Kinds {
    let mut kinds: Kinds = Vec::new();
    for _ in 0..r.rng(1, 2) {
        let k = r.pick(&NETEM_KINDS);
        if !kinds.iter().any(|(x, _)| x == k) {
            // explore.py builds the whole {kind: value} dict before indexing it: five draws
            let vals = [
                r.rng(10, 300),
                r.rng(5, 60),
                r.rng(5, 50),
                r.rng(10, 50),
                r.rng(1, 10),
            ];
            let i = NETEM_KINDS.iter().position(|x| *x == k).unwrap_or(0);
            kinds.push((k.to_string(), vals[i]));
        }
    }
    kinds
}

fn one(k: &str, v: i64) -> Kinds {
    vec![(k.to_string(), v)]
}

/// The rules of one `H=` token of `kind` on `tg` with its drawn values: a status code (index
/// `st` into hydo's own four and the route's `errors:`), a `retry-after=` for a 429 or 503, an
/// `effect=yes`, a delay, a webhook's lateness. `--protocol-faults` and `--protocol-cover` share it.
fn pf_rules(
    tg: &PfTarget,
    kind: &str,
    st: i64,
    ra: Option<i64>,
    eff: bool,
    dl: i64,
    late: i64,
) -> Vec<(String, RV)> {
    match kind {
        "status" => {
            let mut codes: Vec<i64> = if tg.proto == "grpc" {
                vec![14, 4, 8, 13]
            } else {
                vec![500, 502, 503, 429]
            };
            // the route's own error answers (`errors:`, Milestone 249); none: as before
            for c in &tg.statuses {
                if !codes.contains(c) {
                    codes.push(*c);
                }
            }
            let code = codes[(st as usize) % codes.len()];
            let mut r = vec![("status".to_string(), RV::Int(code))];
            if let Some(ra) = ra.filter(|_| code == 429 || code == 503) {
                r.push(("retry-after".into(), RV::Int(ra)));
            }
            if eff {
                r.push(("effect".into(), RV::Str("yes".into())));
            }
            r
        }
        "delay" => vec![("delay".into(), RV::Int(dl))],
        "late" => vec![("late".into(), RV::Int(late))],
        k => vec![(k.to_string(), RV::None)],
    }
}

fn re(cell: &'static OnceLock<Regex>, pat: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pat).expect("a valid pattern"))
}

impl Ex {
    pub fn space_composed(&self) -> bool {
        self.space.as_ref().is_some_and(Space::composed)
    }

    // ------------------------------------------------------------ generators
    pub fn generate(&self, seed: u64) -> S {
        let n_ = self.norders;
        let mut r = SplitMix::new(seed);
        let mut s = S::new("none", r.next());
        if r.below(100) < 40 {
            let at = r.rng(0, n_ - 4);
            let svc = r.pick(&self.svcs);
            s.k = Some((svc, at, r.rng(1, 4.min(n_ - at))));
        }
        if r.below(100) < 40 {
            let a = r.rng(0, n_ - 2);
            let b = r.rng(a + 1, n_.min(a + 15));
            let kinds = kinds_draw(&mut r);
            s.n = Some((r.pick(&self.net_svcs), a, b, kinds));
        }
        let x = r.below(100);
        s.disk = if x < 45 {
            "none".into()
        } else if x < 60 {
            format!("ioerr:{}", r.rng(1, 3))
        } else if x < 85 {
            "cut".into()
        } else {
            format!("lying:{}", r.rng(2, 12))
        };
        if s.disk == "cut" || s.disk_is("lying") {
            s.c = Some(r.rng(1, n_));
        }
        if r.below(100) < 20 {
            let (t, v) = r.pick(&self.knobs);
            s.set_knob(&t, v);
        }
        s
    }

    pub fn swarm_categories(seed: u64) -> (Vec<&'static str>, SplitMix) {
        let mut r = SplitMix::new(seed ^ SWARM_SALT);
        let mut on: Vec<&'static str> = CATEGORIES
            .iter()
            .copied()
            .filter(|_| r.below(2) != 0)
            .collect();
        if on.is_empty() {
            on = vec![r.pick(&CATEGORIES)];
        }
        (on, r)
    }

    pub fn generate_swarm(&self, seed: u64) -> S {
        let n_ = self.norders;
        let (on, mut r) = Ex::swarm_categories(seed);
        let mut s = S::new("none", r.next());
        if on.contains(&"kill") {
            let at = r.rng(0, n_ - 4);
            let svc = r.pick(&self.svcs);
            s.k = Some((svc, at, r.rng(1, 4.min(n_ - at))));
        }
        if on.contains(&"net") {
            let a = r.rng(0, n_ - 2);
            let b = r.rng(a + 1, n_.min(a + 15));
            let kinds = kinds_draw(&mut r);
            s.n = Some((r.pick(&self.net_svcs), a, b, kinds));
        }
        if on.contains(&"disk") {
            let opts = [
                format!("ioerr:{}", r.rng(1, 3)),
                format!("lying:{}", r.rng(2, 12)),
            ];
            s.disk = r.pick(&opts);
            if s.disk_is("lying") {
                s.c = Some(r.rng(1, n_));
            }
        }
        if on.contains(&"cut") && s.disk == "none" {
            s.disk = "cut".into();
            s.c = Some(r.rng(1, n_));
        }
        if on.contains(&"knob") {
            let (t, v) = r.pick(&self.knobs);
            s.set_knob(&t, v);
        }
        s
    }

    fn pos_start(&self, r: &mut SplitMix, pos: &str) -> i64 {
        let n_ = self.norders;
        let (lo, hi) = match pos {
            "early" => (0, fdiv(n_, 3) - 1),
            "middle" => (fdiv(n_, 3), fdiv(2 * n_, 3) - 1),
            "late" => (fdiv(2 * n_, 3), n_ - 5),
            _ => (n_ - 4, n_ - 1),
        };
        r.rng(lo, hi)
    }

    fn pos_window(&self, r: &mut SplitMix, pos: &str, maxlen: i64) -> (i64, i64) {
        let a = self.pos_start(r, pos);
        let b = if pos == "end" {
            self.norders
        } else {
            r.rng(a + 1, self.norders.min(a + maxlen))
        };
        (a, b)
    }

    pub fn generate_swarm_pos(&self, seed: u64) -> S {
        let n_ = self.norders;
        let mut r = SplitMix::new(seed ^ POS_SALT);
        let mut on: Vec<&str> = POS_CATEGORIES
            .iter()
            .copied()
            .filter(|_| r.below(2) != 0)
            .collect();
        if on.is_empty() {
            on = vec![r.pick(&POS_CATEGORIES)];
        }
        let pos: Vec<&str> = POS_CATEGORIES.iter().map(|_| r.pick(&POSITIONS)).collect();
        let p = |c: &str| pos[POS_CATEGORIES.iter().position(|x| *x == c).unwrap_or(0)];
        let mut s = S::new("none", r.next());
        if on.contains(&"kill") {
            let at = self.pos_start(&mut r, p("kill"));
            let svc = r.pick(&self.svcs);
            let down = if p("kill") == "end" {
                n_ - at
            } else {
                r.rng(1, 4.min(n_ - at))
            };
            s.k = Some((svc, at, down));
        }
        if on.contains(&"pause") {
            let at = self.pos_start(&mut r, p("pause"));
            if p("pause") == "end" || r.below(2) != 0 {
                let svc = r.pick(&self.pause_svcs);
                let n = if p("pause") == "end" {
                    n_ - at
                } else {
                    r.rng(1, 3)
                };
                s.p = Some(Pause::Plus(svc, at, n));
            } else {
                let svc = r.pick(&self.pause_svcs);
                let off = r.rng(0, 500);
                s.p = Some(Pause::Timed(svc, at, off, r.rng(500, 30000)));
            }
        }
        if on.contains(&"net") {
            let (a, b) = self.pos_window(&mut r, p("net"), 15);
            let kinds = kinds_draw(&mut r);
            s.n = Some((r.pick(&self.net_svcs), a, b, kinds));
        }
        if on.contains(&"oneway") && s.n.is_none() {
            let (a, b) = self.pos_window(&mut r, p("oneway"), 10);
            let kinds = if r.below(2) != 0 {
                one("loss", r.rng(30, 100))
            } else {
                one("delay", r.rng(100, 3000))
            };
            let svc = r.pick(&self.net_svcs);
            let d = r.pick(&["req", "resp"]).to_string();
            s.o = Some((svc, a, b, d, kinds));
        }
        if on.contains(&"clock") {
            let at = self.pos_start(&mut r, p("clock"));
            self.clock_draw(&mut s, &mut r, at);
        }
        if on.contains(&"disk") {
            let opts = [
                format!("ioerr:{}", r.rng(1, 3)),
                format!("lying:{}", r.rng(2, 12)),
            ];
            s.disk = r.pick(&opts);
            if s.disk_is("lying") {
                s.c = Some(self.pos_start(&mut r, p("disk")) + 1);
            }
        }
        if on.contains(&"cut") && s.disk == "none" {
            s.disk = "cut".into();
            s.c = Some(self.pos_start(&mut r, p("cut")) + 1);
        }
        if on.contains(&"knob") {
            let (t, v) = r.pick(&self.knobs);
            s.set_knob(&t, v);
        }
        s
    }

    pub fn generate_process(&self, seed: u64) -> S {
        let n_ = self.norders;
        let mut r = SplitMix::new(seed ^ PROC_SALT);
        let n = r.rng(2, 4);
        let mut order: Vec<&str> = Vec::new();
        while (order.len() as i64) < n {
            let k = r.pick(&["K", "P", "net", "T"]);
            if !order.contains(&k) {
                order.push(k);
            }
        }
        let mut s = S::new("none", r.next());
        let w = fdiv(n_, n);
        for (i, k) in order.iter().enumerate() {
            let i = i as i64;
            let (lo, hi) = (i * w, if i == n - 1 { n_ } else { (i + 1) * w });
            let a = r.rng(lo, lo.max(hi - 2));
            let b = if i == n - 1 && r.below(2) != 0 {
                n_
            } else {
                r.rng(a + 1, hi)
            };
            match *k {
                "K" => s.k = Some((r.pick(&self.svcs), a, b - a)),
                "P" => s.p = Some(Pause::Plus(r.pick(&self.pause_svcs), a, b - a)),
                "T" => self.clock_draw(&mut s, &mut r, a),
                _ => {
                    if r.below(2) != 0 {
                        let svc = r.pick(&self.net_svcs);
                        let kinds = if r.below(2) != 0 {
                            one("loss", r.rng(20, 100))
                        } else {
                            one("delay", r.rng(100, 1000))
                        };
                        s.n = Some((svc, a, b, kinds));
                    } else {
                        let svc = r.pick(&self.net_svcs);
                        let d = r.pick(&["req", "resp"]).to_string();
                        let kinds = if r.below(2) != 0 {
                            one("loss", r.rng(30, 100))
                        } else {
                            one("delay", r.rng(100, 3000))
                        };
                        s.o = Some((svc, a, b, d, kinds));
                    }
                }
            }
        }
        if r.below(5) == 0 {
            s.disk = "cut".into();
            s.c = Some(n_);
        }
        s
    }

    /// Milestone 559 (tentative number): the services where `--strategy races` puts its slots,
    /// as (fronts, stores). A store is a service with a port that another service depends on
    /// (`depends_on`); a front is one with a port that no service depends on, which the
    /// workload's commands call. Without `depends_on` every service with a port is a front, and
    /// there is no store. Without a manifest (the stack): the services of `N=`.
    pub fn race_ports(&self) -> (Vec<String>, Vec<String>) {
        let Some(sp) = &self.space else {
            let v: Vec<String> = self
                .net_svcs
                .iter()
                .filter(|x| !x.contains('-') && *x != "-")
                .cloned()
                .collect();
            return (v, Vec::new());
        };
        let mut used: Vec<String> = Vec::new();
        if let Some(svcs) = sp.m.get("services").and_then(|v| v.as_array()) {
            for x in svcs {
                if let Some(d) = x.get("depends_on").and_then(|v| v.as_array()) {
                    used.extend(d.iter().filter_map(|v| v.as_str()).map(str::to_string));
                }
            }
        }
        let fronts: Vec<String> = sp
            .ported
            .iter()
            .filter(|p| !used.contains(p))
            .cloned()
            .collect();
        let stores: Vec<String> = sp
            .ported
            .iter()
            .filter(|p| used.contains(p))
            .cloned()
            .collect();
        (fronts, stores)
    }

    /// Milestone 559 (tentative number): `--strategy races` (docs/design/race-finder.md). No
    /// fault: lockstep slots (netem's `slot`, `slot,<ms>ms`) for the whole workload on the port
    /// of a front (`N=<front>`), so that requests under way at the same time reach it together,
    /// and on the port of a store (`O=<store>:req`, or `N=<store>` alone), so that the statements
    /// of those requests reach it in rounds: every request's read before any request's write.
    /// Half of the schedules slot both, a quarter the front only, a quarter the store only. The
    /// slot is 5, 10, 20 or 40 ms. The composition comes from [`compose::race_draw`]: as many
    /// commands at once as the plan allows. Every draw is made whether it is used or not.
    pub fn generate_races(&self, seed: u64) -> S {
        let n_ = self.norders;
        let mut r = SplitMix::new(seed ^ RACE_SALT);
        let mut s = S::new("none", r.next());
        let w = r.pick(&RACE_SLOTS_MS);
        let place = r.below(4);
        let (fi, si) = (r.next(), r.next());
        let (fronts, stores) = self.race_ports();
        let at = |v: &Vec<String>, i: u64| {
            (!v.is_empty()).then(|| v[(i % v.len() as u64) as usize].clone())
        };
        let (front, store) = (at(&fronts, fi), at(&stores, si));
        let slot = one("slot", w);
        match (front, store) {
            (Some(f), Some(st)) => match place {
                0 | 1 => {
                    s.n = Some((f, 0, n_, slot.clone()));
                    s.o = Some((st, 0, n_, "req".into(), slot));
                }
                2 => s.n = Some((f, 0, n_, slot)),
                _ => s.n = Some((st, 0, n_, slot)),
            },
            (Some(x), None) | (None, Some(x)) => s.n = Some((x, 0, n_, slot)),
            (None, None) => {}
        }
        s
    }

    /// Milestone 559 (tentative number): why `--strategy races` cannot run on this image, if it
    /// cannot: no service with a port to put slots on, or no `tc` in the image to hold packets.
    pub fn races_refusal(&self) -> Option<&'static str> {
        let (fronts, stores) = self.race_ports();
        if fronts.is_empty() && stores.is_empty() {
            Some(
                "no service of this image has a port, so there is no request to make meet; give \
                 the services their port: (hydo guide races)",
            )
        } else if self
            .space
            .as_ref()
            .is_some_and(|sp| !sp.has_fault("network") && !sp.has_fault("oneway"))
        {
            Some(
                "this image's faults: lists neither network nor oneway, so it has no tc to hold \
                 packets in slots; add network to faults: and build the image again (hydo guide \
                 races)",
            )
        } else if self.backend == Backend::Hvm && !self.hvm_tc {
            Some(
                "this image has no tc, so it cannot hold packets in slots; rebuild it with hydo \
                 build (hydo guide races)",
            )
        } else {
            None
        }
    }

    /// Milestone 565 (tentative number): whether the seed of the strategy `random` is a schedule
    /// of `--strategy races`: every [`Ex::races_every`]-th seed (docs/design/race-finder.md).
    pub fn race_seed(&self, strategy: &str, seed: u64) -> bool {
        strategy == "random" && self.races_every > 0 && seed.is_multiple_of(self.races_every)
    }

    pub fn generator(&self, strategy: &str, seed: u64) -> S {
        match strategy {
            "swarm" => self.generate_swarm(seed),
            "swarm-pos" => self.generate_swarm_pos(seed),
            "process" => self.generate_process(seed),
            "races" => self.generate_races(seed),
            _ => self.generate(seed),
        }
    }

    // ------------------------------------------------------------ option streams
    pub fn add_timing(&self, mut s: S, seed: u64) -> S {
        if self.timing {
            let mut t = SplitMix::new(seed ^ TIMING_SALT);
            if t.below(100) < 50 {
                let sd = t.next();
                s.tj = Some(Tj::Seed {
                    seed: sd,
                    pm: t.pick(&self.tj_pm),
                    max: TJ_MAX,
                    lo: 0,
                    hi: 0,
                });
            }
        }
        s
    }

    pub fn add_preempt(&self, mut s: S, seed: u64) -> S {
        if self.preempt {
            let mut t = SplitMix::new(seed ^ PREEMPT_SALT);
            if t.below(100) < 50 {
                if self.backend == Backend::Hvm {
                    let a = t.next();
                    let b = t.pick(&self.pct_points);
                    s.pct = Some((a, b, t.pick(&self.pct_exits)));
                } else if t.below(2) != 0 {
                    let pp = t.pick(&self.pp_values);
                    s.pp = Some(pp);
                    // hvx refuses a tick-jitter delay of a tick period or more, and `pp=`
                    // shortens the period: with --timing, keep the drawn jitter below half the
                    // new period (TJ_MAX is about half the default period). Until M208 the pair
                    // was drawn as it came and every such run was refused.
                    if let Some(Tj::Seed { max, .. }) = &mut s.tj {
                        if *max >= pp {
                            *max = (pp / 2).max(1);
                        }
                    }
                } else {
                    let a = t.next();
                    s.xt = Some((a, t.pick(&self.xt_rates), 500));
                }
            }
        }
        s
    }

    pub fn add_turns(&self, mut s: S, seed: u64) -> S {
        if self.turns {
            let mut t = SplitMix::new(seed ^ TURNS_SALT);
            let on = t.below(100) < 50;
            let x = t.below(100);
            let seeded = t.below(2) != 0;
            let qs = match t.next() {
                0 => 1,
                v => v,
            };
            // the same draws on every engine; only the ranges differ. A KVM turn ends only at a
            // counted exit, so it is coarse: a third of the drawn turns are short (a switch
            // after at most 32 exits), the rest around the default of 256 exits
            let q = if self.turns_in_exits {
                if x < 35 {
                    t.rng(1, 32)
                } else if x < 65 {
                    t.rng(33, KVM_Q_DEFAULT - 1)
                } else {
                    t.rng(KVM_Q_DEFAULT / 2, 2 * KVM_Q_DEFAULT)
                }
            } else if x < 10 {
                t.rng(1, 100)
            } else if x < 20 {
                t.rng(101, 10000)
            } else {
                t.rng(Q_DEFAULT / 2, 2 * Q_DEFAULT)
            };
            if on {
                s.q = Some((q, if seeded { qs } else { 0 }));
            }
        }
        if self.bursts {
            let mut t = SplitMix::new(seed ^ BURSTS_SALT);
            let on = t.below(100) < 50;
            let blen = t.rng(2000, 200000);
            let bq = t.rng(20, 1000);
            let pm = t.pick(&[50, 100, 250, 500, 1000]);
            let bs = match t.next() {
                0 => 1,
                v => v,
            };
            if on {
                s.qb = Some((blen, bq, pm, bs));
            }
        }
        s
    }

    pub fn add_new_faults(&self, mut s: S, seed: u64, swarm: bool) -> S {
        if !self.new_faults {
            return s;
        }
        let n_ = self.norders;
        let mut t = SplitMix::new(seed ^ NF_SALT);
        let p_on = if swarm { 50 } else { 35 };
        if t.below(100) < p_on {
            let svc = t.pick(&self.pause_svcs);
            let at = t.rng(0, n_ - 2);
            if t.below(2) != 0 {
                s.p = Some(Pause::Plus(svc, at, t.rng(1, 3)));
            } else {
                let off = t.rng(0, 500);
                s.p = Some(Pause::Timed(svc, at, off, t.rng(500, 30000)));
            }
        }
        if t.below(100) < p_on {
            let at = t.rng(0, n_ - 1);
            self.clock_draw(&mut s, &mut t, at);
        }
        if t.below(100) < p_on {
            let svc = t.pick(&self.net_svcs);
            let a = t.rng(0, n_ - 2);
            let b = t.rng(a + 1, n_.min(a + 10));
            let d = t.pick(&["req", "resp"]).to_string();
            let kinds = if t.below(2) != 0 {
                one("loss", t.rng(30, 100))
            } else {
                one("delay", t.rng(100, 3000))
            };
            if s.n.is_none() {
                s.o = Some((svc, a, b, d, kinds));
            }
        }
        s
    }

    /// explore.py `fc_n`: log-uniform over 1 .. nmax.
    pub fn fc_n(&self, t: &mut SplitMix, nmax: Option<i64>) -> i64 {
        let nmax = nmax.filter(|n| *n != 0).unwrap_or(self.fc_nmax);
        fc_value(t.below(1000), nmax)
    }

    pub fn add_freeze_call(&self, mut s: S, seed: u64) -> S {
        if !self.freeze_call || self.fc_pairs.is_empty() {
            return s;
        }
        let mut t = SplitMix::new(seed ^ FC_SALT);
        let on = t.below(100) < FC_P;
        let pair = t.pick(&self.fc_pairs);
        let d = t.pick(&['>', '<']);
        let step = t.rng(0, self.norders - 1);
        let dur = t.pick(&FC_DURS);
        let want_match = t.below(2) != 0;
        let mi = t.below((self.fc_match.len() as i64).max(1));
        let n_all = self.fc_n(&mut t, None);
        let n_match = self.fc_n(&mut t, Some(FC_MATCH_NMAX));
        let use_match = !self.fc_match.is_empty() && want_match;
        if on {
            s.f = Some(if use_match {
                let (m, md) = self.fc_match[mi as usize].clone();
                Fc {
                    svc: pair.0,
                    dir: md.unwrap_or(d),
                    peer: pair.1,
                    step,
                    n: n_match,
                    matched: Some(m),
                    dur,
                }
            } else {
                Fc {
                    svc: pair.0,
                    dir: d,
                    peer: pair.1,
                    step,
                    n: n_all,
                    matched: None,
                    dur,
                }
            });
        }
        s
    }

    pub fn add_protocol_faults(&self, mut s: S, seed: u64) -> S {
        if !self.protocol_faults || self.pf_targets.is_empty() {
            return s;
        }
        let n_ = self.norders;
        let mut t = SplitMix::new(seed ^ PF_SALT);
        let mut hs = Vec::new();
        for pk in PF_P {
            let on = t.below(100) < pk;
            let tg = t.pick(&self.pf_targets);
            let kix = t.below(1 << 30);
            let a = t.below(n_);
            let ln = t.pick(&PF_LENS);
            let st = t.below(1 << 30);
            let ra = t.pick(&[None, Some(1), Some(2)]);
            let dl = t.pick(&PF_DELAYS);
            let late = t.pick(&PF_LATES);
            let p = t.pick(&[100, 100, 50, 25]);
            let eff = t.below(100) < 30;
            if !on {
                continue;
            }
            let mut kinds = tg.req.clone();
            kinds.extend(tg.hook.iter().cloned());
            let kind = kinds[(kix as usize) % kinds.len()].clone();
            let b = if ln == 0 { n_ } else { n_.min(a + ln) };
            let mut rules = pf_rules(&tg, &kind, st, ra, eff, dl, late);
            if p < 100 {
                rules.push(("p".into(), RV::Int(p)));
            }
            hs.push(H {
                target: tg.name.clone(),
                a,
                b,
                rules,
            });
        }
        if !hs.is_empty() {
            s.h = hs;
        }
        s
    }

    /// The steps a cover's pairs take: the workload's own (a test workload's too, which the
    /// generators draw as for 4), else the explorer's.
    pub fn cover_steps(&self) -> i64 {
        match &self.space {
            Some(sp) => sp.steps.max(1),
            None => self.norders,
        }
    }

    /// `--protocol-cover` (Milestone 257, [`crate::cover`]): the token of seed `seed`'s cell, as
    /// the schedule's first `H=` token, its values from the cover's own stream
    /// ([`cover::COVER_SALT`]). Without a cover (the default) the schedule is returned as it is.
    pub fn add_protocol_cover(&self, mut s: S, seed: u64) -> S {
        let Some(cell) = self.pf_cover.as_ref().and_then(|c| cover::cell_of(c, seed)) else {
            return s;
        };
        let Some(tg) = self.pf_targets.get(cell.target) else {
            return s;
        };
        let mut t = SplitMix::new(seed ^ cover::COVER_SALT);
        let st = t.below(1 << 30);
        let ra = t.pick(&[None, Some(1), Some(2)]);
        let dl = t.pick(&PF_DELAYS);
        let late = t.pick(&PF_LATES);
        let eff = t.below(100) < 30;
        s.h.insert(
            0,
            H {
                target: tg.name.clone(),
                a: cell.step,
                b: cell.step + 1,
                rules: pf_rules(tg, &cell.kind, st, ra, eff, dl, late),
            },
        );
        s
    }

    pub fn add_grpc_faults(&self, mut s: S, seed: u64) -> S {
        if !self.grpc_on || self.grpc_targets.is_empty() {
            return s;
        }
        let n_ = self.norders;
        let mut t = SplitMix::new(seed ^ GF_SALT);
        let mut hs = Vec::new();
        for gp in GF_P {
            let on = t.below(100) < gp;
            let tg = t.pick(&self.grpc_targets);
            let kind = t.pick(&GF_KINDS);
            let a = t.below(n_);
            let ln = t.pick(&GF_LENS);
            let st = t.pick(&GF_STATUS);
            let dl = t.pick(&GF_DELAYS);
            let nm = t.pick(&GF_NMSG);
            let dreq = t.below(100) < 30;
            let sel = t.pick(&GF_SEL);
            let coff = t.below(3);
            let p = t.pick(&[50, 25]);
            let sd = t.below(1000);
            let rix = t.below(1 << 30);
            if !on {
                continue;
            }
            let b = if ln == 0 { n_ } else { n_.min(a + ln) };
            let rs = |k: &str, v: RV| (k.to_string(), v);
            let dir = || {
                if dreq {
                    vec![rs("dir", RV::Str("req".into()))]
                } else {
                    vec![]
                }
            };
            let mut rules: Vec<(String, RV)> = match kind {
                "drop" => vec![rs("drop", RV::None)],
                "status" => vec![rs("status", RV::Str(st.into()))],
                "acted" => vec![
                    rs("status", RV::Str(st.into())),
                    rs("effect", RV::Str("yes".into())),
                ],
                "delay" => vec![rs("delay", RV::Int(dl))],
                "reset" => vec![rs("reset", RV::None)],
                "conn" => vec![rs("reset", RV::Str("conn".into()))],
                "cut" => [vec![rs("cut", RV::Int(nm))], dir()].concat(),
                _ => [vec![rs("hold", RV::Int(nm))], dir()].concat(),
            };
            let (name, paths) = tg;
            if !paths.is_empty() {
                let path = &paths[(rix as usize) % paths.len()];
                let m = path.rsplit('/').next().unwrap_or(path);
                rules.push(rs("rpc", RV::Str(m.to_string())));
            }
            if sel == "call" {
                rules.push(rs("call", RV::Int(a + 1 + coff)));
            } else if sel == "share" {
                rules.push(rs("p", RV::Int(p)));
                rules.push(rs("seed", RV::Int(sd)));
            }
            hs.push(H {
                target: name,
                a,
                b,
                rules,
            });
        }
        if !hs.is_empty() {
            s.h.extend(hs);
        }
        s
    }

    pub fn add_compose(&self, mut s: S, seed: u64) -> S {
        if self.compose && self.space_composed() {
            let meta = self
                .space
                .as_ref()
                .and_then(|sp| sp.compose.as_ref())
                .expect("a composed plan");
            let mut r = SplitMix::new(seed ^ CW_SALT);
            s.w = Some(compose::draw(&mut || r.next(), meta));
        }
        s
    }

    pub fn add_buggify(&self, mut s: S, seed: u64) -> S {
        if self.buggify {
            s.b = Some(format!("{:x}", SplitMix::new(seed ^ BG_SALT).next()));
        }
        s
    }

    pub fn add_concurrency(&self, mut s: S, seed: u64) -> S {
        if self.concurrency {
            let mut t = SplitMix::new(seed ^ CC_SALT);
            if t.below(100) < 60 {
                let n = t.pick(&[2, 4, 8]);
                s.cq = Some((n, t.below(100) < 30));
            }
        }
        s
    }

    pub fn add_more_faults(&self, mut s: S, seed: u64, strategy: &str) -> S {
        if !self.more_faults {
            return s;
        }
        let mut t = SplitMix::new(seed ^ MF_SALT);
        let px = match strategy {
            "random" => 30,
            "swarm" | "swarm-pos" => 50,
            "process" => 40,
            _ => 30,
        };
        let pcf = match strategy {
            "random" => 40,
            "swarm" | "swarm-pos" => 50,
            "process" => 60,
            _ => 40,
        };
        let x_on = t.below(100) < px;
        let x_svc = t.next();
        let x_at = t.rng(0, self.norders - 1);
        let x_off = t.rng(0, X_OFF_MAX);
        let c_on = t.below(100) < pcf;
        let c_k = t.next();
        let c_ok = c_on
            && self.cf_range.is_some()
            && s.k.is_none()
            && (s.disk == "none" || s.disk == "cut")
            && self.space.as_ref().is_none_or(|sp| sp.has_fault("cut"));
        if x_on && self.space.is_none() {
            let svcs: Vec<&String> = self
                .pause_svcs
                .iter()
                .filter(|v| s.k.as_ref().is_none_or(|k| **v != k.0) && (!c_ok || *v == "front"))
                .collect();
            if !svcs.is_empty() {
                s.x = Some((
                    svcs[(x_svc % svcs.len() as u64) as usize].clone(),
                    x_at,
                    x_off,
                ));
            }
        }
        if c_ok {
            let (lo, hi) = self.cf_range.expect("checked");
            s.disk = "cut".into();
            s.c = None;
            s.cf = Some(lo + crate::py::pmod(c_k as i128, (hi - lo + 1) as i128) as i64);
        }
        s
    }

    /// M139 `--reactive`: reactions from their own stream (REACT_SALT), so every other field of
    /// a seed's schedule stays as it was. Every draw is made whether it is used or not.
    ///
    /// - heal (70% of the schedules with a counted pause `P=svc@a+n`): the pause lasts to the end
    ///   of the workload and a reaction `A=<no-progress event>[@a][+ms]:cont-svc` resumes it at
    ///   the first sign of no progress (a client request that failed or whose outcome was not
    ///   known; with the order service itself paused, its client's events only).
    /// - fault (60% of the schedules): `A=<event>[@a][+ms]:<action>`, the event from
    ///   `react_events`, armed at the workload's start or at the start of one of the schedule's
    ///   faults, with an action of three kinds: a power cut (only without `cf=`, with an honest
    ///   disk, which becomes `cut`), a kill or a stop of a service (not the `K=` or `P=` one; with
    ///   `cf=` only the order service, as for `X=`).
    /// - `--kill-now` (Milestones 305 and 309): the kills are `kill-now-<svc>`, and half of the
    ///   fault reactions, drawn from [`NOW_SALT`], kill any service at the event's moment, with
    ///   the `K=` or `P=` of that service left out.
    /// - a power loss of one service (Milestone 360): a quarter of the fault reactions that
    ///   `--kill-now` does not take, drawn from [`POWERLOSS_SALT`], are `powerloss-<svc>` of a
    ///   service with `storage:`, when `faults:` has `powerloss` (not with `cf=`).
    pub fn add_reactive(&self, mut s: S, seed: u64) -> S {
        if !self.react_fault && !self.react_heal {
            return s;
        }
        let mut t = SplitMix::new(seed ^ REACT_SALT);
        let h_on = t.below(100) < 70;
        let h_ev = t.next();
        let h_delay = t.pick(&HEAL_DELAYS);
        let f_on = t.below(100) < 60;
        let f_ev = t.next();
        let f_arm = t.below(2);
        let f_arm_k = t.next();
        let f_delay = t.pick(&REACT_DELAYS);
        let f_kind = t.below(3);
        let f_svc = t.next();
        let f_ms = t.pick(&REACT_STOP_MS);
        // Milestone 305: the last draw, made only with --kill-now, so that every draw before it
        // stays as it was
        let f_now_delay = self.react_kill_now.then(|| t.pick(&REACT_NOW_DELAYS));
        // Milestone 309: whether --kill-now takes this schedule's fault reaction, and which
        // service it kills, from a stream of its own
        let now_take = self.react_kill_now.then(|| {
            let mut n = SplitMix::new(seed ^ NOW_SALT);
            (n.below(100) < NOW_TAKE_PCT, n.next())
        });
        // Milestone 360: whether a power loss of one service takes this schedule's fault
        // reaction, and of which service, from a stream of its own; nothing is drawn without a
        // service that can lose its power
        let pl_svcs: Vec<String> = self
            .space
            .as_ref()
            .filter(|sp| sp.has_fault("powerloss"))
            .map(|sp| sp.storage_svcs.clone())
            .unwrap_or_default();
        let pl_take = (!pl_svcs.is_empty()).then(|| {
            let mut n = SplitMix::new(seed ^ POWERLOSS_SALT);
            (n.below(100) < POWERLOSS_TAKE_PCT, n.next())
        });
        // Milestone 401: whether a graceful stop takes this schedule's fault reaction, of which
        // service and after which delay, from a stream of its own; nothing is drawn without `term`
        let term_take = self
            .space
            .as_ref()
            .filter(|sp| sp.has_fault("term"))
            .map(|_| {
                let mut n = SplitMix::new(seed ^ TERM_SALT ^ REACT_SALT);
                (
                    n.below(100) < TERM_TAKE_PCT,
                    n.next(),
                    n.pick(&REACT_NOW_DELAYS),
                )
            });
        let pick = |l: &[String], r: u64| -> Option<String> {
            (!l.is_empty()).then(|| l[(r % l.len() as u64) as usize].clone())
        };
        if self.react_heal && h_on {
            if let Some(Pause::Plus(svc, a, _)) = s.p.clone() {
                let evs: Vec<String> = if svc == "front" {
                    self.heal_events
                        .iter()
                        .filter(|e| e.starts_with("client."))
                        .cloned()
                        .collect()
                } else {
                    self.heal_events.clone()
                };
                if let Some(ev) = pick(&evs, h_ev) {
                    s.p = Some(Pause::Plus(svc.clone(), a, (self.norders - a).max(1)));
                    s.a.push(Ra {
                        nth: 1,
                        event: ev,
                        at: a,
                        delay: h_delay,
                        action: format!("cont-{svc}"),
                    });
                }
            }
        }
        if self.react_fault && f_on {
            if let Some(ev) = pick(&self.react_events, f_ev) {
                let starts: Vec<i64> = [
                    s.k.as_ref().map(|k| k.1),
                    s.p.as_ref().map(|p| match p {
                        Pause::Plus(_, a, _) | Pause::Timed(_, a, _, _) => *a,
                    }),
                    s.n.as_ref().map(|n| n.1),
                    s.o.as_ref().map(|o| o.1),
                ]
                .into_iter()
                .flatten()
                .filter(|a| *a > 0 && *a < self.norders)
                .collect();
                let at = if f_arm == 1 && !starts.is_empty() {
                    starts[(f_arm_k % starts.len() as u64) as usize]
                } else {
                    0
                };
                let cut_ok = s.cf.is_none() && (s.disk == "none" || s.disk == "cut");
                let svcs: Vec<String> = self
                    .pause_svcs
                    .iter()
                    .filter(|v| {
                        s.k.as_ref().is_none_or(|k| **v != k.0)
                            && s.p.as_ref().is_none_or(|p| p.svc() != v.as_str())
                            && (s.cf.is_none() || *v == "front")
                    })
                    .cloned()
                    .collect();
                // Milestone 305: --kill-now kills at the event's moment
                let kill = if self.react_kill_now {
                    "kill-now"
                } else {
                    "kill"
                };
                // Milestone 309: a taken reaction kills a service drawn from all of them (with
                // `cf=` only the order service, as above). The schedule's `K=` and `P=` on that
                // service are left out, with the heal of that pause, and the reaction stays armed
                // where it was drawn. So a manifest with one service, which the process strategy
                // gives a `K=` or `P=` in most schedules, still gets kills at the event's moment.
                let taken = match now_take {
                    Some((true, r)) => {
                        let all: Vec<String> = self
                            .pause_svcs
                            .iter()
                            .filter(|v| s.cf.is_none() || *v == "front")
                            .cloned()
                            .collect();
                        pick(&all, r)
                    }
                    _ => None,
                };
                if let Some(v) = &taken {
                    let names = |target: &str| target.split(',').any(|x| x == v);
                    if s.k.as_ref().is_some_and(|k| names(&k.0)) {
                        s.k = None;
                    }
                    if s.p.as_ref().is_some_and(|p| names(p.svc())) {
                        s.p = None;
                        let heal = format!("cont-{v}");
                        s.a.retain(|r| r.action != heal);
                    }
                }
                let powerloss = match pl_take {
                    Some((true, r)) if taken.is_none() && s.cf.is_none() => pick(&pl_svcs, r),
                    _ => None,
                };
                // Milestone 401: a graceful stop of any service, with a short delay
                let term = match term_take {
                    Some((true, r, _)) if taken.is_none() && powerloss.is_none() => {
                        pick(&self.pause_svcs, r).filter(|v| v != "-")
                    }
                    _ => None,
                };
                let action = match (f_kind, pick(&svcs, f_svc)) {
                    _ if taken.is_some() => taken.map(|v| format!("kill-now-{v}")),
                    _ if powerloss.is_some() => powerloss.map(|v| format!("powerloss-{v}")),
                    _ if term.is_some() => term.map(|v| format!("term-{v}")),
                    (0, _) if cut_ok => Some("cut".to_string()),
                    (1, Some(v)) => Some(format!("{kill}-{v}")),
                    (2, Some(v)) => Some(format!("stop-{v}-{f_ms}")),
                    (_, Some(v)) => Some(format!("{kill}-{v}")),
                    (_, None) if cut_ok => Some("cut".to_string()),
                    _ => None,
                };
                if let Some(action) = action {
                    if action == "cut" {
                        s.disk = "cut".into();
                    }
                    let delay = match (f_now_delay, term_take) {
                        (Some(d), _) if action.starts_with("kill-now-") => d,
                        (_, Some((_, _, d))) if action.starts_with("term-") => d,
                        _ => f_delay,
                    };
                    s.a.push(Ra {
                        nth: 1,
                        event: ev,
                        at,
                        delay,
                        action,
                    });
                }
            }
        }
        s
    }

    /// `--storage-faults`: a corruption (G=, 50% of the schedules) of a service with `storage:`
    /// and a power loss (L=, 40%) of a service with its own file system, from their own stream
    /// (STORAGE_SALT), so every other field of a seed's schedule stays as it was. Every draw is
    /// made whether it is used or not. A corruption is made while its service is down (70%: it is
    /// killed before step at and started again 1 to 3 steps later) or under the running service;
    /// flips (half of them: 1, 4 or 32 bits), zeroed ranges and truncations, at a drawn seed.
    pub fn add_storage_faults(&self, mut s: S, seed: u64) -> S {
        if !self.storage_faults {
            return s;
        }
        let Some(sp) = &self.space else {
            return s;
        };
        let mut t = SplitMix::new(seed ^ STORAGE_SALT);
        let g_on = t.below(100) < 50;
        let g_svc = t.next();
        let g_at = t.rng(1, (self.norders - 1).max(1));
        let g_down = t.below(100) < 70;
        let g_n = t.rng(1, 3);
        let g_kind = t.below(4);
        let g_flips = t.pick(&G_FLIPS);
        let g_len = t.pick(&G_LENS);
        let g_seed = t.next() & 0xffff_ffff;
        let l_on = t.below(100) < 40;
        let l_svc = t.next();
        let l_at = t.rng(1, (self.norders - 1).max(1));
        let l_n = t.rng(1, 3);
        let pick = |l: &[String], r: u64| -> Option<String> {
            (!l.is_empty()).then(|| l[(r % l.len() as u64) as usize].clone())
        };
        if g_on && sp.storage_fault_allowed("corrupt") {
            if let Some(svc) = pick(&sp.storage_svcs, g_svc) {
                let how = match g_kind {
                    0 | 1 => {
                        if g_flips == 1 {
                            format!("flip,seed={g_seed:x}")
                        } else {
                            format!("flip,n={g_flips},seed={g_seed:x}")
                        }
                    }
                    2 => format!("zero,len={g_len},seed={g_seed:x}"),
                    _ => format!("trunc,seed={g_seed:x}"),
                };
                s.g = Some(crate::sched::Gz {
                    svc,
                    at: g_at,
                    down: g_down.then_some(g_n),
                    how,
                });
            }
        }
        if l_on && sp.storage_fault_allowed("powerloss") {
            if let Some(svc) = pick(&sp.own_fs_svcs, l_svc) {
                s.l = Some((svc, l_at, l_n, false));
            }
        }
        s
    }

    /// `--block-faults` (Milestone 313, docs/design/block-faults.md): in 60% of the schedules one
    /// block fault, from its own stream (BLOCK_SALT), so every other field of a seed's schedule
    /// stays as it was and an exploration without the flag draws exactly as before. Every draw
    /// is made whether it is used or not. The kinds, one each, equally likely:
    ///
    /// - a torn write at the schedule's power cut (`torn=25|50|100`, a prefix or `:any`), only
    ///   when the schedule has `disk=cut` and a power cut; otherwise a misdirected write;
    /// - a misdirected write (`mis=<k>`, the k-th write of the workload, 1 to 200);
    /// - a request that never completes, or completes after 100 ms, 1 s or 5 s with an error
    ///   (`hang=<k>[+<ms>]`, 1 to 200);
    /// - a latent sector error under a file of a service with `storage:` (`G=<svc>@<at>[+1]:bad`
    ///   or `:rot`, 4 KiB at a drawn place), when the schedule has no `G=` yet; otherwise a
    ///   request that never completes.
    pub fn add_block_faults(&self, mut s: S, seed: u64) -> S {
        if !self.block_faults {
            return s;
        }
        let mut t = SplitMix::new(seed ^ BLOCK_SALT);
        let on = t.below(100) < 60;
        let mut kind = t.below(4);
        let torn_pct = t.pick(&[25i64, 50, 100]);
        let torn_any = t.below(2) == 1;
        let mis_k = t.rng(1, 200);
        let hang_k = t.rng(1, 200);
        let hang_ms = t.pick(&[0i64, 0, 100, 1000, 5000]);
        let g_svc = t.next();
        let g_at = t.rng(1, (self.norders - 1).max(1));
        let g_down = t.below(100) < 50;
        let g_rot = t.below(2) == 1;
        let g_seed = t.next() & 0xffff_ffff;
        if !on {
            return s;
        }
        let cut = s.disk == "cut" && (s.c.is_some() || s.a.iter().any(|a| a.kind() == "cut"));
        if kind == 0 && !cut {
            kind = 1;
        }
        let svcs: &[String] = self
            .space
            .as_ref()
            .map(|sp| sp.storage_svcs.as_slice())
            .unwrap_or(&[]);
        if kind == 3 && (svcs.is_empty() || s.g.is_some()) {
            kind = 2;
        }
        match kind {
            0 => s.blk.push(format!(
                "torn={torn_pct}{}",
                if torn_any { ":any" } else { "" }
            )),
            1 => s.blk.push(format!("mis={mis_k}")),
            2 if hang_ms == 0 => s.blk.push(format!("hang={hang_k}")),
            2 => s.blk.push(format!("hang={hang_k}+{hang_ms}")),
            _ => {
                let svc = svcs[(g_svc % svcs.len() as u64) as usize].clone();
                s.g = Some(crate::sched::Gz {
                    svc,
                    at: g_at,
                    down: g_down.then_some(1),
                    how: format!("{},seed={g_seed:x}", if g_rot { "rot" } else { "bad" }),
                });
            }
        }
        s
    }

    /// `--corrupt-several` (Milestone 245, with `--storage-faults`): in half of the schedules
    /// whose `G=` was drawn, the corruption hits several services at once, from its own stream
    /// (CORRUPT_SEVERAL_SALT), so every other field stays as it was and only `G=`'s target
    /// changes. With a group whose every member has `storage:` the target is one of its
    /// selectors (`minority`, `majority`, `all`, with a drawn index), else a list of two
    /// services with `storage:`. Every draw is made whether it is used or not.
    pub fn add_corrupt_several(&self, mut s: S, seed: u64) -> S {
        if !self.corrupt_several {
            return s;
        }
        let Some(sp) = &self.space else {
            return s;
        };
        let mut t = SplitMix::new(seed ^ CORRUPT_SEVERAL_SALT);
        let on = t.below(100) < 50;
        let group = t.next();
        let sel = t.below(3);
        let idx = t.below(4);
        let a = t.next();
        let b = t.next();
        let Some(g) = s.g.as_mut() else {
            return s;
        };
        if !on {
            return s;
        }
        let groups = sp.storage_groups();
        if !groups.is_empty() {
            let gr = groups[(group % groups.len() as u64) as usize];
            let n = gr.members.len();
            let mut w = ["minority", "majority", "all"][sel as usize];
            if w == "minority" && n < 2 {
                w = "majority";
            }
            g.svc = if w != "all" && idx > 0 {
                format!("{}.{w}.{idx}", gr.name)
            } else {
                format!("{}.{w}", gr.name)
            };
        } else if sp.storage_svcs.len() >= 2 {
            let l = &sp.storage_svcs;
            let i = (a % l.len() as u64) as usize;
            let j = (i + 1 + (b % (l.len() as u64 - 1)) as usize) % l.len();
            let (i, j) = (i.min(j), i.max(j));
            g.svc = format!("{},{}", l[i], l[j]);
        }
        s
    }

    /// `--pause-workload` (Milestone 216): in 50% of the schedules a pause of the workload's own
    /// process tree, `P=workload@<at>~<off>:<dur>`, from its own stream (WP_SALT), so every other
    /// field of a seed's schedule stays as it was; every draw is made whether it is used or not.
    /// The step is any of the workload's. The start is drawn in `0..=pause_max`, for half of the
    /// pauses evenly and for the other half on a log scale (a decade up to `pause_max`, then a
    /// number in it): a race's window can be in the first milliseconds of a step or anywhere in
    /// it, and its place is not known (etcd's test: 0 to 7 ms on the Mac, 151 to 163 ms on hvx).
    /// The length is one of WP_DURS. A drawn pause takes the place of the schedule's own `P=`
    /// (a schedule holds one). With `--pause-thread` (Milestone 226) the target is one of
    /// `pause_targets`, drawn last.
    pub fn add_workload_pauses(&self, mut s: S, seed: u64) -> S {
        if !self.workload_pauses {
            return s;
        }
        let mut t = SplitMix::new(seed ^ WP_SALT);
        let on = t.below(100) < 50;
        let at = t.rng(0, (self.norders - 1).max(0));
        // Milestone 226: the starts lie in pause_min..=pause_max; the draws are made over the
        // span, so a pause_min of 0 (the default) keeps Milestone 216's schedules
        let span = (self.pause_max - self.pause_min).max(0);
        let mut decades = 0;
        let mut top = 1i64;
        while top < span.max(1) {
            top = top.saturating_mul(10);
            decades += 1;
        }
        let d = t.rng(0, decades);
        let hi = (10i64.pow(d as u32) - 1).min(span);
        let log_off = t.rng(0, hi);
        let even = t.below(2) == 0;
        let even_off = t.rng(0, span);
        let off = self.pause_min + if even { even_off } else { log_off };
        let dur = if self.pause_lengths.is_empty() {
            t.pick(&WP_DURS)
        } else {
            t.pick(&self.pause_lengths)
        };
        // Milestone 226: the target, after every earlier draw, so `--pause-workload` alone keeps
        // its schedules
        let target = if self.pause_targets.is_empty() {
            crate::space::WORKLOAD.to_string()
        } else {
            t.pick(&self.pause_targets)
        };
        if on {
            s.p = Some(Pause::Timed(target, at, off, dur));
        }
        s
    }

    /// `--upgrades` (Milestone 238): for a manifest with `services[].versions`, in 60% of the
    /// schedules an upgrade, from its own stream (UPGRADE_SALT), so every other field of a
    /// seed's schedule stays as it was; every draw is made whether it is used or not. Half of
    /// the upgrades are rolling upgrades of a group whose members all have versions
    /// (`U=<group>.all@<at>[/<gap>]:<version>`, the members 0 to 3 steps apart), the others an
    /// upgrade of one service with versions; the version is one of the service's other
    /// versions (for a group, one of the first member's that every member has), and a quarter of
    /// the upgrades roll back 1 to 4 steps later (`+<back>`). Every switch falls on a step of the
    /// workload. A drawn upgrade is added to the schedule's other faults. Milestone 392: for a
    /// manifest with `browser:`, half of the upgrades come while their step's walk runs, 3 to 12 s
    /// into the step (`~<off>`), so the pages the old version served talk to the new one;
    /// those draws come after every earlier draw of the stream, so another manifest's upgrades
    /// stay as they were.
    pub fn add_upgrades(&self, mut s: S, seed: u64) -> S {
        if !self.upgrades {
            return s;
        }
        let Some(sp) = &self.space else {
            return s;
        };
        if sp.versions.is_empty() {
            return s;
        }
        let mut t = SplitMix::new(seed ^ UPGRADE_SALT);
        let on = t.below(100) < 60;
        let rolling = t.below(2) == 0;
        let which = t.next();
        let pick_v = t.next();
        let gap = t.rng(0, 3);
        let back = if t.below(4) == 0 { t.rng(1, 4) } else { 0 };
        let at_r = t.next();
        let timed = t.below(2) == 0;
        let off = UPGRADE_OFFSETS_MS[(t.next() % UPGRADE_OFFSETS_MS.len() as u64) as usize];
        let web = !hydo_manifest::browser::services(&sp.m).is_empty();
        let with = |n: &str| sp.versions.iter().find(|v| v.0 == n);
        // groups whose members all have versions, with the versions every member has
        let groups: Vec<(String, usize, Vec<String>)> = sp
            .groups
            .iter()
            .filter_map(|g| {
                let first = with(g.members.first()?)?;
                let common: Vec<String> = first
                    .2
                    .iter()
                    .filter(|v| {
                        g.members
                            .iter()
                            .all(|m| with(m).is_some_and(|x| x.1 == **v || x.2.contains(v)))
                    })
                    .cloned()
                    .collect();
                (!common.is_empty()).then(|| (g.name.clone(), g.members.len(), common))
            })
            .collect();
        let (target, n, versions) = if rolling && !groups.is_empty() {
            let g = &groups[(which % groups.len() as u64) as usize];
            (format!("{}.all", g.0), g.1, g.2.clone())
        } else {
            let v = &sp.versions[(which % sp.versions.len() as u64) as usize];
            (v.0.clone(), 1, v.2.clone())
        };
        let version = &versions[(pick_v % versions.len() as u64) as usize];
        let gap = if n > 1 { gap } else { 0 };
        let span = (n as i64 - 1) * gap + back;
        let last = (self.norders - 1).max(0);
        if span > last {
            return s;
        }
        let at = (at_r % (last - span + 1) as u64) as i64;
        let mut u = format!("{target}@{at}");
        if web && timed {
            u.push_str(&format!("~{off}"));
        }
        if gap > 0 {
            u.push_str(&format!("/{gap}"));
        }
        if back > 0 {
            u.push_str(&format!("+{back}"));
        }
        u.push_str(&format!(":{version}"));
        if on {
            s.u.push(u);
        }
        s
    }

    /// `--service-clocks` (Milestone 375, `docs/design/service-clocks.md`): for a manifest whose
    /// `faults:` allows `clock` and that has services with `clock: own`, a step or a drift of one
    /// such service's own clock, from its own stream (SERVICE_CLOCK_SALT), so every other field
    /// of a seed's schedule stays as it was; every draw is made whether it is used or not. One
    /// clock fault in two is a service's own: a schedule with a step of the guest's clock (`T=`)
    /// gives it up in half of the schedules for one service's change before the same step, and
    /// a schedule without one gets a service's change in 60 % of them. The change is one of
    /// [`SERVICE_CLOCK_CHANGES`], before a step of the workload. With two or more such services,
    /// a quarter of the changes put two of them apart: a second service gets the opposite
    /// change before the same step.
    pub fn add_service_clocks(&self, mut s: S, seed: u64) -> S {
        if !self.service_clocks {
            return s;
        }
        let Some(sp) = &self.space else {
            return s;
        };
        if sp.clock_svcs.is_empty() || !sp.has_fault("clock") {
            return s;
        }
        let mut t = SplitMix::new(seed ^ SERVICE_CLOCK_SALT);
        let on = t.below(100) < 60;
        let instead = t.below(2) == 0;
        let which = t.next();
        let which2 = t.next();
        let change = SERVICE_CLOCK_CHANGES[t.below(SERVICE_CLOCK_CHANGES.len() as i64) as usize];
        let pair = t.below(4) == 0;
        let at_r = t.next();
        let n = sp.clock_svcs.len() as u64;
        let at = match (s.t, instead) {
            (Some((at, _)), true) => {
                s.t = None;
                s.tp = None;
                at
            }
            (Some(_), false) => return s,
            (None, _) if on => (at_r % self.norders.max(1) as u64) as i64,
            (None, _) => return s,
        };
        let first = (which % n) as usize;
        s.ts.push((sp.clock_svcs[first].clone(), at, change));
        if pair && n >= 2 {
            // another service, the opposite way
            let second = (first + 1 + (which2 % (n - 1)) as usize) % n as usize;
            let opposite = match change {
                ServiceClockChange::Step(ms) => ServiceClockChange::Step(-ms),
                ServiceClockChange::Drift(p) => ServiceClockChange::Drift(-p),
            };
            s.ts.push((sp.clock_svcs[second].clone(), at, opposite));
        }
        s
    }

    /// `--answer-faults` (Milestone 393): from their own stream (ANSWER_SALT), so every other
    /// field of a seed's schedule stays as it was; every draw is made whether it is used or not.
    /// In 80 % of the schedules an `order=<k>` rule on one of the GET routes of the fakes and
    /// HTTP proxies (any route when none is a GET): the answers of k of its requests come in
    /// another order, as a search box's answers come on a real network. In 40 % a `twice` rule on
    /// one of the other routes (the writes): the request reaches the service twice, as a double
    /// submit sends it. Each window starts at a drawn step and lasts one step or to the end.
    pub fn add_answer_faults(&self, mut s: S, seed: u64) -> S {
        if !self.answer_faults || self.pf_targets.is_empty() {
            return s;
        }
        let Some(sp) = &self.space else {
            return s;
        };
        let routes = crate::space::answer_routes(&sp.m);
        let n_ = self.norders.max(1);
        let mut t = SplitMix::new(seed ^ ANSWER_SALT);
        let o_on = t.below(100) < 80;
        let o_which = t.next();
        let o_at = t.below(n_);
        let o_long = t.below(2) == 0;
        let o_k = t.pick(&ORDER_KS);
        let o_wait = t.pick(&ORDER_WAITS);
        let w_on = t.below(100) < 40;
        let w_which = t.next();
        let w_at = t.below(n_);
        let w_long = t.below(2) == 0;
        let reads: Vec<&String> = routes
            .iter()
            .filter(|(_, m)| m == "GET")
            .map(|(r, _)| r)
            .collect();
        let writes: Vec<&String> = routes
            .iter()
            .filter(|(_, m)| m != "GET")
            .map(|(r, _)| r)
            .collect();
        let all: Vec<&String> = routes.iter().map(|(r, _)| r).collect();
        let win = |at: i64, long: bool| (at, if long { n_ } else { (at + 1).min(n_) });
        let reads = if reads.is_empty() { &all } else { &reads };
        if o_on && !reads.is_empty() {
            let (a, b) = win(o_at, o_long);
            let mut rules = vec![("order".to_string(), RV::Int(o_k))];
            if let Some(w) = o_wait {
                rules.push(("wait".to_string(), RV::Int(w)));
            }
            s.h.push(H {
                target: reads[(o_which % reads.len() as u64) as usize].clone(),
                a,
                b,
                rules,
            });
        }
        if w_on && !writes.is_empty() {
            let (a, b) = win(w_at, w_long);
            s.h.push(H {
                target: writes[(w_which % writes.len() as u64) as usize].clone(),
                a,
                b,
                rules: vec![("twice".to_string(), RV::None)],
            });
        }
        s
    }

    /// `--link-cuts` (Milestone 393): for a manifest with `browser:` and `network: bridge` whose
    /// `faults:` allows `network`, a cut of the browser's link to the bridge in 60 % of the
    /// schedules, from its own stream (LINK_CUT_SALT): before a drawn step, after one of
    /// [`CUT_OFFS`] ms, for one of [`CUT_DURS`] ms. The page is offline for that time, and its
    /// requests fail or wait until the link is back.
    pub fn add_link_cuts(&self, mut s: S, seed: u64) -> S {
        if !self.link_cuts {
            return s;
        }
        let Some(sp) = &self.space else {
            return s;
        };
        let Some(svc) = crate::space::link_cut_target(sp) else {
            return s;
        };
        let mut t = SplitMix::new(seed ^ LINK_CUT_SALT);
        let on = t.below(100) < 60;
        let at = t.below(self.norders.max(1));
        let off = t.pick(&CUT_OFFS);
        let dur = t.pick(&CUT_DURS);
        if on {
            s.lc = Some((svc, at, off, dur));
        }
        s
    }

    /// `--cluster-faults` (M195): for a manifest with `groups:`, from their own stream
    /// (CLUSTER_SALT), so every other field of a seed's schedule stays as it was, and every draw
    /// is made whether it is used or not: a kill of a group's members (50% of the schedules; the
    /// selector one, minority, majority, all or primary, with a drawn subset), a pause of them
    /// (30%), and a partition of a group whose members have `addr:` (50%: halves, isolate, ring,
    /// bridge or primary; all packets lost or delayed by 500 ms). A drawn kill, pause or partition
    /// takes the place of the schedule's own K=, P= or N= (and a partition of its O=, which would
    /// need the same devices).
    pub fn add_cluster_faults(&self, mut s: S, seed: u64) -> S {
        if !self.cluster_faults {
            return s;
        }
        let Some(sp) = &self.space else {
            return s;
        };
        if sp.groups.is_empty() {
            return s;
        }
        let n_ = self.norders;
        let mut t = SplitMix::new(seed ^ CLUSTER_SALT);
        let k_on = t.below(100) < 50;
        let k_group = t.next();
        let k_sel = t.below(5);
        let k_idx = t.below(8);
        let k_at = t.rng(0, (n_ - 4).max(0));
        let k_down = t.rng(1, 4.min(n_ - k_at).max(1));
        let p_on = t.below(100) < 30;
        let p_group = t.next();
        let p_sel = t.below(5);
        let p_idx = t.below(8);
        let p_at = t.rng(0, (n_ - 2).max(0));
        let p_n = t.rng(1, 3);
        let n_on = t.below(100) < 50;
        let n_group = t.next();
        let n_shape = t.below(5);
        let n_idx = t.below(8);
        let n_a = t.rng(0, (n_ - 2).max(0));
        let n_b = t.rng(n_a + 1, n_.min(n_a + 10).max(n_a + 1));
        let n_loss = t.below(2) == 0;
        let groups = &sp.groups;
        let pick = |r: u64| &groups[(r % groups.len() as u64) as usize];
        let sel = |g: &crate::space::SpaceGroup, i: i64, idx: i64| -> Option<String> {
            let n = g.members.len();
            let mut w = CLUSTER_SELECTORS[i as usize];
            if w == "primary" && !g.primary {
                w = "majority";
            }
            if w == "minority" && n < 2 {
                w = "one";
            }
            let indexed = matches!(w, "one" | "minority" | "majority");
            Some(if indexed && idx > 0 {
                format!("{}.{w}.{idx}", g.name)
            } else {
                format!("{}.{w}", g.name)
            })
        };
        if k_on && sp.has_fault("kill") {
            if let Some(tg) = sel(pick(k_group), k_sel, k_idx) {
                s.k = Some((tg, k_at, k_down));
            }
        }
        if p_on && sp.has_fault("pause") {
            if let Some(tg) = sel(pick(p_group), p_sel, p_idx) {
                s.p = Some(Pause::Plus(tg, p_at, p_n));
            }
        }
        let g = pick(n_group);
        if n_on && sp.has_fault("network") && g.linked && g.members.len() >= 2 {
            let n = g.members.len();
            let mut w = CLUSTER_SHAPES[n_shape as usize];
            if w == "primary" && !g.primary {
                w = "isolate";
            }
            if (w == "ring" || w == "bridge") && n < 3 {
                w = "halves";
            }
            let indexed = matches!(w, "halves" | "isolate" | "bridge");
            let target = if indexed && n_idx > 0 {
                format!("{}.{w}.{n_idx}", g.name)
            } else {
                format!("{}.{w}", g.name)
            };
            let kinds = if n_loss {
                one("loss", 100)
            } else {
                one("delay", 500)
            };
            s.n = Some((target, n_a, n_b, kinds));
            s.o = None;
        }
        s
    }

    /// Milestone 401: graceful stops. For a manifest whose `faults:` has `term`, a share of the
    /// schedules' `K=` ([`TERM_K_PCT`]) stop gracefully (`K=...:term`), from a stream of their own
    /// ([`TERM_SALT`]); a manifest without `term` draws nothing from it. (The reactions'
    /// `term-<svc>` are drawn in [`Ex::add_reactive`].)
    pub fn add_term(&self, mut s: S, seed: u64) -> S {
        if !self.space.as_ref().is_some_and(|sp| sp.has_fault("term")) {
            return s;
        }
        let mut t = SplitMix::new(seed ^ TERM_SALT);
        let on = t.below(100) < TERM_K_PCT;
        if on && s.k.is_some() {
            s.kt = true;
        }
        s
    }

    /// Milestone 401: changes of a cluster's members, with `--cluster-faults`, for a group whose
    /// manifest names its `remove:` command: `J=<member or selector>@<at>[+<back>]`, from a stream
    /// of its own ([`MEMBER_SALT`]), so every other field of a seed's schedule stays as it was.
    /// Half of the removals aim at a member of the group that the schedule has down then (a
    /// `K=` or `L=` of one member, or a reaction's kill, graceful stop or power loss of it), at
    /// one of the last five steps before it comes back: an operator removes the node that
    /// failed, and the node's machine comes back soon after. The others take a selector at a
    /// drawn step. With the group's `add:`, half of them add the member again 1 to 4 steps later.
    pub fn add_members(&self, mut s: S, seed: u64) -> S {
        if !self.cluster_faults {
            return s;
        }
        let Some(sp) = &self.space else {
            return s;
        };
        let groups: Vec<&crate::space::SpaceGroup> =
            sp.groups.iter().filter(|g| g.remove).collect();
        if groups.is_empty() {
            return s;
        }
        let n_ = self.norders;
        let mut t = SplitMix::new(seed ^ MEMBER_SALT);
        let on = t.below(100) < MEMBER_PCT;
        let aim = t.below(2) == 0;
        let g_r = t.next();
        let sel = t.below(3);
        let idx = t.below(8);
        let at = t.rng(0, (n_ - 4).max(0));
        let in_down = t.next();
        let back_on = t.below(2) == 0;
        let back = t.rng(1, 4);
        if !on || self.no_faults {
            return s;
        }
        let g = groups[(g_r % groups.len() as u64) as usize];
        let member = |v: &str| g.members.iter().any(|m| m == v);
        // a member that the schedule has down: (member, first step it is down, last step)
        let mut down: Vec<(String, i64, i64)> = Vec::new();
        let react_after = 1;
        if let Some((v, a, d)) = &s.k {
            if member(v) {
                down.push((v.clone(), *a, a + (d - 1).max(0)));
            }
        }
        if let Some((v, a, d, _)) = &s.l {
            if member(v) {
                down.push((v.clone(), *a, a + (d - 1).max(0)));
            }
        }
        for r in &s.a {
            let v = r.svc().unwrap_or("");
            if matches!(r.kind(), "kill" | "powerloss" | "term") && member(v) {
                // down from its event on (at or after its arming step) until the heal
                down.push((v.to_string(), r.at + react_after, n_ - 1));
            }
        }
        down.retain(|(_, a, b)| *a <= *b && *a < n_);
        let (target, jat) = if aim && !down.is_empty() {
            // one of the last five steps it is down
            let (v, a, b) = down[(in_down % down.len() as u64) as usize].clone();
            (v, (b - (in_down / 7 % 5) as i64).max(a))
        } else {
            let w = ["one", "one", "primary"][sel as usize];
            let w = if w == "primary" && !g.primary {
                "one"
            } else {
                w
            };
            let t = if w == "one" && idx > 0 {
                format!("{}.one.{idx}", g.name)
            } else {
                format!("{}.{w}", g.name)
            };
            (t, at)
        };
        let back = (g.add && back_on && jat + back < n_).then_some(back);
        s.j = Some((target, jat, back));
        s
    }

    /// Simpler targets for a list or a group's selector (M195): a selector shrinks towards one
    /// member (`<g>.majority` -> `<g>.one`, `<g>.one.<i>` -> that member), a list loses a member
    /// (two left: each alone), a partition shape becomes the isolation of one member.
    pub fn shrink_target(&self, t: &str, net: bool) -> Vec<String> {
        let mut out = Vec::new();
        if crate::space::is_workload(t) {
            // the workload, or threads of it (Milestone 226): no smaller target
            return out;
        }
        if net {
            if let Some((g, shape)) = t.split_once('.') {
                if !shape.starts_with("isolate") {
                    out.push(format!("{g}.isolate"));
                }
            }
            return out;
        }
        if let Some((g, sel)) = t.split_once('.') {
            let (word, idx) = match sel.split_once('.') {
                Some((w, i)) => (w, i.parse::<u64>().unwrap_or(0)),
                None => (sel, 0),
            };
            if word == "one" {
                let members = self
                    .space
                    .as_ref()
                    .and_then(|sp| sp.groups.iter().find(|x| x.name == g))
                    .map(|x| x.members.clone())
                    .unwrap_or_default();
                if !members.is_empty() {
                    out.push(members[(idx % members.len() as u64) as usize].clone());
                }
            } else {
                out.push(format!("{g}.one"));
            }
            return out;
        }
        if t.contains(',') {
            let l: Vec<&str> = t.split(',').collect();
            for i in 0..l.len() {
                let mut r = l.clone();
                r.remove(i);
                out.push(r.join(","));
            }
        }
        out
    }

    /// The composition explore.py main() applies to a generated schedule.
    pub fn compose_seed(&self, strategy: &str, seed: u64, durable_only: bool) -> S {
        // Milestone 345: an aimed exploration's seed is a cell of its grid
        if let Some(aim) = &self.aim {
            return aim.schedule(self, seed);
        }
        // Milestone 565 (tentative number): a seed of races among the seeds of `random`
        let strategy = if self.race_seed(strategy, seed) {
            "races"
        } else {
            strategy
        };
        let mut s = self.generator(strategy, seed);
        if durable_only {
            s = self.durable_only(s);
        }
        if strategy != "swarm-pos" && strategy != "process" && strategy != "races" {
            s = self.add_new_faults(s, seed, strategy == "swarm");
        }
        s = self.add_more_faults(s, seed, strategy);
        s = self.add_reactive(s, seed);
        s = self.add_setup_faults(s, seed);
        s = self.add_walk_faults(s, seed);
        s = self.add_storage_faults(s, seed);
        s = self.add_corrupt_several(s, seed);
        s = self.add_block_faults(s, seed);
        s = self.add_cluster_faults(s, seed);
        s = self.add_members(s, seed);
        s = self.add_term(s, seed);
        s = self.add_workload_pauses(s, seed);
        s = self.add_freeze_call(s, seed);
        s = self.add_protocol_faults(s, seed);
        s = self.add_protocol_cover(s, seed);
        s = self.add_grpc_faults(s, seed);
        s = self.add_upgrades(s, seed);
        s = self.add_service_clocks(s, seed);
        s = self.add_answer_faults(s, seed);
        s = self.add_link_cuts(s, seed);
        let mut s = self.add_point_streams(s, seed);
        // Milestone 559 (tentative number): the races' composition, from its own stream
        if strategy == "races" && self.compose && self.space_composed() {
            let meta = self
                .space
                .as_ref()
                .and_then(|sp| sp.compose.as_ref())
                .expect("a composed plan");
            let mut r = SplitMix::new(seed ^ RACE_W_SALT);
            s.w = Some(compose::race_draw(&mut || r.next(), meta));
        }
        if self.no_faults {
            // `--no-faults` (Milestone 306): the seed's workload alone
            let mut c = S::new("none", s.dseed);
            c.w = s.w;
            c.i = s.i;
            return c;
        }
        s
    }

    /// The streams every sweep point and generated schedule gets (explore.py main()).
    pub fn add_point_streams(&self, s: S, seed: u64) -> S {
        let s = self.add_timing(s, seed);
        let s = self.add_concurrency(s, seed);
        let s = self.add_preempt(s, seed);
        let s = self.add_buggify(s, seed);
        let s = self.add_turns(s, seed);
        let s = self.add_walk(s, seed);
        self.add_compose(s, seed)
    }

    /// Whether the manifest's workload is a walk through its pages (`browser.explore`).
    pub fn walks(&self) -> bool {
        self.space
            .as_ref()
            .is_some_and(|sp| hydo_manifest::browser::walks(&sp.m))
    }

    /// The manifest's actions per step of a walk.
    fn walk_actions(&self) -> u64 {
        self.space
            .as_ref()
            .and_then(|sp| sp.m.get(hydo_manifest::browser::META))
            .and_then(|b| b.get("explore"))
            .and_then(|e| e.get("actions"))
            .and_then(|a| a.as_u64())
            .unwrap_or(10)
    }

    /// Milestone 390: a fault inside a step of a walk. A walk's step is one workload step, so the
    /// other faults start only between two parts of the walk, and a write that the server
    /// refuses in the middle of a step (Memos's finding 2) needed a directed `X=`. For a manifest
    /// whose workload walks, 40 % of the schedules, from a stream of their own
    /// ([`WALK_FAULT_SALT`]), get a reaction to the walk's own records: `A=walk.action#<k>@<step>
    /// [+<ms>]:<action>` at the k-th action of a step (three in four), or `A=walk.write_acked@
    /// <step>[+<ms>]:<action>` after the first write that the server answered in it. The action is
    /// a kill or a pause of a service, or a power cut, as `faults:` allows. A schedule that has a
    /// reaction already, a cut at a flush (`cf=`), or `--no-faults`, keeps what it has. Every draw is made
    /// whether it is used or not, so every other field of a seed's schedule stays as it was.
    pub fn add_walk_faults(&self, mut s: S, seed: u64) -> S {
        if !self.walks() {
            return s;
        }
        let mut t = SplitMix::new(seed ^ WALK_FAULT_SALT);
        let on = t.below(100) < WALK_FAULT_PCT;
        let write = t.below(4) == 0;
        let at = t.below(self.norders.max(1));
        let nth = 1 + t.below(self.walk_actions().max(1) as i64);
        let delay = if write {
            t.pick(&WALK_WRITE_DELAYS)
        } else {
            t.pick(&WALK_ACTION_DELAYS)
        };
        let kind = t.below(3);
        let svc = t.next();
        let stop_ms = t.pick(&REACT_STOP_MS);
        if !on || self.no_faults || !s.a.is_empty() || s.cf.is_some() || self.pause_svcs.is_empty()
        {
            return s;
        }
        let allowed = |k: &str| self.space.as_ref().is_none_or(|sp| sp.has_fault(k));
        let v = self.pause_svcs[(svc % self.pause_svcs.len() as u64) as usize].clone();
        let cut_ok = allowed("cut") && (s.disk == "none" || s.disk == "cut");
        // the kinds that the manifest allows, the drawn one first
        let mut choice = None;
        for i in 0..3 {
            choice = match (kind + i) % 3 {
                0 if allowed("kill") && v != "-" => Some(format!("kill-{v}")),
                1 if allowed("pause") && v != "-" => Some(format!("stop-{v}-{stop_ms}")),
                2 if cut_ok => Some("cut".to_string()),
                _ => None,
            };
            if choice.is_some() {
                break;
            }
        }
        let Some(action) = choice else {
            return s;
        };
        if action == "cut" {
            s.disk = "cut".into();
        }
        s.a.push(Ra {
            nth: if write { 1 } else { nth },
            event: if write {
                "walk.write_acked".into()
            } else {
                "walk.action".into()
            },
            at,
            delay,
            action,
        });
        s
    }

    /// The writes a walk's setup steps can make: its steps that click or press a key (an upper
    /// bound; a click that only opens a page writes nothing). The steps are in the walk's
    /// configuration, the browser service's `HYDO_WEB_WALK`.
    fn setup_writes(&self) -> i64 {
        let Some(sp) = &self.space else {
            return 0;
        };
        let names = hydo_manifest::browser::services(&sp.m);
        let walk =
            sp.m.get("services")
                .and_then(|v| v.as_array())
                .into_iter()
                .flatten()
                .filter(|v| {
                    v.get("name")
                        .and_then(|n| n.as_str())
                        .is_some_and(|n| names.iter().any(|x| x == n))
                })
                .find_map(|v| {
                    v.get("env")?
                        .get("HYDO_WEB_WALK")?
                        .as_str()
                        .map(str::to_string)
                });
        let Some(cfg) = walk.and_then(|w| serde_json::from_str::<serde_json::Value>(&w).ok())
        else {
            return 0;
        };
        cfg.get("setup")
            .and_then(|s| s.as_array())
            .map(|l| {
                l.iter()
                    .filter(|x| x.get("click").is_some() || x.get("press").is_some())
                    .count() as i64
            })
            .unwrap_or(0)
    }

    /// Milestone 401: `--setup-faults`. A walk's setup steps (an account, a repository, the data
    /// the walk works on) run once, at the start of the first step, and the faults between steps
    /// come after them, so a power cut right after one of their writes (Gitea's new repository,
    /// whose branch a cut half a minute later breaks) needed a written schedule. In
    /// [`SETUP_FAULT_PCT`] percent of a walking image's schedules, from a stream of their own
    /// ([`SETUP_FAULT_SALT`]), a reaction acts after the k-th write that the server answered
    /// during the setup, k from 1 to the setup's clicks and key presses: a power cut (two in
    /// three, as `faults:` allows) or a kill of a service. A schedule that has a reaction
    /// already, a cut at a flush (`cf=`), or `--no-faults`, keeps what it has.
    pub fn add_setup_faults(&self, mut s: S, seed: u64) -> S {
        if !self.setup_faults || !self.walks() {
            return s;
        }
        let n = self.setup_writes();
        if n == 0 {
            return s;
        }
        let mut t = SplitMix::new(seed ^ SETUP_FAULT_SALT);
        let on = t.below(100) < SETUP_FAULT_PCT;
        let nth = 1 + t.below(n);
        let delay = t.pick(&SETUP_FAULT_DELAYS);
        let kill = t.below(3) == 0;
        let svc = t.next();
        if !on || self.no_faults || !s.a.is_empty() || s.cf.is_some() {
            return s;
        }
        let allowed = |k: &str| self.space.as_ref().is_none_or(|sp| sp.has_fault(k));
        let cut_ok = allowed("cut") && (s.disk == "none" || s.disk == "cut");
        let svcs: Vec<&String> = self.pause_svcs.iter().filter(|v| *v != "-").collect();
        let action = if (kill || !cut_ok) && allowed("kill") && !svcs.is_empty() {
            format!("kill-{}", svcs[(svc % svcs.len() as u64) as usize])
        } else if cut_ok {
            "cut".to_string()
        } else {
            return s;
        };
        if action == "cut" {
            s.disk = "cut".into();
        }
        s.a.push(Ra {
            nth,
            event: "walk.setup_acked".into(),
            at: 0,
            delay,
            action,
        });
        s
    }

    /// Milestone 258: for a manifest whose workload walks through its pages, every schedule
    /// gets a walk of its own (I=<seed>), from its own stream (WALK_SALT), so every other field
    /// of a seed's schedule stays as it was. A manifest without `browser.explore` draws nothing.
    pub fn add_walk(&self, mut s: S, seed: u64) -> S {
        if self.walks() {
            s.i = Some(format!("{:x}", SplitMix::new(seed ^ WALK_SALT).next()));
        }
        s
    }

    pub fn durable_only(&self, mut s: S) -> S {
        if s.disk_is("lying") {
            s.disk = "cut".into();
        } else if s.disk_is("ioerr") {
            s.disk = "none".into();
        }
        for k in self.knob_tokens.clone() {
            s.pop_knob(&k);
        }
        s
    }

    // ------------------------------------------------------------ engines
    /// The engine's default turn length: branches on hvx, exits on KVM.
    pub fn q_default(&self) -> i64 {
        if self.turns_in_exits {
            KVM_Q_DEFAULT
        } else {
            Q_DEFAULT
        }
    }

    /// hvm_backend.hvm_supported: the part of a schedule the Mac engine can run (`render` has
    /// dropped `cf=` before, which hvmx cannot apply either).
    pub fn hvm_supported(&self, s: &S) -> S {
        let mut s = s.clone();
        if !self.hvm_disk {
            s.disk = "none".into();
            s.c = None;
        }
        if !self.hvm_tc {
            s.n = None;
            s.o = None;
        }
        s.rb = None;
        s.pp = None;
        s.xt = None;
        if !self.turns_in_exits {
            s.q = None;
        }
        s.qb = None;
        if let Some(Tj::Seed { max, .. }) = &mut s.tj {
            if *max > HVM_TJ_MAX {
                *max = HVM_TJ_MAX;
            }
        }
        s
    }

    // ------------------------------------------------------------ printing and parsing
    pub fn render(&self, s: &S) -> String {
        let mut s = match &self.space {
            Some(sp) => sp.restrict(s),
            None => s.clone(),
        };
        if self.backend == Backend::Hvm {
            // hvmx cannot apply cf= (a power cut at the k-th FLUSH): a schedule for it never
            // carries one (explore.py kept it, so Mac reports claimed cuts that never happened)
            s.cf = None;
        }
        if s.cf.is_some() && (s.disk != "cut" || s.c.is_some()) {
            if s.disk != "cut" {
                s.cf = None;
            } else {
                s.c = None;
            }
        }
        if self.backend == Backend::Hvm {
            s = self.hvm_supported(&s);
        }
        // Milestone 313: a torn write needs the cut disk (a shrink candidate may drop it)
        if s.disk != "cut" {
            s.blk.retain(|b| !b.starts_with("torn="));
        }
        let mut g = vec!["run".to_string()];
        if let Some((svc, at, down)) = &s.k {
            g.push(format!(
                "K={svc}@{at}+{down}{}",
                if s.kt { ":term" } else { "" }
            ));
        }
        if let Some((svc, a, b, kinds)) = &s.n {
            g.push(format!("N={svc}@{a}-{b}:{}", netem_args(kinds)));
        }
        if let Some(c) = s.c {
            g.push(format!("C={c}"));
        }
        if let Some(v) = s.knob("M") {
            g.push(format!("M={v}"));
        }
        if let Some(v) = s.knob("R") {
            g.push(format!("R={v}"));
        }
        for k in &self.knob_tokens {
            if k != "M" && k != "R" {
                if let Some(v) = s.knob(k) {
                    g.push(format!("{k}={v}"));
                }
            }
        }
        match &s.p {
            Some(Pause::Plus(svc, at, n)) => g.push(format!("P={svc}@{at}+{n}")),
            Some(Pause::Timed(svc, at, off, dur)) => g.push(format!("P={svc}@{at}~{off}:{dur}")),
            None => {}
        }
        if let Some((at, d)) = s.t {
            match &s.tp {
                Some(tp) => g.push(format!("T={at}:{tp}")),
                None => g.push(format!("T={at}:{d}")),
            }
        }
        // Milestone 375: one service's own clock (nothing without --service-clocks)
        for (svc, at, ch) in &s.ts {
            g.push(crate::sched::render_ts(svc, *at, ch));
        }
        if let Some((svc, a, b, d, kinds)) = &s.o {
            g.push(format!("O={svc}@{a}-{b}:{d}:{}", netem_args(kinds)));
        }
        if let Some((n, dup)) = s.cq {
            g.push(format!("Q={n}{}", if dup { "d" } else { "" }));
        }
        if let Some((svc, at, off)) = &s.x {
            g.push(format!("X={svc}@{at}~{off}"));
        }
        // Milestone 393: a timed cut of the browser's link (nothing without --link-cuts)
        if let Some((svc, at, off, dur)) = &s.lc {
            g.push(format!("N={svc}@{at}~{off}:{dur}"));
        }
        if let Some(b) = &s.b {
            g.push(format!("B={b}"));
        }
        if let Some(f) = &s.f {
            g.push(render_fc(f));
        }
        for h in &s.h {
            g.push(render_h(h));
        }
        if let Some(w) = &s.w {
            g.push(format!("W={w}"));
        }
        for a in &s.a {
            g.push(render_a(a));
        }
        if let Some(z) = &s.g {
            g.push(crate::sched::render_g(z));
        }
        if let Some((svc, at, down, strict)) = &s.l {
            g.push(format!(
                "L={svc}@{at}+{down}{}",
                if *strict { ":strict" } else { "" }
            ));
        }
        // Milestone 401: a change of a cluster's members (nothing without remove: in a group)
        if let Some((tg, at, back)) = &s.j {
            match back {
                Some(b) => g.push(format!("J={tg}@{at}+{b}")),
                None => g.push(format!("J={tg}@{at}")),
            }
        }
        for u in &s.u {
            g.push(format!("U={u}"));
        }
        if let Some(i) = &s.i {
            g.push(format!("I={i}"));
        }
        format!(
            "disk={} dseed={:x}{}{}{}{} | {}",
            s.disk,
            crate::sched::dseed_shown(&s),
            s.tj.as_ref().map(render_tj).unwrap_or_default(),
            render_preempt(&s)
                + &s.cf.map(|c| format!(" cf={c}")).unwrap_or_default()
                + &render_turns(&s),
            s.rb.map(|r| format!(" rb={r}")).unwrap_or_default(),
            // Milestone 313: the block faults (nothing without --block-faults)
            s.blk.iter().map(|b| format!(" {b}")).collect::<String>(),
            g.join(" ")
        )
    }

    /// explore.py `parse(text)`. Err: the text explore.py would stop on with an exception.
    pub fn parse(&self, text: &str) -> Result<S, String> {
        static R: [OnceLock<Regex>; 16] = [const { OnceLock::new() }; 16];
        let (host, guest) = text
            .split_once('|')
            .ok_or_else(|| format!("a schedule needs a '|': {text}"))?;
        let disk = re(&R[0], r"disk=(\S+)").captures(host).ok_or("no disk=")?[1].to_string();
        let dseed = re(&R[1], r"dseed=([0-9a-fA-F]+)")
            .captures(host)
            .and_then(|c| py_hex(&c[1]))
            .ok_or("no dseed=")?;
        let mut s = S::new(&disk, dseed);
        let int = |x: &str| x.parse::<i64>().map_err(|e| format!("{x}: {e}"));
        let hex = |x: &str| py_hex(x).ok_or_else(|| format!("{x}: not hex"));
        if let Some(c) = re(&R[2], r"\brb=(\d+)").captures(host) {
            s.rb = Some(int(&c[1])?);
        }
        if let Some(c) = re(&R[3], r"\bpp=(\d+)").captures(host) {
            s.pp = Some(int(&c[1])?);
        }
        if let Some(c) = re(&R[4], r"\bcf=(\d+)").captures(host) {
            s.cf = Some(int(&c[1])?);
        }
        let mq = re(&R[5], r"(?:^|\s)q=(\d+)").captures(host);
        let mqs = re(&R[6], r"(?:^|\s)qs=([0-9a-fA-F]+)").captures(host);
        if mq.is_some() || mqs.is_some() {
            s.q = Some((
                match &mq {
                    Some(c) => int(&c[1])?,
                    None => 0,
                },
                match &mqs {
                    Some(c) => hex(&c[1])?,
                    None => 0,
                },
            ));
        }
        if let Some(c) = re(
            &R[7],
            r"(?:^|\s)qb=(\d+):(\d+):(\d+)(?: qbs=([0-9a-fA-F]+))?",
        )
        .captures(host)
        {
            s.qb = Some((
                int(&c[1])?,
                int(&c[2])?,
                int(&c[3])?,
                hex(c.get(4).map(|m| m.as_str()).unwrap_or("1"))?,
            ));
        }
        if let Some(c) = re(&R[8], r"\bpct=([0-9a-fA-F]+) pctn=(\d+) pctk=(\d+)").captures(host) {
            s.pct = Some((hex(&c[1])?, int(&c[2])?, int(&c[3])?));
        }
        if let Some(c) = re(&R[9], r"\bxt=([0-9a-fA-F]+) xtr=(\d+) xtpm=(\d+)").captures(host) {
            s.xt = Some((hex(&c[1])?, int(&c[2])?, int(&c[3])?));
        }
        if let Some(c) = re(&R[10], r"tjx=(\S+)").captures(host) {
            let mut kd = Vec::new();
            for x in c[1].split(',') {
                let v: Vec<&str> = x.split(':').collect();
                if v.len() != 2 {
                    return Err(format!("bad tjx entry {x}"));
                }
                kd.push((int(v[0])?, int(v[1])?));
            }
            s.tj = Some(Tj::X(kd));
        } else if re(&R[11], r"\btj=").is_match(host) {
            let g = |k: &str, d: i64| -> Result<i64, String> {
                match Regex::new(&format!(r"{k}=(\d+)"))
                    .expect("pattern")
                    .captures(host)
                {
                    Some(c) => int(&c[1]),
                    None => Ok(d),
                }
            };
            let seed = re(&R[12], r"\btj=([0-9a-fA-F]+)")
                .captures(host)
                .ok_or("bad tj=")?;
            s.tj = Some(Tj::Seed {
                seed: hex(&seed[1])?,
                pm: g("tjpm", 10)?,
                max: g("tjmax", TJ_MAX)?,
                lo: g("tjlo", 0)?,
                hi: g("tjhi", 0)?,
            });
        }
        // Milestone 313: the block faults, in the order written
        for w in host.split_whitespace() {
            if w.split_once('=')
                .is_some_and(|(k, _)| hydo_schedule::BLOCK_KEYS.contains(&k))
            {
                s.blk.push(w.to_string());
            }
        }
        let pint = |x: &str| py_int(x).ok_or_else(|| format!("invalid literal for int(): {x:?}"));
        let digits_of = |x: &str| -> Result<i64, String> {
            let d: String = x.chars().filter(|c| c.is_ascii_digit()).collect();
            pint(&d)
        };
        let netem = |args: &str| -> Result<Kinds, String> {
            let toks: Vec<&str> = args.split(',').collect();
            let mut kinds = Vec::new();
            let mut i = 0;
            while i < toks.len() {
                let v = toks.get(i + 1).ok_or("netem: a kind without a value")?;
                kinds.push((toks[i].to_string(), digits_of(v)?));
                i += 2;
            }
            Ok(kinds)
        };
        for t in guest.split_whitespace().skip(1) {
            let (k, v) = t
                .split_once('=')
                .ok_or_else(|| format!("not enough values to unpack: {t}"))?;
            match k {
                "K" => {
                    // Milestone 401: `:term`, a graceful stop
                    let (v, term) = match v.strip_suffix(":term") {
                        Some(x) => (x, true),
                        None => (v, false),
                    };
                    let (svc, rest) = split2(v, '@')?;
                    let (at, down) = split2(rest, '+')?;
                    s.k = Some((svc.to_string(), pint(at)?, pint(down)?));
                    s.kt = term;
                }
                "J" => {
                    let (tg, rest) = split2(v, '@')?;
                    let (at, back) = match rest.split_once('+') {
                        Some((a, b)) => (pint(a)?, Some(pint(b)?)),
                        None => (pint(rest)?, None),
                    };
                    s.j = Some((tg.to_string(), at, back));
                }
                "N" if v.contains('~') => {
                    // Milestone 393: `N=<svc>@<at>~<off>:<dur>`, a timed cut of one link
                    let (svc, rest) = split2(v, '@')?;
                    let (at, r) = split2(rest, '~')?;
                    let (off, dur) = split2(r, ':')?;
                    s.lc = Some((svc.into(), pint(at)?, pint(off)?, pint(dur)?));
                }
                "N" => {
                    let (svc, rest) = v.split_once('@').ok_or("N=: no @")?;
                    let (rng, args) = rest.split_once(':').ok_or("N=: no :")?;
                    let (a, b) = split2(rng, '-')?;
                    s.n = Some((svc.to_string(), pint(a)?, pint(b)?, netem(args)?));
                }
                "C" => s.c = Some(pint(v)?),
                "M" => s.set_knob(
                    "M",
                    if isdigit(v) {
                        KV::Int(pint(v)?)
                    } else {
                        KV::Str(v.to_string())
                    },
                ),
                "R" => s.set_knob("R", KV::Str(v.to_string())),
                "P" => {
                    let (svc, rest) = split2(v, '@')?;
                    if rest.contains('~') {
                        let (at, r) = split2(rest, '~')?;
                        let (off, dur) = split2(r, ':')?;
                        s.p = Some(Pause::Timed(svc.into(), pint(at)?, pint(off)?, pint(dur)?));
                    } else {
                        let (at, n) = split2(rest, '+')?;
                        s.p = Some(Pause::Plus(svc.into(), pint(at)?, pint(n)?));
                    }
                }
                "T" => {
                    let (at, d) = v.split_once(':').ok_or("T=: no :")?;
                    if let Some((svc, at)) = at.split_once('@') {
                        // Milestone 372: one service's own clock (`T=<svc>@<at>:<change>`)
                        let ch = hydo_schedule::ServiceClockChange::parse(d, "T=")
                            .map_err(|e| e.message)?;
                        s.ts.push((svc.to_string(), pint(at)?, ch));
                    } else if d.starts_with('@') {
                        hydo_schedule::ClockPoint::parse(d, "T=").map_err(|e| e.message)?;
                        s.t = Some((pint(at)?, 0));
                        s.tp = Some(d.to_string());
                    } else {
                        s.t = Some((pint(at)?, pint(d)?));
                        s.tp = None;
                    }
                }
                "O" => {
                    let (svc, rest) = v.split_once('@').ok_or("O=: no @")?;
                    let mut it = rest.splitn(3, ':');
                    let (rng, d, args) = match (it.next(), it.next(), it.next()) {
                        (Some(a), Some(b), Some(c)) => (a, b, c),
                        _ => return Err(format!("bad O= token {v}")),
                    };
                    let (a, b) = split2(rng, '-')?;
                    s.o = Some((svc.into(), pint(a)?, pint(b)?, d.into(), netem(args)?));
                }
                "Q" => s.cq = Some((pint(v.trim_end_matches('d'))?, v.ends_with('d'))),
                "X" => {
                    let (svc, rest) = split2(v, '@')?;
                    let (at, off) = split2(rest, '~')?;
                    s.x = Some((svc.into(), pint(at)?, pint(off)?));
                }
                "B" => s.b = Some(v.to_string()),
                "F" => s.f = Some(parse_fc(v)?),
                "H" => s.h.push(parse_h(v)?),
                "W" => s.w = Some(v.to_string()),
                "A" => s.a.push(parse_a(v)?),
                "G" => {
                    let (svc, rest) = split2(v, '@')?;
                    let (when, how) = split2(rest, ':')?;
                    let (at, down) = match when.split_once('+') {
                        Some((a, d)) => (pint(a)?, Some(pint(d)?)),
                        None => (pint(when)?, None),
                    };
                    s.g = Some(crate::sched::Gz {
                        svc: svc.into(),
                        at,
                        down,
                        how: how.into(),
                    });
                }
                "L" => {
                    let (v, strict) = match v.strip_suffix(":strict") {
                        Some(x) => (x, true),
                        None => (v, false),
                    };
                    let (svc, rest) = split2(v, '@')?;
                    let (at, down) = split2(rest, '+')?;
                    s.l = Some((svc.into(), pint(at)?, pint(down)?, strict));
                }
                "U" => s.u.push(v.to_string()),
                "I" => s.i = Some(v.to_string()),
                k if self.knob_tokens.iter().any(|t| t == k) => {
                    s.set_knob(k, KV::Str(v.to_string()))
                }
                _ => {}
            }
        }
        Ok(s)
    }

    /// One clock fault at step `at`: a fixed amount of [`CLOCK_DELTAS`], or with the manifest's
    /// `clock_points:` one of those points too (one draw over both lists, so a manifest without
    /// the key draws exactly as before).
    fn clock_draw(&self, s: &mut S, r: &mut SplitMix, at: i64) {
        if self.clock_points.is_empty() {
            s.t = Some((at, r.pick(&CLOCK_DELTAS)));
            s.tp = None;
            return;
        }
        let i = r.below((CLOCK_DELTAS.len() + self.clock_points.len()) as i64) as usize;
        match i.checked_sub(CLOCK_DELTAS.len()) {
            None => {
                s.t = Some((at, CLOCK_DELTAS[i]));
                s.tp = None;
            }
            Some(k) => {
                s.t = Some((at, 0));
                s.tp = Some(self.clock_points[k].clone());
            }
        }
    }

    // ------------------------------------------------------------ classes
    pub fn finding_class(&self, s: &S) -> String {
        if s.disk_is("lying") {
            return "lying-disk".into();
        }
        if s.disk_is("ioerr") {
            return "io-errors".into();
        }
        // Milestone 313: a disk that tears, misplaces or loses writes, has bad sectors, or stops
        // answering (torn=, mis=, lse=, hang=, G=...:bad|rot)
        if !s.blk.is_empty()
            || s.g
                .as_ref()
                .is_some_and(|g| g.how.starts_with("bad") || g.how.starts_with("rot"))
        {
            return "damaged-disk".into();
        }
        // a service's files corrupted on purpose (G=): the system's own checks are under test
        if s.g.is_some() {
            return "corrupted-files".into();
        }
        // Milestone 238: a service switched to another version of itself during the run
        if !s.u.is_empty() {
            return "upgrade".into();
        }
        let relaxed = match &self.space {
            Some(sp) => sp.unsafe_knob(s),
            None => {
                let m = match s.knob("M") {
                    None => false,
                    Some(KV::Int(i)) => *i != 1,
                    Some(KV::Str(_)) => true,
                };
                let r = match s.knob("R") {
                    None => false,
                    Some(v) => v.to_string() != "always" || matches!(v, KV::Int(_)),
                };
                m || r
            }
        };
        if relaxed && (self.knob_rule_any || s.disk == "cut" || s.l.is_some()) {
            return "unsafe-knob".into();
        }
        // M205: a test program (workload.kind: test) failed with no fault that explains it
        if self.space.as_ref().is_some_and(|sp| sp.test) {
            return "test-failed".into();
        }
        // Milestone 328: with a power cut the system's durability with its safe settings is
        // under test (`durable-defaults`); without one, the class names the fault families
        // (crate::advice::defaults_class reads a parsed schedule the same way)
        let cut = s.disk == "cut"
            || s.c.is_some()
            || s.cf.is_some()
            || s.l.is_some()
            || s.a.iter().any(|r| r.kind() == "cut");
        if cut {
            return "durable-defaults".into();
        }
        let mut had = [false; 6];
        // Milestone 401: a membership change (J=) is an operator's action on a process
        had[0] = s.k.is_some()
            || s.j.is_some()
            || s.p.is_some()
            || s.x.is_some()
            || s.f.is_some()
            || s.a
                .iter()
                .any(|r| r.kind() != "cut" && !r.kind().starts_with("clock"));
        // Milestone 559 (tentative number): lockstep slots alone change only when packets
        // arrive, not what arrives: the timing family, as the host's tick and turn tokens
        let slots = |k: &Kinds| !k.is_empty() && k.iter().all(|(x, _)| x == "slot");
        let n_slots = s.n.as_ref().is_some_and(|n| slots(&n.3));
        let o_slots = s.o.as_ref().is_some_and(|o| slots(&o.4));
        had[1] = (s.n.is_some() && !n_slots) || (s.o.is_some() && !o_slots) || s.lc.is_some();
        had[2] =
            s.t.is_some() || !s.ts.is_empty() || s.a.iter().any(|r| r.kind().starts_with("clock"));
        had[3] = !s.h.is_empty();
        had[4] = n_slots
            || o_slots
            || s.tj.is_some()
            || s.xt.is_some()
            || s.pp.is_some()
            || s.q.is_some()
            || s.qb.is_some()
            || s.pct.is_some();
        had[5] = s.b.is_some();
        crate::advice::families_class(&had)
    }

    // ------------------------------------------------------------ shrinking
    /// Milestone 368: the variants of `s` without one of its storage faults each (`G=`, `L=`, and
    /// each block fault). The shrinker tries them after its rounds, also when its budget ended
    /// the rounds before their turn came: a storage fault names the failure's class
    /// (`corrupted-files`, `damaged-disk`), so one that the failure does not need gives the
    /// problem a wrong class.
    pub fn storage_removals(&self, s: &S) -> Vec<S> {
        let mut out = Vec::new();
        if s.g.is_some() {
            let mut t = s.clone();
            t.g = None;
            out.push(t);
        }
        if s.l.is_some() {
            let mut t = s.clone();
            t.l = None;
            out.push(t);
        }
        for i in 0..s.blk.len() {
            let mut t = s.clone();
            t.blk.remove(i);
            out.push(t);
        }
        out
    }

    /// explore.py `candidates(s, tjk)`: simpler variants of s, most aggressive first.
    pub fn candidates(&self, s: &S, tjk: Option<(i64, i64)>) -> Vec<S> {
        let mut out: Vec<S> = Vec::new();
        let mut var = |f: &dyn Fn(&mut S)| {
            let mut t = s.clone();
            f(&mut t);
            out.push(t);
        };
        if s.k.is_some() {
            var(&|t| {
                t.k = None;
                t.kt = false;
            });
        }
        if s.n.is_some() {
            var(&|t| t.n = None);
        }
        if s.p.is_some() {
            var(&|t| t.p = None);
        }
        if s.t.is_some() {
            var(&|t| {
                t.t = None;
                t.tp = None;
            });
        }
        for i in 0..s.ts.len() {
            var(&|t| {
                t.ts.remove(i);
            });
        }
        if s.o.is_some() {
            var(&|t| t.o = None);
        }
        // Milestone 393: without the link cut, with half of it, and at its step's start
        if let Some((svc, at, off, dur)) = &s.lc {
            var(&|t| t.lc = None);
            if *dur > 1 {
                let l = (svc.clone(), *at, *off, 1.max(fdiv(*dur, 2)));
                var(&|t| t.lc = Some(l.clone()));
            }
            if *off > 0 {
                let l = (svc.clone(), *at, 0, *dur);
                var(&|t| t.lc = Some(l.clone()));
            }
        }
        for k in &self.knob_tokens {
            if s.knob(k).is_some() {
                var(&|t| t.pop_knob(k));
            }
        }
        if s.disk != "none" {
            var(&|t| t.disk = "none".into());
        }
        if s.c.is_some() && s.disk == "none" {
            var(&|t| t.c = None);
        }
        if let Some((svc, a, b, kinds)) = &s.n {
            if kinds.len() > 1 {
                for i in 0..kinds.len() {
                    let mut k2 = kinds.clone();
                    k2.remove(i);
                    let n = (svc.clone(), *a, *b, k2);
                    var(&|t| t.n = Some(n.clone()));
                }
            }
            for (i, (k, v)) in kinds.iter().enumerate() {
                if *v > 1 {
                    let mut k2 = kinds.clone();
                    k2[i] = (k.clone(), 1.max(fdiv(*v, 2)));
                    let n = (svc.clone(), *a, *b, k2);
                    var(&|t| t.n = Some(n.clone()));
                }
            }
            if b - a > 1 {
                let n = (svc.clone(), *a, a + 1.max(fdiv(b - a, 2)), kinds.clone());
                var(&|t| t.n = Some(n.clone()));
            }
        }
        // Milestone 559 (tentative number): lockstep slots also shrink towards the steps where
        // the race is (the second half of the window), and an `O=` of slots as an `N=` does
        let slots = |k: &Kinds| k.iter().any(|(x, _)| x == "slot");
        if let Some((svc, a, b, kinds)) = &s.n {
            if slots(kinds) && b - a > 1 {
                let n = (svc.clone(), a + 1.max(fdiv(b - a, 2)), *b, kinds.clone());
                var(&|t| t.n = Some(n.clone()));
            }
        }
        if let Some((svc, a, b, d, kinds)) = &s.o {
            if slots(kinds) {
                for (i, (k, v)) in kinds.iter().enumerate() {
                    if *v > 1 {
                        let mut k2 = kinds.clone();
                        k2[i] = (k.clone(), 1.max(fdiv(*v, 2)));
                        let o = (svc.clone(), *a, *b, d.clone(), k2);
                        var(&|t| t.o = Some(o.clone()));
                    }
                }
                if b - a > 1 {
                    let h = a + 1.max(fdiv(b - a, 2));
                    let o1 = (svc.clone(), *a, h, d.clone(), kinds.clone());
                    var(&|t| t.o = Some(o1.clone()));
                    let o2 = (svc.clone(), h, *b, d.clone(), kinds.clone());
                    var(&|t| t.o = Some(o2.clone()));
                }
            }
        }
        if let Some((svc, at, down)) = &s.k {
            if *down > 1 {
                let k = (svc.clone(), *at, 1);
                var(&|t| t.k = Some(k.clone()));
            }
        }
        if s.disk_is("lying") || s.disk_is("ioerr") {
            let (kind, p) = s.disk.split_once(':').unwrap_or((&s.disk, "0"));
            let p = py_int(p).unwrap_or(0);
            if p > 1 {
                let d = format!("{}:{}", kind, 1.max(fdiv(p, 2)));
                var(&|t| t.disk = d.clone());
            }
        }
        self.nf_candidates(s, &mut var);
        // M195: a list or a group's selector towards one service, a partition towards an
        // isolation
        if let Some((tg, at, down)) = &s.k {
            for t2 in self.shrink_target(tg, false) {
                let k = (t2, *at, *down);
                var(&|t| t.k = Some(k.clone()));
            }
        }
        if let Some(p) = &s.p {
            for t2 in self.shrink_target(p.svc(), false) {
                let p2 = match p {
                    Pause::Plus(_, a, n) => Pause::Plus(t2, *a, *n),
                    Pause::Timed(_, a, o, d) => Pause::Timed(t2, *a, *o, *d),
                };
                var(&|t| t.p = Some(p2.clone()));
            }
        }
        if let Some((tg, a, b, kinds)) = &s.n {
            for t2 in self.shrink_target(tg, true) {
                let n = (t2, *a, *b, kinds.clone());
                var(&|t| t.n = Some(n.clone()));
            }
        }
        // the storage faults: go, stay down one step, a single flip
        if let Some(z) = &s.g {
            var(&|t| t.g = None);
            if z.down.is_some_and(|d| d > 1) {
                var(&|t| {
                    if let Some(z) = &mut t.g {
                        z.down = Some(1);
                    }
                });
            }
            if let Some(rest) = z.how.strip_prefix("flip,n=") {
                if let Some((_, tail)) = rest.split_once(',') {
                    let how = format!("flip,{tail}");
                    var(&|t| {
                        if let Some(z) = &mut t.g {
                            z.how = how.clone();
                        }
                    });
                }
            }
            // Milestone 245: a list or a group's selector towards fewer services
            for t2 in self.shrink_target(&z.svc, false) {
                var(&|t| {
                    if let Some(z) = &mut t.g {
                        z.svc = t2.clone();
                    }
                });
            }
        }
        // Milestone 401: a change of a cluster's members goes, keeps its member out (no add
        // again), and aims at fewer members
        if let Some((tg, at, back)) = &s.j {
            var(&|t| t.j = None);
            if back.is_some() {
                let j = (tg.clone(), *at, None);
                var(&|t| t.j = Some(j.clone()));
            }
            for t2 in self.shrink_target(tg, false) {
                let j = (t2, *at, *back);
                var(&|t| t.j = Some(j.clone()));
            }
        }
        if let Some((svc, at, down, strict)) = &s.l {
            var(&|t| t.l = None);
            if *down > 1 {
                let l = (svc.clone(), *at, 1, *strict);
                var(&|t| t.l = Some(l.clone()));
            }
            // Milestone 245: the strict power loss towards the plain one
            if *strict {
                let l = (svc.clone(), *at, *down, false);
                var(&|t| t.l = Some(l.clone()));
            }
        }
        if let Some((svc, at, off)) = &s.x {
            var(&|t| t.x = None);
            if *off > 0 {
                let x = (svc.clone(), *at, fdiv(*off, 2));
                var(&|t| t.x = Some(x.clone()));
            }
        }
        if let Some((n, dup)) = s.cq {
            var(&|t| t.cq = None);
            if dup {
                var(&|t| t.cq = Some((n, false)));
            }
            if n > 2 {
                var(&|t| t.cq = Some((fdiv(n, 2), dup)));
            }
        }
        // Milestone 313: a block fault goes, and a torn subset becomes a prefix
        for (i, b) in s.blk.iter().enumerate() {
            var(&|t| {
                t.blk.remove(i);
            });
            if let Some(p) = b.strip_suffix(":any") {
                let p = p.to_string();
                var(&|t| t.blk[i] = p.clone());
            }
        }
        if let Some(cf) = s.cf {
            var(&|t| t.cf = None);
            if cf > 1 {
                var(&|t| t.cf = Some(fdiv(cf, 2)));
            }
        }
        // Milestone 258: a walk shrinks by fewer actions in each step, and by leaving out the
        // first action of a step that has more than one left; each action draws from its own
        // stream, so the other actions choose as before. Milestone 264: first by leaving out a
        // whole step's actions, the last step first (a step after the failure cannot matter),
        // then the later and the earlier half of a step's actions, and the last action of a step
        if let Some(i) = &s.i {
            if let Ok(hydo_schedule::GuestToken::Walk(w)) =
                hydo_schedule::GuestToken::parse(&format!("I={i}"))
            {
                let n = w.actions.unwrap_or_else(|| self.walk_actions());
                let steps = self.norders.max(0) as u64;
                let kept = |st: u64| -> Vec<u64> { (0..n).filter(|k| w.takes(st, *k)).collect() };
                let mut shorter: Vec<hydo_schedule::Walk> = Vec::new();
                let mut push = |x: hydo_schedule::Walk| {
                    if x != w && !shorter.contains(&x) {
                        shorter.push(x);
                    }
                };
                let without = |st: u64, ks: &[u64]| {
                    let mut x = w.clone();
                    x.skip.extend(ks.iter().map(|k| (st, *k)));
                    x
                };
                for st in (0..steps).rev() {
                    let k = kept(st);
                    if !k.is_empty() {
                        push(without(st, &k));
                    }
                }
                for st in (0..steps).rev() {
                    let k = kept(st);
                    if k.len() > 3 {
                        let h = k.len() / 2;
                        push(without(st, &k[h..]));
                        push(without(st, &k[..h]));
                    }
                }
                if n > 1 {
                    for k in [n / 2, n - 1] {
                        let mut x = w.clone();
                        x.actions = Some(k);
                        x.skip.retain(|(_, j)| *j < k);
                        push(x);
                    }
                }
                for st in 0..steps {
                    let k = kept(st);
                    if k.len() > 1 {
                        push(without(st, &k[..1]));
                        push(without(st, &k[k.len() - 1..]));
                    }
                }
                for x in shorter {
                    let t = x.to_string();
                    var(&|s2| s2.i = Some(t.clone()));
                }
            }
        }
        // Milestone 238: an upgrade shrinks by going, by not rolling back, and (a rolling
        // upgrade) by switching its members before one step
        for (i, u) in s.u.iter().enumerate() {
            var(&|t| {
                t.u.remove(i);
            });
            if let Ok(hydo_schedule::GuestToken::Upgrade(x)) =
                hydo_schedule::GuestToken::parse(&format!("U={u}"))
            {
                if x.back.is_some() {
                    let y = hydo_schedule::Upgrade {
                        back: None,
                        ..x.clone()
                    };
                    var(&|t| t.u[i] = y.to_string());
                }
                if x.gap > 0 {
                    let y = hydo_schedule::Upgrade {
                        gap: 0,
                        ..x.clone()
                    };
                    var(&|t| t.u[i] = y.to_string());
                }
                // Milestone 392: a switch while its step runs, made before the step
                if x.off.is_some() {
                    let y = hydo_schedule::Upgrade {
                        off: None,
                        ..x.clone()
                    };
                    var(&|t| t.u[i] = y.to_string());
                }
            }
        }
        // M139: a reaction is anchored to its event, so dropping another fault keeps its
        // meaning; it shrinks by going, by acting at once, by being armed from the start, and
        // (a stop) by a shorter stop
        for (i, a) in s.a.iter().enumerate() {
            var(&|t| {
                t.a.remove(i);
            });
            if a.delay > 0 {
                var(&|t| t.a[i].delay = 0);
                if a.delay > 1 {
                    var(&|t| t.a[i].delay = fdiv(t.a[i].delay, 2));
                }
            }
            if a.at > 0 {
                var(&|t| t.a[i].at = 0);
            }
            // Milestone 345: the first record of the event instead of a later one
            if a.nth > 1 {
                var(&|t| t.a[i].nth = 1);
            }
            if a.kind() == "stop" {
                if let Some(ms) = a
                    .action
                    .rsplit('-')
                    .next()
                    .and_then(|x| x.parse::<i64>().ok())
                {
                    if ms > 300 {
                        let act =
                            format!("stop-{}-{}", a.svc().unwrap_or(""), 300.max(fdiv(ms, 2)));
                        var(&|t| t.a[i].action = act.clone());
                    }
                }
            }
        }
        if s.b.is_some() {
            var(&|t| t.b = None);
        }
        if let Some(f) = &s.f {
            var(&|t| t.f = None);
            if f.dur > 100 {
                let g = Fc {
                    dur: 100.max(fdiv(f.dur, 2)),
                    ..f.clone()
                };
                var(&|t| t.f = Some(g.clone()));
            }
            if f.n > 1 {
                let g = Fc {
                    n: fdiv(f.n, 2),
                    ..f.clone()
                };
                var(&|t| t.f = Some(g.clone()));
            }
        }
        if !s.h.is_empty() {
            pf_candidates(s, &mut var);
            grpc_candidates(s, &mut var);
        }
        if s.pp.is_some() {
            var(&|t| t.pp = None);
        }
        if let Some((a, r, pm)) = s.xt {
            var(&|t| t.xt = None);
            if r > 1 {
                var(&|t| t.xt = Some((a, fdiv(r, 2), pm)));
            }
        }
        if let Some((a, n, k)) = s.pct {
            var(&|t| t.pct = None);
            if n > 1 {
                var(&|t| t.pct = Some((a, fdiv(n, 2), k)));
            }
        }
        if let Some((q, qs)) = s.q {
            var(&|t| t.q = None);
            if qs != 0 {
                var(&|t| t.q = Some((q, 0)));
            }
            let qd = self.q_default();
            if q != 0 && q < qd {
                var(&|t| t.q = Some((qd.min(q * 8), qs)));
            }
        }
        if let Some((blen, bq, pm, bs)) = s.qb {
            var(&|t| t.qb = None);
            if pm > 1 {
                var(&|t| t.qb = Some((blen, bq, 1.max(fdiv(pm, 2)), bs)));
            }
            if blen > 2 * bq {
                var(&|t| t.qb = Some((fdiv(blen, 2), bq, pm, bs)));
            }
        }
        tj_candidates(s, tjk, &mut var);
        if let (Some(w), Some(meta)) =
            (&s.w, self.space.as_ref().and_then(|sp| sp.compose.as_ref()))
        {
            if hydo_manifest::py::truthy(meta) {
                for w2 in compose::candidates(w, meta) {
                    var(&|t| t.w = Some(w2.clone()));
                }
            }
        }
        out
    }

    fn nf_candidates(&self, s: &S, var: Var<'_>) {
        match &s.p {
            Some(Pause::Plus(svc, at, n)) if *n > 1 => {
                let p = Pause::Plus(svc.clone(), *at, 1);
                var(&|t| t.p = Some(p.clone()));
            }
            // a pause of the workload (Milestone 216): shorter, down to 10 ms
            Some(Pause::Timed(svc, at, off, dur)) if crate::space::is_workload(svc) => {
                if *dur > 10 {
                    let p = Pause::Timed(svc.clone(), *at, *off, 10.max(fdiv(*dur, 2)));
                    var(&|t| t.p = Some(p.clone()));
                }
                if *off > 0 {
                    let p = Pause::Timed(svc.clone(), *at, 0, *dur);
                    var(&|t| t.p = Some(p.clone()));
                }
            }
            Some(Pause::Timed(svc, at, off, dur)) => {
                if *dur > 500 {
                    let p = Pause::Timed(svc.clone(), *at, *off, 500.max(fdiv(*dur, 2)));
                    var(&|t| t.p = Some(p.clone()));
                }
                if *off > 0 {
                    let p = Pause::Timed(svc.clone(), *at, 0, *dur);
                    var(&|t| t.p = Some(p.clone()));
                }
            }
            _ => {}
        }
        if let (Some((at, d)), None) = (s.t, &s.tp) {
            if d.abs() > 30 {
                let half = (d as f64 / 2.0) as i64;
                var(&|t| t.t = Some((at, half)));
            }
        }
        // Milestone 375: one service's own clock shrinks by going (above) and by a half of its
        // step or drift, towards 0, down to 250 ms and 200 ppm
        for (i, (_, _, ch)) in s.ts.iter().enumerate() {
            let half = match *ch {
                ServiceClockChange::Step(ms) if ms.abs() > 250 => {
                    Some(ServiceClockChange::Step(ms / 2))
                }
                ServiceClockChange::Drift(p) if p.abs() > 200 => {
                    Some(ServiceClockChange::Drift(p / 2))
                }
                _ => None,
            };
            if let Some(h) = half {
                var(&|t| t.ts[i].2 = h);
            }
        }
        if let Some((svc, a, b, d, kinds)) = &s.o {
            if b - a > 1 {
                let o = (
                    svc.clone(),
                    *a,
                    a + 1.max(fdiv(b - a, 2)),
                    d.clone(),
                    kinds.clone(),
                );
                var(&|t| t.o = Some(o.clone()));
            }
            let (k, v) = &kinds[0];
            if *v > 1 {
                let o = (svc.clone(), *a, *b, d.clone(), one(k, 1.max(fdiv(*v, 2))));
                var(&|t| t.o = Some(o.clone()));
            }
        }
    }

    // ------------------------------------------------------------ sweeps
    /// explore.py `sweep(name)`: (label, schedule) for every point of a small fault space.
    pub fn sweep(&self, name: &str) -> Result<Vec<(String, S)>, String> {
        let n_ = self.norders;
        let mut out: Vec<(String, S)> = Vec::new();
        let base = || S::new("none", 0);
        let cut = || S::new("cut", 0);
        let sev: Vec<Kinds> = vec![
            one("loss", 20),
            one("loss", 40),
            one("loss", 60),
            one("delay", 100),
            one("delay", 1000),
        ];
        let ow: Vec<Kinds> = vec![one("loss", 100), one("loss", 50), one("delay", 1000)];
        let durs = |at: i64| -> Vec<i64> {
            let mut v = vec![1, n_ - at];
            v.sort();
            v.dedup();
            v
        };
        match name {
            "kill" => {
                for svc in &self.svcs {
                    for at in 0..n_ {
                        let mut s = base();
                        s.k = Some((svc.clone(), at, 1));
                        out.push((format!("{svc}@{at}"), s));
                    }
                }
            }
            "cut" => {
                for c in 1..=n_ {
                    let mut s = cut();
                    s.c = Some(c);
                    out.push((format!("C={c}"), s));
                }
            }
            "net" => {
                for svc in &self.net_svcs {
                    for kinds in &sev {
                        let mut s = base();
                        s.n = Some((svc.clone(), 0, n_, kinds.clone()));
                        out.push((format!("{svc}:{}", netem_args(kinds)), s));
                    }
                }
            }
            "killcut" => {
                for svc in &self.svcs {
                    for at in (0..n_ - 1).step_by(5) {
                        for d in [1, 2, 4, 8, 13] {
                            if at + d <= n_ {
                                let mut s = cut();
                                s.k = Some((svc.clone(), at, 1));
                                s.c = Some(at + d);
                                out.push((format!("{svc}@{at} C={}", at + d), s));
                            }
                        }
                    }
                }
            }
            "pause" => {
                for svc in &self.pause_svcs {
                    for at in (0..n_).step_by(5) {
                        let mut s = base();
                        s.p = Some(Pause::Plus(svc.clone(), at, 2));
                        out.push((format!("{svc}@{at}+2"), s));
                        let mut s = base();
                        s.p = Some(Pause::Timed(svc.clone(), at, 200, 5000));
                        out.push((format!("{svc}@{at}~200:5000"), s));
                    }
                }
            }
            "clock" => {
                for at in [0, 10, 20] {
                    for d in [-86400, -3600, -60, 60, 3600, 86400] {
                        let mut s = base();
                        s.t = Some((at, d));
                        out.push((format!("T={at}:{d}"), s));
                    }
                }
            }
            "oneway" => {
                for svc in &self.net_svcs {
                    for d in ["req", "resp"] {
                        for kinds in &ow {
                            let mut s = base();
                            s.o = Some((svc.clone(), 5, 15, d.into(), kinds.clone()));
                            out.push((format!("{svc}:{d}:{}", netem_args(kinds)), s));
                        }
                    }
                }
            }
            "frontkill" => {
                for q in [None, Some((4, false))] {
                    for at in (0..n_).step_by(3) {
                        for off in [20, 80] {
                            let mut s = base();
                            s.x = Some(("front".into(), at, off));
                            s.cq = q;
                            out.push((
                                format!("front@{at}~{off}{}", if q.is_some() { " Q=4" } else { "" }),
                                s,
                            ));
                        }
                    }
                }
            }
            "tail" => {
                let last = n_ - 3..n_;
                for svc in &self.svcs {
                    for at in last.clone() {
                        for down in durs(at) {
                            let mut s = base();
                            s.k = Some((svc.clone(), at, down));
                            out.push((format!("K={svc}@{at}+{down}"), s));
                        }
                    }
                }
                for svc in &self.pause_svcs {
                    for at in last.clone() {
                        for n in 1..=n_ - at {
                            let mut s = base();
                            s.p = Some(Pause::Plus(svc.clone(), at, n));
                            out.push((format!("P={svc}@{at}+{n}"), s));
                        }
                        for off in [0, 200] {
                            let mut s = base();
                            s.p = Some(Pause::Timed(svc.clone(), at, off, 5000));
                            out.push((format!("P={svc}@{at}~{off}:5000"), s));
                        }
                    }
                }
                for svc in &self.net_svcs {
                    for at in last.clone() {
                        for d in ["req", "resp"] {
                            for kinds in &ow {
                                let mut s = base();
                                s.o = Some((svc.clone(), at, n_, d.into(), kinds.clone()));
                                out.push((
                                    format!("O={svc}@{at}-{n_}:{d}:{}", netem_args(kinds)),
                                    s,
                                ));
                            }
                        }
                        for kinds in &sev {
                            let mut s = base();
                            s.n = Some((svc.clone(), at, n_, kinds.clone()));
                            out.push((format!("N={svc}@{at}-{n_}:{}", netem_args(kinds)), s));
                        }
                    }
                }
                for c in n_ - 2..=n_ {
                    let mut s = cut();
                    s.c = Some(c);
                    out.push((format!("C={c}"), s));
                }
            }
            "depth1" | "depth1-old" => {
                let new = name == "depth1";
                for svc in &self.svcs {
                    for at in 0..n_ {
                        for d in durs(at) {
                            let mut s = base();
                            s.k = Some((svc.clone(), at, d));
                            out.push((format!("K={svc}@{at}+{d}"), s));
                        }
                    }
                }
                for svc in &self.net_svcs {
                    for at in 0..n_ {
                        for d in durs(at) {
                            let mut s = base();
                            s.n = Some((svc.clone(), at, at + d, one("loss", 60)));
                            out.push((format!("N={svc}@{at}-{}:loss,60%", at + d), s));
                        }
                    }
                }
                for c in 1..=n_ {
                    let mut s = cut();
                    s.c = Some(c);
                    out.push((format!("C={c}"), s));
                }
                if new {
                    for svc in &self.pause_svcs {
                        for at in 0..n_ {
                            for d in durs(at) {
                                let mut s = base();
                                s.p = Some(Pause::Plus(svc.clone(), at, d));
                                out.push((format!("P={svc}@{at}+{d}"), s));
                            }
                            for dur in [500, 30000] {
                                let mut s = base();
                                s.p = Some(Pause::Timed(svc.clone(), at, 0, dur));
                                out.push((format!("P={svc}@{at}~0:{dur}"), s));
                            }
                        }
                    }
                    for svc in &self.net_svcs {
                        for at in 0..n_ {
                            for d in durs(at) {
                                for dr in ["req", "resp"] {
                                    let mut s = base();
                                    s.o = Some((svc.clone(), at, at + d, dr.into(), one("loss", 100)));
                                    out.push((format!("O={svc}@{at}-{}:{dr}:loss,100%", at + d), s));
                                }
                            }
                        }
                    }
                    for at in 0..n_ {
                        for delta in [-86400, 365 * 86400] {
                            let mut s = base();
                            s.t = Some((at, delta));
                            out.push((format!("T={at}:{delta}"), s));
                        }
                    }
                }
            }
            "protocol" => {
                if self.pf_targets.is_empty() {
                    return Err("--sweep protocol needs a manifest with fakes: or proxies:".into());
                }
                for tg in &self.pf_targets {
                    let code: i64 = if tg.proto == "grpc" { 14 } else { 500 };
                    let mut kinds = tg.req.clone();
                    kinds.extend(tg.hook.iter().cloned());
                    for kind in kinds {
                        let st = || ("status".to_string(), RV::Int(code));
                        let variants: Vec<Vec<(String, RV)>> = match kind.as_str() {
                            "status" => vec![
                                vec![st()],
                                vec![st(), ("effect".into(), RV::Str("yes".into()))],
                            ],
                            "delay" => vec![vec![("delay".into(), RV::Int(3000))]],
                            "late" => vec![vec![("late".into(), RV::Int(5000))]],
                            k => vec![vec![(k.to_string(), RV::None)]],
                        };
                        for rules in variants {
                            for at in 0..n_ {
                                let h = H {
                                    target: tg.name.clone(),
                                    a: at,
                                    b: at + 1,
                                    rules: rules.clone(),
                                };
                                let mut s = base();
                                let label = render_h(&h)[2..].to_string();
                                s.h = vec![h];
                                out.push((label, s));
                            }
                        }
                    }
                }
            }
            _ => {
                return Err(format!(
                    "unknown sweep {} (kill, cut, net, killcut, pause, clock, oneway, frontkill, tail, depth1, depth1-old, protocol)",
                    crate::py::repr(name)
                ))
            }
        }
        Ok(out)
    }
}

/// `max(1, min(nmax, int(exp(k / 1000.0 * log(nmax)))))`: n of an F= token from a draw k in
/// 0..1000. The value depends on the last bit of libm's exp and log (k = 500, nmax = 64 gives
/// exp = 7.999999999999998, so 7), so tests/identity.rs checks the table (Python's, recorded).
pub fn fc_value(k: i64, nmax: i64) -> i64 {
    let e = k as f64 / 1000.0 * (nmax as f64).ln();
    1.max(nmax.min(e.exp() as i64))
}

fn split2(v: &str, sep: char) -> Result<(&str, &str), String> {
    let parts: Vec<&str> = v.split(sep).collect();
    if parts.len() != 2 {
        return Err(format!(
            "{} values to unpack in {v:?}",
            if parts.len() < 2 {
                "not enough"
            } else {
                "too many"
            }
        ));
    }
    Ok((parts[0], parts[1]))
}

/// explore.py `parse_fc`.
pub fn parse_fc(v: &str) -> Result<Fc, String> {
    static FC: OnceLock<Regex> = OnceLock::new();
    let c = re(
        &FC,
        r"^([a-z0-9_]+)([<>])([a-z0-9_]+)@(\d+)(?:#(\d+))?(?::([^:]*))?:(\d+)$",
    )
    .captures(v)
    .ok_or_else(|| format!("bad F= token {}", crate::py::repr(v)))?;
    let int = |x: &str| x.parse::<i64>().map_err(|e| format!("{x}: {e}"));
    Ok(Fc {
        svc: c[1].to_string(),
        dir: c[2].chars().next().unwrap_or('>'),
        peer: c[3].to_string(),
        step: int(&c[4])?,
        n: match c.get(5) {
            Some(m) if !m.as_str().is_empty() => int(m.as_str())?,
            _ => 1,
        },
        matched: c
            .get(6)
            .map(|m| m.as_str().to_string())
            .filter(|m| !m.is_empty()),
        dur: int(&c[7])?,
    })
}

/// explore.py `parse_h`.
pub fn parse_h(v: &str) -> Result<H, String> {
    static HR: OnceLock<Regex> = OnceLock::new();
    let c = re(
        &HR,
        r"^([a-z][a-z0-9_]*(?:\.[a-z][a-z0-9_]*)?)@(\d+)-(\d+):(\S+)$",
    )
    .captures(v)
    .ok_or_else(|| format!("bad H= token {}", crate::py::repr(v)))?;
    let mut rules = Vec::new();
    for kv in c[4].split(',') {
        let (k, x) = match kv.split_once('=') {
            Some((k, x)) => (
                k,
                if isdigit(x) {
                    RV::Int(x.parse().map_err(|e| format!("{x}: {e}"))?)
                } else {
                    RV::Str(x.to_string())
                },
            ),
            None => (kv, RV::None),
        };
        rules.push((k.to_string(), x));
    }
    Ok(H {
        target: c[1].to_string(),
        a: c[2].parse().map_err(|e| format!("{e}"))?,
        b: c[3].parse().map_err(|e| format!("{e}"))?,
        rules,
    })
}

/// explore.py `tj_delays`: the (tick, delay) pairs a seeded jitter applies (hvx.c hvx_tj_delay).
pub fn tj_delays(
    seed: u64,
    pm: i64,
    mx: i64,
    lo: i64,
    hi: i64,
    k_first: i64,
    k_last: i64,
) -> Vec<(i64, i64)> {
    let mut out = Vec::new();
    let start = 2.max(k_first).max(lo);
    let mut k = start;
    while k <= k_last {
        if hi != 0 && k >= hi {
            break;
        }
        let h = mix64(seed.wrapping_add((k as u64).wrapping_mul(GOLDEN)));
        if ((h % 1000) as i64) < pm {
            out.push((k, 1 + ((h >> 16) % mx as u64) as i64));
        }
        k += 1;
    }
    out
}

fn tj_candidates(s: &S, tjk: Option<(i64, i64)>, var: Var<'_>) {
    let Some(tj) = &s.tj else { return };
    var(&|t| t.tj = None);
    match tj {
        Tj::Seed {
            seed,
            pm,
            max,
            lo,
            hi,
        } => {
            if let Some((a, b)) = tjk {
                let pairs = tj_delays(*seed, *pm, *max, *lo, *hi, a + 1, b);
                if !pairs.is_empty() && pairs.len() <= TJ_EXPLICIT_MAX {
                    var(&|t| t.tj = Some(Tj::X(pairs.clone())));
                } else if !pairs.is_empty() {
                    let mid = pairs[pairs.len() / 2].0;
                    let first = Tj::Seed {
                        seed: *seed,
                        pm: *pm,
                        max: *max,
                        lo: *lo,
                        hi: mid,
                    };
                    let second = Tj::Seed {
                        seed: *seed,
                        pm: *pm,
                        max: *max,
                        lo: mid,
                        hi: *hi,
                    };
                    var(&|t| t.tj = Some(first.clone()));
                    var(&|t| t.tj = Some(second.clone()));
                }
            }
        }
        Tj::X(kd) if kd.len() > 1 => {
            if kd.len() > 3 {
                let h = kd.len() / 2;
                var(&|t| t.tj = Some(Tj::X(kd[..h].to_vec())));
                var(&|t| t.tj = Some(Tj::X(kd[h..].to_vec())));
            }
            for i in 0..kd.len() {
                let mut k2 = kd.clone();
                k2.remove(i);
                var(&|t| t.tj = Some(Tj::X(k2.clone())));
            }
        }
        Tj::X(_) => {}
    }
}

/// explore.py `pf_candidates`: drop a token, narrow its window, drop a modifier, halve a delay.
fn pf_candidates(s: &S, var: Var<'_>) {
    let hs = &s.h;
    for (i, h) in hs.iter().enumerate() {
        let mut rest = hs.clone();
        rest.remove(i);
        let put = |var: Var<'_>, h2: H| {
            let mut l = rest.clone();
            l.insert(i, h2);
            var(&|t| t.h = l.clone());
        };
        var(&|t| t.h = rest.clone());
        if h.b - h.a > 1 {
            put(
                var,
                H {
                    b: h.a + 1,
                    ..h.clone()
                },
            );
            if h.b - h.a > 2 {
                put(
                    var,
                    H {
                        b: h.a + fdiv(h.b - h.a, 2),
                        ..h.clone()
                    },
                );
            }
        }
        for m in ["p", "retry-after", "effect"] {
            if h.rules.iter().any(|(k, _)| k == m) {
                let rules = h.rules.iter().filter(|r| r.0 != m).cloned().collect();
                put(var, H { rules, ..h.clone() });
            }
        }
        for (k, v) in &h.rules {
            if (k == "delay" || k == "late") && v.int().is_some_and(|x| x > 100) {
                let x = v.int().unwrap_or(0);
                let rules = h
                    .rules
                    .iter()
                    .map(|(a, b)| {
                        if a == k {
                            (a.clone(), RV::Int(100.max(fdiv(x, 2))))
                        } else {
                            (a.clone(), b.clone())
                        }
                    })
                    .collect();
                put(var, H { rules, ..h.clone() });
            }
        }
    }
}

/// grpc_faults.candidates: shrink steps for the gRPC-only keys of every H= token.
fn grpc_candidates(s: &S, var: Var<'_>) {
    let hs = &s.h;
    for (i, h) in hs.iter().enumerate() {
        let rules = &h.rules;
        if !rules.iter().any(|(k, v)| {
            GRPC_KEYS.contains(&k.as_str()) || (k == "reset" && *v == RV::Str("conn".into()))
        }) {
            continue;
        }
        let put = |var: Var<'_>, r: Vec<(String, RV)>| {
            let mut l = hs.clone();
            l[i] = H {
                rules: r,
                ..h.clone()
            };
            var(&|t| t.h = l.clone());
        };
        for k in ["call", "rpc"] {
            if rules.iter().any(|(x, _)| x == k) {
                put(var, rules.iter().filter(|r| r.0 != k).cloned().collect());
            }
        }
        if rules.iter().any(|(x, _)| x == "seed") {
            put(
                var,
                rules
                    .iter()
                    .filter(|r| r.0 != "p" && r.0 != "seed")
                    .cloned()
                    .collect(),
            );
        }
        let conn = ("reset".to_string(), RV::Str("conn".into()));
        if rules.contains(&conn) {
            put(
                var,
                rules
                    .iter()
                    .map(|r| {
                        if *r == conn {
                            ("reset".to_string(), RV::None)
                        } else {
                            r.clone()
                        }
                    })
                    .collect(),
            );
        }
        let dreq = ("dir".to_string(), RV::Str("req".into()));
        if rules.contains(&dreq) {
            put(var, rules.iter().filter(|r| **r != dreq).cloned().collect());
        }
        for k in ["cut", "hold"] {
            for (x, v) in rules {
                if x == k && v.int().is_some_and(|n| n > 0) {
                    let n = v.int().unwrap_or(0);
                    put(
                        var,
                        rules
                            .iter()
                            .map(|(x2, v2)| {
                                if x2 == k {
                                    (x2.clone(), RV::Int(fdiv(n, 2)))
                                } else {
                                    (x2.clone(), v2.clone())
                                }
                            })
                            .collect(),
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod turn_tests {
    use super::*;

    /// `--turns` on KVM draws from the same stream as on hvx: the same seeds get a turn token,
    /// seeded or not, with the same `qs=`; only the length is in exits.
    #[test]
    fn kvm_turns_are_drawn_in_exits_on_the_seeds_of_hvx() {
        let hvx = Ex {
            turns: true,
            ..Ex::default()
        };
        let kvm = Ex {
            turns_in_exits: true,
            ..hvx.clone()
        };
        let (mut on, mut short) = (0, 0);
        for seed in 1..=2000u64 {
            let a = hvx.add_turns(S::default(), seed).q;
            let b = kvm.add_turns(S::default(), seed).q;
            assert_eq!(a.map(|t| t.1), b.map(|t| t.1), "seed {seed}");
            if let Some((q, _)) = b {
                on += 1;
                assert!((1..=2 * KVM_Q_DEFAULT).contains(&q), "seed {seed}: q={q}");
                if q <= 32 {
                    short += 1;
                }
            }
        }
        assert!((900..1100).contains(&on), "{on}");
        assert!((250..450).contains(&short), "{short} of {on}");
        assert_eq!(kvm.q_default(), KVM_Q_DEFAULT);
        assert_eq!(hvx.q_default(), Q_DEFAULT);
    }

    /// The Mac engine and KVM with one vCPU drop the turn tokens; KVM with several keeps `q=`
    /// and `qs=`, and drops hvx's bursts.
    #[test]
    fn only_kvm_with_several_vcpus_keeps_q_on_an_exit_counted_engine() {
        let s = S {
            q: Some((12, 0x1f)),
            qb: Some((2000, 20, 50, 1)),
            ..S::default()
        };
        let mac = Ex {
            backend: Backend::Hvm,
            ..Ex::default()
        };
        assert_eq!(mac.hvm_supported(&s).q, None);
        let kvm = Ex {
            turns_in_exits: true,
            ..mac
        };
        assert_eq!(kvm.hvm_supported(&s).q, Some((12, 0x1f)));
        assert_eq!(kvm.hvm_supported(&s).qb, None);
    }
}
