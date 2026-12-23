//! RECOVERY-INPUTS: what a power cut hands to the recovery conversation.
//!
//! In a shell image the guest prints `hydo-explore-acked:` and `hydo-explore-failed:` lines, and
//! the engine copies them into the recovery boot's `oracle` command (3,584 bytes at most, M89).
//! The extensions carry more in that line as tokens among the ids: `clock=<epoch>`
//! (hydo-init-clock.sh) and the fake world's `w:` records (hydo-init-fakes.sh). Under host
//! control the run's controller keeps these values itself and hands them over as one
//! [`RecoveryInputs`]: [`super::ScheduleController::recovery_inputs`] after the run ended with
//! [`crate::Ending::PowerCut`], and [`super::ScheduleController::recovery_from`] for the recovery
//! conversation, which writes the ids into the recovery VM's files itself. The engine only has to
//! cut the power, keep the flushed data disk and resume S0 (step C1); nothing has to fit in one
//! console line.
//!
//! A carried value is a field here, never a token among the ids: `acked` and `failed` hold ids
//! only. The fake world's records (M125) are `world`, as in [`crate::Ending::PowerCut`].

/// The recovery conversation's inputs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RecoveryInputs {
    /// The acknowledged ids, in the order of the first boot's acked file.
    pub acked: Vec<String>,
    /// The ids whose last outcome was a definite failure, in `sort -n` order.
    pub failed: Vec<String>,
    /// `guest.clock_after_cut`: the first boot's realtime clock at the cut, seconds since 1970
    /// (None without the feature, or when the clock could not be read: the recovery boot then
    /// starts from guest.clock_start, as hydo-init-clock.sh does for a missing token).
    pub clock: Option<i64>,
    /// `fakes:`/`proxies:`: the fake world's records the first boot carried (`w:` lines, the
    /// `world` of [`crate::Ending::PowerCut`]; empty without a world).
    pub world: Vec<String>,
    /// `guest.outcomes_after_cut: true`: the last outcome of every id of the first boot's
    /// `$HYDO_OUTCOMES`, as `<id> <outcome>` lines, which the recovery boot's `$HYDO_OUTCOMES`
    /// starts with (empty without the key: that file starts empty, as before it).
    pub outcomes: Vec<String>,
    /// Milestone 238: the version each service a switch (`U=`) moved ran at the cut, as
    /// (service, version); the recovery boot starts them on it (empty without `U=`).
    pub versions: Vec<(String, String)>,
    /// Milestone 415, `guest.faults_file: true`: the first boot's lines of `$HYDO_FAULTS`, which
    /// the recovery boot's file starts with, and the first half of the cut's own line (its
    /// `before` times), which the recovery boot completes (schedule/faultlog.rs). Empty and None
    /// without the key.
    pub faults: Vec<String>,
    pub cut: Option<String>,
    /// Milestone 528 (tentative number): the files of the run's folder that the plan names
    /// (`Plan::carry`), as (path in the folder, text) at the cut, which the recovery boot writes
    /// back before its services start (empty without names; schedule/carry.rs).
    pub files: Vec<(String, String)>,
}

/// The words of a `hydo-explore-versions:` line (`svc=version ...`) as (service, version).
pub fn versions_of_words(words: &str) -> Vec<(String, String)> {
    words
        .split_whitespace()
        .filter_map(|w| w.split_once('='))
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect()
}

impl RecoveryInputs {
    /// The inputs a run's transcript hands over: the ids and the world of its power-cut ending,
    /// and the first boot's clock from its acked report line (`clock=<epoch>`, which only
    /// hydo-init-clock.sh's path writes). The same as the run controller's
    /// [`super::ScheduleController::recovery_inputs`], also for a run typed again from its
    /// transcript (`hydo repro --transcript`), where no policy ran. None without a power cut.
    pub fn from_transcript(t: &crate::Transcript) -> Option<RecoveryInputs> {
        let crate::Ending::PowerCut {
            acked,
            failed,
            world,
            outcomes,
        } = t.ending()?
        else {
            return None;
        };
        let clock = t
            .records
            .iter()
            .filter_map(|r| match r {
                crate::Record::Report { line, .. } => line.strip_prefix("hydo-explore-acked:"),
                _ => None,
            })
            .next_back()
            .and_then(|l| {
                l.split_whitespace()
                    .filter_map(|w| w.strip_prefix("clock="))
                    .next_back()
            })
            .and_then(|c| c.parse().ok());
        // Milestone 238: the last versions line of the run (none without U=)
        let versions = t
            .records
            .iter()
            .filter_map(|r| match r {
                crate::Record::Report { line, .. } => {
                    line.strip_prefix(super::upgrade::VERSIONS_PREFIX)
                }
                _ => None,
            })
            .next_back()
            .map(versions_of_words)
            .unwrap_or_default();
        // Milestone 415: the run's fault records and its cut's first half (none without the key)
        let (faults, cut) = super::faultlog::of_transcript(t);
        // Milestone 528 (tentative number): the run folder's files (none without the line)
        let files = super::carry::of_transcript(t);
        Some(RecoveryInputs {
            acked: acked.clone(),
            failed: failed.clone(),
            clock,
            world: world.clone(),
            outcomes: outcomes.clone(),
            versions,
            faults,
            cut,
            files,
        })
    }
}

/// The values a recovery conversation is given besides the ids.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Carried {
    pub clock: Option<i64>,
    /// `guest.outcomes_after_cut`: the first boot's last outcomes (`<id> <outcome>` lines).
    pub outcomes: Vec<String>,
    /// Milestone 415: the first boot's fault records and its cut's first half.
    pub faults: Vec<String>,
    pub cut: Option<String>,
    /// Milestone 528 (tentative number): the run folder's files that the cut carried.
    pub files: Vec<(String, String)>,
}
