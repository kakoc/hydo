//! `hydo <command> --help` (and `-h`) for the commands whose own argument handling has no help:
//! the answer comes before anything else the command does, so it needs no image, no project, no
//! recorded run and no engine. Before M210 `hydo explore --help` looked for an image and
//! stopped without one, `hydo doctor --help` checked the machine, `hydo report --help` read
//! `--help` as a directory, `hydo repro --help` printed `hydo run`'s usage, and `hydo build
//! --help` in a project built it. The commands with a help of their own (run, explain, diff,
//! inspect, ci, sql-gen, setup, migrate, errors, check-history, guide, skill, init) keep it.

use crate::runs::{DEVICE_HELP, RUN_OPTS_HELP};

/// Whether `args` (the words after the command) ask for its help. The words after `--` belong
/// to a program the command starts (`hydo inspect exec DIR -- ls --help`).
pub fn asked(args: &[String]) -> bool {
    args.iter()
        .take_while(|a| *a != "--")
        .any(|a| a == "-h" || a == "--help")
}

/// The commands with sub-commands whose own help covers them all: `hydo errors list --help`,
/// `hydo inspect logs --help`, `hydo ci compare --help`, `hydo skill install --help` and
/// `hydo check-history DIR --help` print it. (`hydo skill update --help` and `hydo ci run
/// --help` are answered by their own code.)
pub const WITH_SUBCOMMANDS: &[&str] =
    &["errors", "inspect", "ci", "skill", "check-history", "perf"];

/// The help of `cmd`, for the commands this module answers; None for the others.
pub fn of(cmd: &str, linux: bool) -> Option<String> {
    let img = if linux {
        "the one *-disk.img"
    } else {
        "the one *-arm64.cpio.gz"
    };
    let backend = if linux { " [--backend hvx|kvm]" } else { "" };
    let device = if linux {
        format!(" [--device PATH]\n{DEVICE_HELP}")
    } else {
        String::new()
    };
    let text = match cmd {
        "explore" => format!(
            "usage: hydo explore [IMG] [--image IMG] [--seeds 1-20] [--strategy random|swarm|swarm-pos|process|races]
                    [--workers N] [--out DIR] [--json]{backend} [any other explorer option]{device}
  generates schedules from seeds, runs each from a fresh boot, runs every failure again to check
  that it reproduces, and shrinks it to the fewest faults that still cause it.
  IMG defaults to {img} that `hydo build` wrote in ./hydo-out (or ./.hydo); --set KEY=VALUE
  takes the image built with that build parameter (`hydo build --set`). A test program
  (workload.kind: test) on one vCPU gets --preempt --timing when no option varies its timing.
  --strategy races draws no fault: it makes concurrent requests meet (lockstep slots on the
  services' ports, `hydo guide races`), to find races between requests that come at once.
  --races-every N makes every N-th seed of the strategy random such a seed; an image built at
  the fingerprint epoch 12 or later does so for every 4th seed, and --races-every 0 turns it off.
  --leaks[=N] reads each service's threads, sockets, open files and memory after every N
  commands, and fails a run whose counts grow with the commands (`hydo guide leaks`).
  An image built at the fingerprint epoch 10 or later draws pauses, clock jumps and one-way
  network faults with every strategy; --no-new-faults leaves them out of random and swarm.
  --run-limit SECS ends a run phase after that much host time (hvx: default 900; KVM and the
  Mac engine: default 7200).
  Without --out the results go to hydo-out/explore; without --seeds, --schedule or --sweep the
  seeds are 1-20; without --workers the pool is sized from the machine and the image.
  In a terminal it ends with how many runs failed and in how many ways, those with a working
  disk first and those only with a failing disk after them. When its output is not a
  terminal, or with --json, it ends with the summary as one JSON line and the report's path
  instead. `hydo report` prints the problems it found, `hydo repro hydo-out/explore` runs every failure again, and
  `hydo save hydo-out/explore` keeps the minimal schedules as regressions.
  It writes its report as soon as the first runs and their re-runs are done, before it shrinks:
  each problem then shows its failing run and is marked not shrunk yet. It writes the report again
  as each shrink ends, so a stopped exploration keeps a complete report. --shrink-later shrinks
  nothing; `hydo shrink <explore dir> --problem N` shrinks one problem later. `hydo guide faults`
  lists the fault kinds. --record-findings records the findings in the findings store at the
  end ($HYDO_FINDINGS_STORE or ~/.hydo/findings; `hydo findings --help`).
  --fail-on new[,reappeared,present] fails the exploration (exit status 1) when it found a
  problem in one of these states against the project's known findings: new is in neither
  hydo/known-findings.yaml nor the findings store, present is open in the store, reappeared was
  recorded fixed there. An accepted finding never fails. A finding seen only with a failing disk
  (disk errors, a disk that throws away writes, damaged disk blocks or files) does not fail it
  unless --fail-on-failing-disk is given too. It is decided before --record-findings records this
  exploration. With --schedule it is refused: `hydo run` judges one schedule.
  The exit status is 0 when the exploration ran, whatever it found, 1 when --fail-on found a
  problem, 2 for a wrong option or when the explorer stopped after it had run schedules, 5 when
  it refused before any schedule, and 6 when the run of --first-run did not pass.
  With --reactive-at a seed is one cell of its grid: seed k runs cell k, and without --seeds the
  seeds are the grid's. --seeds 1-3 runs the grid's first three cells; seeds past the grid run it
  again with each seed's composition, so a grid of G cells runs R times with --seeds 1-<R*G>.
  `hydo explore --configs [MANIFEST]` explores each combination of the values the manifest's
  configs: lists, one image each, and says which settings fail under which faults
  (`hydo explore --configs --help`).

The explorer's options (hydo explore passes them on; --image and --out have the defaults above):
{}",
            explorer_options()
        ),
        "repro" => format!(
            "usage: hydo repro <run dir | explore dir>{backend}
       hydo repro [IMG] \"<schedule>\" [--image IMG] [--out DIR] [--vcpus N] [--turn-margin N]
       hydo repro --regressions [IMG]
       hydo repro --transcript <control.jsonl> [--image IMG] [--out DIR]
  runs a recorded run, or every failure of an exploration, again from a fresh boot and compares
  the fingerprints (across engines or fingerprint epochs, the verdicts). It uses the engine that
  recorded the run unless --backend names one. The exit status is 0 when every run came out the
  same, 1 when a run did not, and 2 when hydo could not run them.
  With a schedule it is `hydo run` (`hydo run --help`), with the exit status of the verdict. --regressions replays the saved
  regressions that `hydo build` wrote beside the image (IMG.regressions.json, from
  hydo/regressions/; an image built before the fingerprint epoch 4 carries them). --transcript types an agent image's recorded
  run (its control.jsonl) again.
{RUN_OPTS_HELP}"
        ),
        "onboard" => crate::onboard::HELP.to_string(),
        "rules" => crate::rules::HELP.to_string(),
        "perf" => crate::perf::HELP.to_string(),
        "stats" => crate::stats::HELP.to_string(),
        "findings" => crate::findings::HELP.trim_end().to_string(),
        "save" => "usage: hydo save <explore dir> [--to hydo/regressions]
  saves the minimal schedules of an exploration as regressions, one file each in the --to
  directory (default hydo/regressions, or regressions inside the hydo/ folder). `hydo build`
  writes them beside the image (not into it, so a saved regression leaves the image's bytes
  alone), and `hydo repro --regressions` replays them. When the project's manifest has
  `params:`, each file gets a `# params: name=value` line with the values the exploration's
  image was built with, the defaults too, so that `hydo repro --regressions` leaves it out on an
  image built with other values (`hydo build --set`). A finding whose file name is taken by another
  finding gets the next free name (`<name>-2.schedule`); a finding saved before is kept."
            .to_string(),
        "shrink" => "usage: hydo shrink <explore dir> --problem N
       hydo shrink <explore dir> --all
       hydo shrink <explore dir> --list
       hydo shrink <explore dir> --fold DIR...
  shrinks a problem that the exploration reported before its shrink: one explored with
  `hydo explore --shrink-later`, or one stopped while it shrank. N is the problem's number in
  `hydo report`. It uses the explorer's shrinker with the engine and the options of the
  exploration's command line, so run it where the exploration ran. The minimal schedule goes
  into the same folder: exploration.json, report.md and events.jsonl. --all shrinks every
  problem that waits. `hydo save` then keeps the minimal schedule as a regression.
  The folder may be a merged exploration (`hydo explore --merge`) whose parts explored with
  --shrink-later: each problem of the merged list then shrinks once, not once per part.
  --list prints the numbers of the problems that wait, one per line, and each error kind of
  the services' error lines as kind-<signature>, which --problem takes too. --fold DIR...
  puts into the folder the shrinks made in copies of it, each copy shrunk apart (one machine
  per problem); the folder then equals one that shrank every problem in one call."
            .to_string(),
        "report" => "usage: hydo report [DIR] [--details]
       hydo report DIR DIR... [--html [-o FILE]]
       hydo report --paths [DIR] [--against DIR]
       hydo report --html [DIR] [-o FILE] [--against RUN_DIR] [--diff DIFF]
       hydo report --video RUN_DIR [-o FILE.mp4] [--captions FILE] [--link URL] [--still S:FILE.png]
  prints the problems an exploration found (DIR's exploration.json): for each, what happens,
  whether it is a bug, and the command that shows it again; then what held and what to run
  next. --details prints the technical report instead (DIR/report.md's text: classes,
  signatures, minimal schedules, fingerprints and the property table). For a run (DIR's
  result.json) it prints the run's summary; while an exploration still runs, how far it has
  got. DIR defaults to hydo-out/explore.
  Several DIRs, explorations of one image with different options, give one list of their
  problems: each once, with every exploration and seed that showed it.
  --paths prints which error paths of the programs ran (an image built with `error_paths:
  true`): the places only runs with faults reached, the places the workload reaches by itself,
  and the places never reached, by function. --against DIR leaves out of the first list what
  another exploration reached, such as one made with `hydo explore --no-faults`.
  --live serves a page on 127.0.0.1 (port 8394, or --port N) with the map of the programs' code
  (an image built with `all_functions: true`): each function by module and file, coloured by
  whether a run without a fault reached it, only runs under faults, or none, with the runs in
  seed order and the curve of functions reached. --against DIR counts what the runs of DIR (an
  exploration made with `hydo explore --no-faults`) reached as reached without a fault. `hydo
  explore --live` serves it while the exploration runs. Ctrl-C stops it. --showcase serves a
  dark page for people new to hydo instead: the map and the flow of calls from the program's
  entry points, the runs with their faults, and each bug in one sentence with the command that
  replays it. --routes DIR (`hydo explore --live-routes DIR`) names the flow's entry points by
  the routes of the sources in DIR, as `hydo rules scan --kind writes` lists them. Several
  DIRs of one image play one after another, as one recording. --notes FILE names what the runs
  cannot say: a list `notes:`, each with a `check:`, a text of the `schedule:` or a `seed:`, and
  `kind: new | reported | known | documented` with its `issue: owner/repo#N`, or `leave_out:
  true` with its `why:`. The banner calls a documented failure a documented limit, not a bug.
  --html writes it as one web page instead (FILE, default DIR/report.html), for a run, an
  exploration or a `hydo ci run` output directory: each failure with its minimal schedule and
  the command that replays it, the failing run's timeline, where it first differs from a
  passing run (--against, --diff, or the exploration's shrink runs), and the property table.
  The page loads nothing, so it opens from disk and can be attached to an issue.
  --video makes an MP4 video of one run of a walk whose image was built with
  `browser.explore.film: full` (FILE, default RUN_DIR/video.mp4): the walk's actions on the run's
  own screenshots with a pointer and a caption each, the fault, the pages after the restart with
  the failure boxed, and the replay command. --captions FILE chooses the lines and replaces the
  words (`hydo guide web-apps`), --link URL adds a link to the end card, and --still writes the
  frame at S seconds. It needs Google Chrome or Chromium and ffmpeg (HYDO_CHROME, HYDO_FFMPEG)."
            .to_string(),
        "doctor" if linux => "usage: hydo doctor [--backend kvm]
  checks this machine and the installation for the hvx engine: the CPU, the kernel module and
  its device, and the release's files. With --backend kvm it checks them for the KVM engine,
  among them whether this user can open /dev/kvm. It prints what it found, runs no guest and
  fetches nothing. The exit status is 1 when a check failed."
            .to_string(),
        "doctor" => "usage: hydo doctor
  checks this Mac and the installation, and prints what it found. It runs no guest and fetches
  nothing. The exit status is 1 when a check failed."
            .to_string(),
        "build" => format!(
            "usage: hydo build [hydo.yaml] [--out DIR] [--set KEY=VALUE ...] [--check] [--full]
  compiles the project file into a guest image ({}). Without a file it uses ./hydo/hydo.yaml.
  The image goes to --out DIR, by default ./.hydo for a file in a hydo/ folder and ./hydo-out
  otherwise. A build with --set values other than the file's own goes into the folder
  params-<key>-<value> there, so each variant keeps its image; `hydo run --set KEY=VALUE` and
  `hydo explore --set KEY=VALUE` take it.
  --set KEY=VALUE  sets one key of the project file for this build (repeat it for more)
  --check          checks the project file and its commands, and builds nothing
  --full           builds every part of an image with client.partition: true, also when only
                   the client's files changed
  `hydo guide workflow` describes the hydo/ folder.",
            if linux {
                "an x86_64 *-disk.img"
            } else {
                "an arm64 *-arm64.cpio.gz and its data disk"
            }
        ),
        "compose" => "usage: hydo compose <docker-compose.yaml> [--out hydo.yaml] [--images-dir DIR] [--env-file F]
                    [--profile P] [--use-env] [--no-resolve] [--lock FILE] [--no-build] [--docker CLI]
                    [--from-docker]
  writes a hydo.yaml from a Docker Compose file: its services, their images and how they start.
  It builds the image of a service with build: with Docker and pins it in the lock file
  (--no-build leaves that to fetch-images.sh). --from-docker saves an image whose registry
  refuses or does not answer from the local Docker and pins it. `hydo guide services` describes
  the result."
            .to_string(),
        "k8s" => hydo_compose::k8s::USAGE.to_string(),
        "fuzz" => hydo_contracts::fuzz::USAGE.to_string(),
        "fake" => hydo_compose::openapi::USAGE.to_string(),
        "module" if linux => "usage: hydo module build|install|uninstall|load|unload|status [--name NAME] [--dry-run] [--param KEY=VALUE ...]
       hydo module udev install|remove|status [--name NAME] [--group GROUP] [--mode 0660] [--no-adduser] [--dry-run]
  The hvx kernel module for the running kernel:
    build      builds it from the release's sources, without loading it
    install    builds it and loads it (sudo)
    uninstall  unloads it and deletes it (sudo)
    load       loads the module that was built, unload unloads it (sudo)
    status     says whether it is loaded and whether it is this release's source
    udev       install gives /dev/hvx to a group, so that runs need no sudo; remove, status
  --dry-run prints what it would do and does nothing."
            .to_string(),
        _ => return None,
    };
    Some(text)
}

/// The explorer's usage text without its first words, indented under the heading.
fn explorer_options() -> String {
    let usage = hydo_explore::args::USAGE;
    let body = usage.strip_prefix("usage: hydo explore ").unwrap_or(usage);
    body.lines()
        .map(|l| format!("  {}", l.trim_start()))
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(s: &str) -> Vec<String> {
        s.split_whitespace().map(str::to_string).collect()
    }

    #[test]
    fn help_is_asked_before_a_double_dash_only() {
        assert!(asked(&words("--help")));
        assert!(asked(&words("hydo-out/explore -h")));
        assert!(asked(&words("logs DIR --help -- ls")));
        assert!(!asked(&words("exec DIR -- ls --help")));
        assert!(!asked(&words("disk=none")));
    }

    #[test]
    fn the_explore_help_lists_the_explorer_options() {
        for linux in [true, false] {
            let h = of("explore", linux).unwrap();
            assert!(h.starts_with("usage: hydo explore [IMG]"), "{h}");
            for opt in [
                "--seeds",
                "--strategy",
                "--workers",
                "--timing",
                "--steer-match",
            ] {
                assert!(h.contains(opt), "{opt}: {h}");
            }
            assert_eq!(h.contains("--backend hvx|kvm"), linux, "{h}");
            assert_eq!(h.contains("--device PATH"), linux, "{h}");
        }
        assert!(of("module", false).is_none());
        assert!(of("run", true).is_none());
    }
}
