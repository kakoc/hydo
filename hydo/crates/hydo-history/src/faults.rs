//! The faults of a run as the host's checks see them (Milestone 415, `guest.faults_file: true`).
//!
//! With the key, the host controller writes one line for every fault it made and for every end
//! of one into the guest file `$HYDO_FAULTS`, and prints the same line on the console as
//! `HYDO-FAULT <line>`. A line is `<kind> <target>` and then `<field>=<value>` words: `boot`,
//! where the fault was made (`step`, `timer_ms`, `reaction`, `at`), what it did (`change_ms`,
//! `offset_ms`, `drift_ppm`, `how`, `version`, `netem`, ...), and the guest's clocks just before
//! and just after it (`wall_before_ms`, `up_before_ms`, `wall_after_ms`, `up_after_ms`; `-` when
//! the agent could not read them). The first boot's console has its lines; after a power cut the
//! recovery boot's console has the cut's line, so the consoles in order give the whole list.
//!
//! ```
//! let console = "hydo-ob: KILLED kv before step 1\n\
//!     HYDO-FAULT kill kv boot=1 step=1 wall_before_ms=1767225612000 up_before_ms=9000 \
//!     wall_after_ms=1767225612004 up_after_ms=9004\n";
//! let f = hydo_history::faults::of_sources(&[("s1", console)]);
//! assert_eq!(f.len(), 1);
//! assert_eq!((f[0].kind.as_str(), f[0].target.as_str()), ("kill", "kv"));
//! assert_eq!(f[0].int("step"), Some(1));
//! assert_eq!(f[0].int("wall_after_ms"), Some(1767225612004));
//! ```

/// The console record's prefix.
pub const RECORD: &str = "HYDO-FAULT";

/// One line of `$HYDO_FAULTS`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fault {
    /// `kill`, `stop`, `restart`, `pause`, `resume`, `clock`, `power-loss`, `corrupt`, `network`,
    /// `oneway`, `heal`, `link-cut`, `link-up`, `upgrade`, `rollback`, `remove`, `add`, `cut`.
    pub kind: String,
    /// The service, `guest` (the guest's clock, a power cut), `disk` (the engine's power cut of
    /// the data disk), `workload/<threads>`, or a network fault's targets.
    pub target: String,
    /// The `<field>=<value>` words, in order.
    pub fields: Vec<(String, String)>,
}

impl Fault {
    /// A field's value (None when the line has no such field).
    pub fn get(&self, k: &str) -> Option<&str> {
        self.fields
            .iter()
            .find(|(n, _)| n == k)
            .map(|(_, v)| v.as_str())
    }

    /// A field's value as a whole number (None for a missing field and for `-`).
    pub fn int(&self, k: &str) -> Option<i64> {
        self.get(k).and_then(|v| v.parse().ok())
    }
}

/// One line of the file (without the console prefix); None for a line that is not a record.
pub fn parse_line(line: &str) -> Option<Fault> {
    let mut words = line.split_whitespace();
    let kind = words.next()?.to_string();
    let target = words.next()?.to_string();
    let mut fields = Vec::new();
    for w in words {
        let (k, v) = w.split_once('=')?;
        fields.push((k.to_string(), v.to_string()));
    }
    Some(Fault {
        kind,
        target,
        fields,
    })
}

/// The records of a run's consoles, in the order of the consoles and of their lines.
pub fn of_sources<S: AsRef<str>, T: AsRef<str>>(sources: &[(S, T)]) -> Vec<Fault> {
    sources
        .iter()
        .flat_map(|(_, text)| {
            text.as_ref()
                .lines()
                .filter_map(|l| l.strip_prefix(RECORD)?.strip_prefix(' '))
                .filter_map(parse_line)
                .collect::<Vec<_>>()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_consoles_in_order_give_the_whole_list() {
        let first = "HYDO-FAULT kill kv boot=1 step=1 wall_before_ms=10 up_before_ms=1 wall_after_ms=11 up_after_ms=2\n\
                     HYDO-FAULTY not a record\n\
                     hydo-explore-faults-cut: cut guest boot=1 step=3 wall_before_ms=20 up_before_ms=9\n";
        let rec = "HYDO-FAULT cut guest boot=1 step=3 wall_before_ms=20 up_before_ms=9 wall_after_ms=5020 up_after_ms=700\n";
        let f = of_sources(&[("s1", first), ("s1.recovery", rec)]);
        assert_eq!(
            f.iter().map(|f| f.kind.as_str()).collect::<Vec<_>>(),
            ["kill", "cut"]
        );
        assert_eq!(f[1].int("wall_after_ms"), Some(5020));
        assert_eq!(f[1].get("step"), Some("3"));
        assert_eq!(f[1].int("nothing"), None);
    }

    #[test]
    fn an_unread_clock_is_no_number() {
        let f = parse_line("kill kv boot=1 wall_before_ms=- up_before_ms=-").unwrap();
        assert_eq!(f.get("wall_before_ms"), Some("-"));
        assert_eq!(f.int("wall_before_ms"), None);
        assert_eq!(parse_line("kill"), None);
        assert_eq!(parse_line("kill kv step"), None);
    }
}
