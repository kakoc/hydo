//! What the guest did when a phase used up the engine's exit budget (Milestone 484, tentative
//! number).
//!
//! The KVM and Mac engines end a phase of a run after a fixed number of VM exits
//! (`HYDO_KVM_RUN_EXITS`, `HVM_RUN_EXITS`, 50,000,000 by default). Before, such a run ended with
//! `ERROR <phase>: exit budget exhausted` and nothing more. A user's 16-service system with
//! MySQL, Kafka and Rust services ended every run so on hydo 0.12.0 (the Mac engine's starved
//! timer interrupt, Milestone 459), and finding the cause took about two hours of `hydo inspect`
//! sessions. A larger budget did not help.
//!
//! The engine now counts the last part of each phase ([`Window`]): the last [`window_len`]
//! exits before the budget's end. When the budget runs out, it knows the exits' kinds, the
//! addresses where the guest made them, how far the guest's clock moved, and how many timer
//! interrupts the guest took. [`Summary::class`] tells two cases apart:
//!
//! - [`Class::Stuck`]: no timer interrupt reached the guest. Its clock moved [`STUCK_CLOCK_NS`]
//!   or more, it took fewer than one timer interrupt per [`STUCK_CLOCK_NS`] of it, and either
//!   the interrupt was due at half of the exits or more or the guest never waited idle. A guest
//!   kernel gets its tick every 4 ms while it runs a task, so this is an engine's or a device's
//!   loop, a likely hydo bug, and a larger budget does not help. MySQL's loop on times() after
//!   Milestone 459's fix had the interrupt due at 40% of its last exits and took 1,922 of them
//!   in 1.036 s of its clock: busy.
//! - [`Class::Busy`]: the guest took its timer interrupts, so it worked, and the phase needs
//!   more exits than the budget, or the guest's own programs loop.
//!
//! Only the exits after the window's start are counted, and nothing is written to the guest, so
//! no run's fingerprint or transcript changes. The engine's lines ([`Summary::line`],
//! [`Summary::data_line`]) go to its diagnostics, and the host names the addresses with the
//! guest kernel's symbols where the engine ended the run.

use std::collections::HashMap;

/// Which engine counts: the words of its lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Engine {
    /// the start of each line, such as `hydo-kvm`
    pub name: &'static str,
    /// the setting of the budget, such as `HYDO_KVM_RUN_EXITS`
    pub setting: &'static str,
}

/// The KVM engine's words.
pub const KVM: Engine = Engine {
    name: "hydo-kvm",
    setting: "HYDO_KVM_RUN_EXITS",
};

/// The Mac engine's words.
pub const HVM: Engine = Engine {
    name: "hydo-hvm",
    setting: "HVM_RUN_EXITS",
};

/// Milestone 491 (tentative number): the hvx engine's words. Its limit of a phase is host time
/// (`HVX_EXPLORE_WALL_SECS`, `--run-limit SECS`), not a count of exits, and its module records
/// the guest's last exits (`HVX_VM_EXIT_WINDOW`): the summary of a phase that ran out of its time
/// is that of its last tenth of host time.
pub const HVX: Engine = Engine {
    name: "hydo-hvx",
    setting: "HVX_EXPLORE_WALL_SECS",
};

/// The default exit budget of a phase on both engines.
pub const DEFAULT_BUDGET: u64 = 50_000_000;

/// The most exits the window counts.
pub const WINDOW_MAX: u64 = 1_000_000;

/// The words after an engine's name that start its human line.
pub const LINE_WORDS: &str = "exit budget: ";

/// The words after an engine's name that start its data line ([`Summary::data_line`]).
pub const DATA_WORDS: &str = "exit budget data: ";

/// [`Class::Stuck`]: the guest's clock moved at least this far (100 ms, 25 ticks of a 4 ms tick)
/// and the guest took fewer than one timer interrupt per this much of it.
pub const STUCK_CLOCK_NS: u64 = 100_000_000;

/// Milestone 491 (tentative number): [`Class::Stuck`] also when the timer's interrupt was due at
/// half of at least this many exits and the guest took none, however little its clock moved. On
/// hvx the guest's clock moves with its branches, and a program that waits in a `PAUSE` loop with
/// the timer's interrupt held back moved it 12 ms in 3,380,832 exits.
pub const STUCK_EXITS: u64 = 1_000_000;

/// How many addresses and kinds a summary keeps.
const TOP: usize = 5;

/// The exits that the window of a phase with `budget` exits counts: a tenth of the budget, at
/// most [`WINDOW_MAX`].
pub fn window_len(budget: u64) -> u64 {
    (budget / 10).clamp(1, WINDOW_MAX)
}

/// What one phase's last exits were (see the module documentation).
#[derive(Debug, Clone, Default)]
pub struct Window {
    /// The first exit (the engine's count) that is counted.
    from: u64,
    budget: u64,
    started: bool,
    clock0: u64,
    exits: u64,
    kinds: HashMap<&'static str, u64>,
    pcs: HashMap<(u64, bool), u64>,
    user: u64,
    timer_due: u64,
    timer_taken: u64,
    irqs: u64,
    idle: u64,
}

impl Window {
    /// A phase starts at exit `now` with its budget's end at exit `end`.
    pub fn begin(&mut self, now: u64, end: u64) {
        let budget = end.saturating_sub(now);
        *self = Window {
            from: end.saturating_sub(window_len(budget)),
            budget,
            ..Window::default()
        };
    }

    /// Whether the exit numbered `exits` is in the window.
    #[inline]
    pub fn counts(&self, exits: u64) -> bool {
        self.budget != 0 && exits > self.from
    }

    /// One exit of the guest, the `exits`-th, at the guest's clock `clock_ns`: its `kind` (a
    /// word of [`kind_words`]), the guest's address `pc`, whether it was in the kernel, and
    /// whether the timer's interrupt was due and not taken.
    pub fn exit(
        &mut self,
        exits: u64,
        clock_ns: u64,
        kind: &'static str,
        pc: u64,
        kernel: bool,
        timer_due: bool,
    ) {
        if !self.counts(exits) {
            return;
        }
        if !self.started {
            self.started = true;
            self.clock0 = clock_ns;
        }
        self.exits += 1;
        *self.kinds.entry(kind).or_insert(0) += 1;
        *self.pcs.entry((pc, kernel)).or_insert(0) += 1;
        self.user += u64::from(!kernel);
        self.timer_due += u64::from(timer_due);
    }

    /// The guest took an interrupt at exit `exits` (`timer`: the timer's).
    pub fn irq(&mut self, exits: u64, timer: bool) {
        if self.counts(exits) {
            self.irqs += 1;
            self.timer_taken += u64::from(timer);
        }
    }

    /// The guest waited idle (WFI, HLT) at exit `exits`.
    pub fn idle(&mut self, exits: u64) {
        if self.counts(exits) {
            self.idle += 1;
        }
    }

    /// The summary of the phase `phase` that ended with the guest's clock at `clock_ns`.
    pub fn summary(&self, phase: &str, clock_ns: u64) -> Summary {
        let mut kinds: Vec<(String, u64)> = self
            .kinds
            .iter()
            .map(|(k, n)| (k.to_string(), *n))
            .collect();
        kinds.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        kinds.truncate(TOP);
        let mut pcs: Vec<Pc> = self
            .pcs
            .iter()
            .map(|((pc, kernel), n)| Pc {
                pc: *pc,
                kernel: *kernel,
                count: *n,
                name: None,
            })
            .collect();
        pcs.sort_by(|a, b| b.count.cmp(&a.count).then(a.pc.cmp(&b.pc)));
        pcs.truncate(TOP);
        Summary {
            phase: phase.to_string(),
            budget: self.budget,
            exits: self.exits,
            clock_ns: if self.started {
                clock_ns.saturating_sub(self.clock0)
            } else {
                0
            },
            timer_due: self.timer_due,
            timer_taken: self.timer_taken,
            irqs: self.irqs,
            idle: self.idle,
            user: self.user,
            kinds,
            pcs,
        }
    }
}

/// One address where the guest made exits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pc {
    pub pc: u64,
    pub kernel: bool,
    pub count: u64,
    /// The host's name of it (`function+0xoff`, or a program), when it has one.
    pub name: Option<String>,
}

/// The two cases a phase that used up its exits is in (see the module documentation).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    Stuck,
    Busy,
}

/// The words a verdict of [`Class::Stuck`] carries after `exit budget exhausted`.
pub const STUCK_WORDS: &str = "(no timer interrupt reached the guest: likely a hydo bug)";

/// The words a verdict of [`Class::Busy`] carries after `exit budget exhausted`.
pub const BUSY_WORDS: &str = "(the guest was busy)";

impl Class {
    /// The words of the verdict after `exit budget exhausted`.
    pub fn verdict_words(self) -> &'static str {
        match self {
            Class::Stuck => STUCK_WORDS,
            Class::Busy => BUSY_WORDS,
        }
    }
}

/// The last part of a phase that used up its exit budget.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Summary {
    pub phase: String,
    pub budget: u64,
    pub exits: u64,
    /// How far the guest's clock moved in the window, in nanoseconds.
    pub clock_ns: u64,
    /// Exits at which the timer's interrupt was due and the guest had not taken it.
    pub timer_due: u64,
    pub timer_taken: u64,
    pub irqs: u64,
    pub idle: u64,
    /// Exits made in user mode.
    pub user: u64,
    /// The most frequent kinds of exit (a word of [`kind_words`]) with their counts.
    pub kinds: Vec<(String, u64)>,
    /// The most frequent addresses.
    pub pcs: Vec<Pc>,
}

/// The words of an exit's kind (the engines' short names in the data line).
pub fn kind_words(kind: &str) -> &str {
    match kind {
        "counter" => "reads of the guest's clock",
        "sysreg" => "other system registers",
        "uart" => "the serial port",
        "gicd" => "the interrupt controller's distributor",
        "gicc" => "the interrupt controller's CPU interface",
        "virtio" => "virtio devices",
        "mmio" => "other device memory",
        "hvc" => "hypervisor calls",
        "wfi" => "idle waits (WFI)",
        "step" => "single steps to an interrupt",
        "pio-serial" => "the serial port",
        "pio-pit" => "the timer chip (PIT)",
        "pio-pic" => "the interrupt controller (PIC)",
        "pio-cmos" => "the CMOS clock",
        "pio-hydo" => "hydo's port",
        "pio" => "other I/O ports",
        "lapic" => "the local APIC",
        "ioapic" => "the I/O APIC",
        "msr" => "model-specific registers",
        "hlt" => "idle waits (HLT)",
        "window" => "interrupt windows",
        // Milestone 491 (tentative number): the hvx engine's kinds
        "tick" => "ticks of the branch clock",
        "cpuid" => "CPUID",
        "rdtsc" => "reads of the TSC (RDTSC)",
        "pause" => "spin-wait pauses (PAUSE)",
        "cr" => "control registers",
        other => other,
    }
}

fn thousands(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn pct(n: u64, of: u64) -> u64 {
    (n * 100).checked_div(of).unwrap_or(0)
}

impl Summary {
    /// Which case the phase is in (see the module documentation).
    pub fn class(&self) -> Class {
        if self.exits == 0 {
            return Class::Busy;
        }
        // fewer than one timer interrupt per STUCK_CLOCK_NS of the clock (a 4 ms tick gives 25)
        let few = self.timer_taken.saturating_mul(STUCK_CLOCK_NS) < self.clock_ns;
        let starved = self.timer_due * 2 >= self.exits;
        // Milestone 491 (tentative number): starved over many exits, whatever the clock did
        let long = self.exits >= STUCK_EXITS && starved && self.timer_taken == 0;
        if long || (self.clock_ns >= STUCK_CLOCK_NS && few && (starved || self.idle == 0)) {
            Class::Stuck
        } else {
            Class::Busy
        }
    }

    /// The data line's words after [`DATA_WORDS`]: `key=value` pairs that [`Summary::parse`]
    /// reads back.
    pub fn data(&self) -> String {
        let kinds: Vec<String> = self.kinds.iter().map(|(k, n)| format!("{k}:{n}")).collect();
        let pcs: Vec<String> = self
            .pcs
            .iter()
            .map(|p| {
                format!(
                    "{}:{:x}:{}",
                    if p.kernel { "k" } else { "u" },
                    p.pc,
                    p.count
                )
            })
            .collect();
        format!(
            "phase={} budget={} exits={} clock_ns={} timer_due={} timer_taken={} irqs={} idle={} \
             user={} kinds={} pcs={} class={}",
            self.phase,
            self.budget,
            self.exits,
            self.clock_ns,
            self.timer_due,
            self.timer_taken,
            self.irqs,
            self.idle,
            self.user,
            kinds.join(","),
            pcs.join(","),
            match self.class() {
                Class::Stuck => "stuck",
                Class::Busy => "busy",
            }
        )
    }

    /// The engine's data line: `<engine>: exit budget data: ...`.
    pub fn data_line(&self, e: Engine) -> String {
        format!("{}: {DATA_WORDS}{}", e.name, self.data())
    }

    /// Reads [`Summary::data`] back (the words after [`DATA_WORDS`]); None when they are not a
    /// summary.
    pub fn parse(data: &str) -> Option<Summary> {
        let mut s = Summary::default();
        let mut seen = 0;
        for w in data.split_whitespace() {
            let (k, v) = w.split_once('=')?;
            let n = || v.parse::<u64>().ok();
            match k {
                "phase" => s.phase = v.to_string(),
                "budget" => s.budget = n()?,
                "exits" => s.exits = n()?,
                "clock_ns" => s.clock_ns = n()?,
                "timer_due" => s.timer_due = n()?,
                "timer_taken" => s.timer_taken = n()?,
                "irqs" => s.irqs = n()?,
                "idle" => s.idle = n()?,
                "user" => s.user = n()?,
                "kinds" => {
                    for p in v.split(',').filter(|p| !p.is_empty()) {
                        let (k, c) = p.rsplit_once(':')?;
                        s.kinds.push((k.to_string(), c.parse().ok()?));
                    }
                }
                "pcs" => {
                    for p in v.split(',').filter(|p| !p.is_empty()) {
                        let mut f = p.split(':');
                        let (m, a, c) = (f.next()?, f.next()?, f.next()?);
                        s.pcs.push(Pc {
                            pc: u64::from_str_radix(a, 16).ok()?,
                            kernel: m == "k",
                            count: c.parse().ok()?,
                            name: None,
                        });
                    }
                }
                _ => continue,
            }
            seen += 1;
        }
        (seen >= 3).then_some(s)
    }

    /// The last data line of an engine's diagnostics `text`, read back.
    pub fn find(text: &str) -> Option<Summary> {
        text.lines()
            .rev()
            .find_map(|l| l.split_once(DATA_WORDS).map(|(_, d)| d))
            .and_then(Summary::parse)
    }

    /// Where the exits came from, in words: the kinds and the addresses with their counts.
    pub fn sources(&self) -> String {
        let kinds: Vec<String> = self
            .kinds
            .iter()
            .map(|(k, n)| format!("{} {}", kind_words(k), thousands(*n)))
            .collect();
        let pcs: Vec<String> = self
            .pcs
            .iter()
            .map(|p| {
                let at = match &p.name {
                    Some(n) => format!("{n} ({:#x})", p.pc),
                    None => format!("{:#x}", p.pc),
                };
                format!(
                    "{} mode at {at} {}",
                    if p.kernel { "kernel" } else { "user" },
                    thousands(p.count)
                )
            })
            .collect();
        format!(
            "exits by kind: {}; by address: {}",
            if kinds.is_empty() {
                "none".to_string()
            } else {
                kinds.join(", ")
            },
            if pcs.is_empty() {
                "none".to_string()
            } else {
                pcs.join(", ")
            }
        )
    }

    /// What the window measured, in words.
    pub fn measured(&self) -> String {
        format!(
            "in the last {} of its {} exits the guest's clock moved {:.3} s, the guest took {} \
             timer interrupts ({} interrupts in all) and waited idle {} times, {}% of the exits \
             were in user mode, and the timer's interrupt was due and not taken at {}% of them",
            thousands(self.exits),
            thousands(self.budget),
            self.clock_ns as f64 / 1e9,
            thousands(self.timer_taken),
            thousands(self.irqs),
            thousands(self.idle),
            pct(self.user, self.exits),
            pct(self.timer_due, self.exits),
        )
    }

    /// What the class means and what to do, for engine `e`.
    pub fn advice(&self, e: Engine) -> String {
        if e == HVX {
            return self.host_time_advice();
        }
        match self.class() {
            Class::Stuck => format!(
                "no timer interrupt reached the guest, so the guest made no progress: an engine's \
                 or a device's loop, likely a hydo bug. A larger {} does not help. Please report \
                 it with `hydo version`, the run directory's result.json, engine.log and \
                 stacks-at-end.json, and the schedule",
                e.setting
            ),
            Class::Busy => format!(
                "the guest took its timer interrupts, so it was busy, and the {} phase needs more \
                 exits than {}. Run it again with {}={} (twice as many); up to 4 times the \
                 default ({}) is reasonable, and each 50,000,000 exits take minutes of host time. \
                 If the phase runs out of 4 times the default too, the guest loops: the addresses \
                 of its last exits say where",
                self.phase,
                thousands(self.budget),
                e.setting,
                self.budget.max(1) * 2,
                thousands(4 * DEFAULT_BUDGET),
            ),
        }
    }

    /// Milestone 491 (tentative number): [`Summary::advice`] for the hvx engine, whose limit of
    /// a phase is host time.
    fn host_time_advice(&self) -> String {
        match self.class() {
            Class::Stuck => format!(
                "no timer interrupt reached the guest, so the guest made no progress: the \
                 module's or a device's loop, likely a hydo bug. More host time does not help. \
                 Please report it with `hydo version`, the run directory's result.json, \
                 engine.log and stacks-at-end.json, and the schedule ({} names the module's \
                 time limit)",
                HVX.setting
            ),
            Class::Busy => format!(
                "{}, and the {} phase did not end in its host time. If the system needs longer, \
                 give more with --run-limit SECS ({}); if it does not, the guest's programs \
                 loop: the addresses of its last exits say where",
                if self.timer_taken == 0 {
                    // Milestone 491: a clock that moved too little to judge (an early boot)
                    format!(
                        "the guest's clock moved {:.3} s in its last exits, too little to tell a \
                         starved timer from work",
                        self.clock_ns as f64 / 1e9
                    )
                } else {
                    "the guest took its timer interrupts, so it was busy".to_string()
                },
                self.phase,
                HVX.setting
            ),
        }
    }

    /// The engine's human line: `<engine>: exit budget: ...`.
    pub fn line(&self, e: Engine) -> String {
        if e == HVX {
            return format!(
                "{}: {LINE_WORDS}the {} phase ran out of its host time after {} exits: {}; {}. \
                 {}",
                e.name,
                self.phase,
                thousands(self.budget),
                self.measured(),
                self.sources(),
                self.advice(e)
            );
        }
        format!(
            "{}: {LINE_WORDS}the {} phase used up its {} exits: {}; {}. {}",
            e.name,
            self.phase,
            thousands(self.budget),
            self.measured(),
            self.sources(),
            self.advice(e)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(budget: u64) -> Window {
        let mut w = Window::default();
        w.begin(1000, 1000 + budget);
        w
    }

    /// The window counts the last tenth of the budget, at most [`WINDOW_MAX`] exits, and
    /// nothing before.
    #[test]
    fn the_window_is_the_last_part_of_the_phase() {
        assert_eq!(window_len(50_000_000), WINDOW_MAX);
        assert_eq!(window_len(2_000_000), 200_000);
        assert_eq!(window_len(5), 1);
        let w = window(2_000_000);
        assert!(!w.counts(1000 + 1_800_000));
        assert!(w.counts(1000 + 1_800_001));
        assert!(w.counts(1000 + 2_000_000));
        // a window that never began counts nothing
        assert!(!Window::default().counts(5));
    }

    /// Milestone 459's hang: every exit a read of the counter in the kernel with the timer's
    /// interrupt due and not taken.
    #[test]
    fn a_starved_timer_is_stuck() {
        let mut w = window(1_000_000);
        for x in 1001..=1_001_000 {
            w.exit(x, x * 2667, "counter", 0xffffffc080406a18, true, true);
        }
        let s = w.summary("workload", 1_001_000 * 2667);
        assert_eq!(s.exits, 100_000);
        assert_eq!(s.class(), Class::Stuck);
        assert_eq!(s.kinds, vec![("counter".to_string(), 100_000)]);
        let back = Summary::parse(&s.data()).unwrap();
        assert_eq!(back, s);
        let l = s.line(HVM);
        assert!(l.starts_with("hydo-hvm: exit budget: the workload phase used up its 1,000,000 exits: in the last 100,000 of its 1,000,000 exits"), "{l}");
        assert!(
            l.contains("likely a hydo bug") && l.contains("HVM_RUN_EXITS"),
            "{l}"
        );
        assert!(
            l.contains("kernel mode at 0xffffffc080406a18 100,000"),
            "{l}"
        );
        // a short window whose clock hardly moved is not judged stuck
        let mut w = window(100);
        for x in 1001..=1100 {
            w.exit(x, x * 2667, "counter", 0xffffffc080406a18, true, true);
        }
        assert_eq!(w.summary("workload", 1100 * 2667).class(), Class::Busy);
    }

    /// Fewer than one timer interrupt per 100 ms of the clock and no idle wait is stuck, even
    /// when the timer was not due at the exits; a guest that waited idle is not.
    #[test]
    fn no_tick_for_a_long_time_is_stuck() {
        let mut w = window(1_000_000);
        for x in 900_001..=1_001_000 {
            w.exit(x, x * 2667, "uart", 0x10, true, false);
        }
        let s = w.summary("boot", 1_001_000 * 2667);
        assert!(s.clock_ns >= STUCK_CLOCK_NS, "{}", s.clock_ns);
        assert_eq!(s.class(), Class::Stuck);
        let mut w2 = w.clone();
        w2.idle(1_000_500);
        assert_eq!(w2.summary("boot", 1_001_000 * 2667).class(), Class::Busy);
        // one tick in 267 ms is fewer than one per 100 ms: still stuck
        let mut w3 = w.clone();
        w3.irq(1_000_500, true);
        assert_eq!(w3.summary("boot", 1_001_000 * 2667).class(), Class::Stuck);
        // a tick every 4 ms (1,500 exits) is busy
        let mut w4 = w;
        for x in (901_500..=1_001_000).step_by(1500) {
            w4.irq(x, true);
        }
        assert_eq!(w4.summary("boot", 1_001_000 * 2667).class(), Class::Busy);
    }

    /// A guest that takes its ticks is busy, and the advice names the setting and the double.
    #[test]
    fn a_ticking_guest_is_busy() {
        let mut w = window(50_000_000);
        for x in 49_000_001..=50_001_000u64 {
            let user = x % 3 == 0;
            w.exit(
                x,
                x * 2667,
                if user { "virtio" } else { "counter" },
                x % 7,
                !user,
                x % 1500 == 0,
            );
            if x % 1500 == 0 {
                w.irq(x, true);
            }
        }
        let s = w.summary("boot", 50_001_000 * 2667);
        assert_eq!(s.class(), Class::Busy);
        assert_eq!(s.pcs.len(), 5);
        let l = s.line(KVM);
        assert!(
            l.contains("HYDO_KVM_RUN_EXITS=100000000 (twice as many)"),
            "{l}"
        );
        assert!(l.contains("took 667 timer interrupts"), "{l}");
        assert_eq!(
            Summary::find(&format!("x\n{}\ny\n", s.data_line(KVM))),
            Some(s)
        );
    }

    /// Milestone 491 (tentative number): the hvx engine's line and advice speak of host time.
    #[test]
    fn the_hvx_line_speaks_of_host_time() {
        let mut w = window(1_000_000);
        for x in 900_001..=1_001_000 {
            w.exit(x, x * 2667, "tick", 0xffffffff81000000, true, true);
        }
        let s = w.summary("workload", 1_001_000 * 2667);
        assert_eq!(s.class(), Class::Stuck);
        let l = s.line(HVX);
        assert!(l.starts_with("hydo-hvx: exit budget: the workload phase ran out of its host time after 1,000,000 exits: "), "{l}");
        assert!(
            l.contains("likely a hydo bug") && l.contains("More host time does not help"),
            "{l}"
        );
        assert!(l.contains("ticks of the branch clock 100,000"), "{l}");
        assert!(
            !l.contains("HVX_EXPLORE_WALL_SECS=") && !l.contains("HVM_RUN_EXITS"),
            "{l}"
        );
        let mut b = s.clone();
        b.timer_taken = 1000;
        assert_eq!(b.class(), Class::Busy);
        // a PAUSE loop with the timer's interrupt held back: little clock, many starved exits
        let mut p = Summary {
            phase: "boot".into(),
            exits: 3_380_832,
            clock_ns: 12_000_000,
            timer_due: 3_380_832,
            ..Summary::default()
        };
        assert_eq!(p.class(), Class::Stuck);
        p.timer_taken = 1;
        assert_eq!(p.class(), Class::Busy);
        p.timer_taken = 0;
        p.exits = STUCK_EXITS - 1;
        p.timer_due = p.exits;
        assert_eq!(p.class(), Class::Busy);
        assert!(
            b.advice(HVX).contains("--run-limit SECS"),
            "{}",
            b.advice(HVX)
        );
        assert_eq!(Summary::find(&s.data_line(HVX)), Some(s));
    }

    #[test]
    fn text_that_is_no_summary_reads_as_none() {
        assert_eq!(Summary::parse("hello world"), None);
        assert_eq!(Summary::find("hydo-hvm: SPIN: x"), None);
        assert_eq!(thousands(1234567), "1,234,567");
        assert_eq!(thousands(12), "12");
    }
}
