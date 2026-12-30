//! `hydo` -- deterministic fault testing: one command over both engines (hvx on x86_64 Linux,
//! hvm on Apple Silicon). It replaced the two Python release CLIs (hydo/dist/linux/hydo and
//! hydo/dist/mac/hydo before M101, deleted in M107). Every command behaves the same on both
//! platforms since M107 (where the old CLIs differed, the more complete behaviour won); only what
//! a platform cannot do differs: `hydo module` exists on Linux only, and each builds images for
//! its own engine.
//!
//! Commands: run, repro (incl. --regressions: hydo-composer), save (hydo-composer), report,
//! setup (src/setup.rs, M154), doctor, module (Linux), errors and run/repro's error kinds
//! (hydo-errors), history checks (hydo-history), compose (hydo-compose), guide/skill/init
//! (hydo-agents), migrate (hydo-manifest, src/migrate.rs), build (hydo-build, src/build.rs),
//! explore (hydo-explore), diff and explain (src/diff.rs, src/explain.rs, M165: where two runs
//! first differ), ci (src/ci/: hydo in continuous integration, docs/design/ci.md), versions
//! (src/versions.rs, M221: which versions of the system have a finding), rules (src/rules.rs, M236:
//! evidence of a project's promises, and candidate rules validated on clean runs). No command
//! runs Python.

mod autogen;
mod bodyscan;
mod build;
mod busyrun;
mod cache;
mod ci;
mod clockmap;
mod clockscan;
mod compare;
mod configs;
mod contrast;
mod ctx;
mod delegated;
mod diff;
mod docroutes;
mod doctor;
mod explain;
mod fetch;
mod findings;
mod help;
mod htmlreport;
mod hvxenv;
mod inspect;
mod migrate;
mod module;
mod onboard;
mod perf;
mod preempt;
mod promises;
mod pyjson;
mod ramfit;
mod releaselist;
mod rules;
mod runs;
mod setup;
mod skillupdate;
mod sqlgen;
mod stats;
mod syncscan;
mod traffic;
mod update;
mod versions;
mod video;
mod why;
mod writescan;

use ctx::{Ctx, Platform};

const HELP_LINUX: &str = r#"hydo -- deterministic fault testing on an x86_64 Linux machine with VT-x (the hvx backend).

    hydo onboard [DIR] [--agent NAME] [--no-skill] start onboarding a repository: find its parts, start
                                                   hydo/, install the skill for its AI tool, say what is next
    hydo init    [--dir DIR] [--name NAME]         start a repository's hydo/ folder and its AGENTS.md section
    hydo --version | -V                            print this hydo's version (and commit)
    hydo update  [--check] [--yes] [--version V]   update hydo (as it was installed) and every copy of
                                                   the onboarding skill to the newest release
    hydo guide   [TOPIC | --list]                  this hydo's facts for onboarding, and how to get the skill
    hydo skill   install --agent claude|codex|cursor|copilot|gemini|all [--user] | --to DIR
                                                   copy the onboarding skill where an AI tool reads skills
    hydo skill   update [--check] [--agent NAME | --to DIR] [--version V]
                                                   fetch the newest release's skill (sha256-verified), install it
    hydo setup   [--check | --verify] [--add-to-path] [--offline]
                                                   make this unpacked release usable (install.sh runs it);
                                                   a damaged file is restored from the release's archive
    hydo setup   --get [VERSION] [--add-to-path] | --archive FILE
                                                   install a version from its release into ~/.hydo (verified
                                                   by sha256), or put a downloaded archive into that cache
    hydo doctor  [--backend kvm]                   check this machine and the installation (for KVM)
    hydo module install|uninstall|build|load|unload|status [--name NAME] [--dry-run]
                                                   build for this kernel and load (install), or unload
                                                   and delete (uninstall) the hvx kernel module
    hydo module udev install|remove|status [--name NAME] [--group GROUP] [--dry-run]
                                                   optional: give /dev/hvx to a group, so runs need no sudo
    hydo compose <docker-compose.yaml> [--out hydo.yaml] [hydo-compose options]
                                                   start a hydo.yaml from a Compose file (MANIFEST.md)
    hydo k8s     <manifests | chart | kustomize dir> [--out hydo.yaml] [--helm CHART] [--values F]
                                                   start a hydo.yaml from Kubernetes manifests or a Helm chart
    hydo fake    from-openapi <spec.yaml|json> [--name N] [--port P] [--ops OP,...] [--stateful]
                 [--ref E] [--tls] [-o FILE | --add-to hydo.yaml]
                                                   write a fake outside service from an OpenAPI description
    hydo build   [hydo.yaml] [--out DIR] [--set KEY=VALUE ...]
                                                   compile the manifest into a guest disk image
    hydo migrate [hydo.yaml] [--check] [--out FILE | --stdout]
                                                   rewrite a project file in the current format (format: 1)
    hydo run     [IMG] "<schedule>" [--image IMG] [--out DIR] [--known-errors FILE]
                                                   run one schedule from a fresh boot
    hydo repro   <run dir | explore dir | "<schedule>"> [--image IMG]
                                                   run again and compare the fingerprints
    hydo repro   --regressions [IMG]               replay the plan's saved regressions (hydo/regressions/)
    hydo repro   --transcript <control.jsonl> [--image IMG]
                                                   type an agent image's recorded run again
    hydo save    <explore dir> [--to hydo/regressions]
                                                   save the minimal schedules of an exploration as regressions
    hydo shrink  <explore dir> --problem N | --all
                                                   shrink a problem that an exploration reported before its shrink
    hydo explore [IMG] [--seeds 1-20] [--strategy random|swarm|process|...] [--workers N]
                 [--out DIR] [any other explorer option]
                                                   generate, run, re-run and shrink schedules
    hydo report  [DIR]                             print the report of the last (or a given) exploration
    hydo report  --paths [DIR] [--against DIR]     which error paths of the programs ran (error_paths: true)
    hydo report  --live [DIR...] [--against DIR] [--port N] [--showcase [--routes DIR] [--notes FILE]]
                                                   serve the map of the code the runs reached (all_functions: true)
    hydo report  --html [DIR] [-o FILE] [--against RUN_DIR] [--diff DIFF]
                                                   write it as one web page to share (a run, an
                                                   exploration or a CI run; it loads nothing)
    hydo stats   [DIR] [--json] [--budget 2h] [--workers N] [--shards N]
                                                   how much an exploration explored, what it cost, which
                                                   faults it drew, and how many runs fit in a budget
    hydo findings record [DIR] | list | show KEY | history [KEY] [--store DIR] [--json]
                                                   keep the findings of runs and explorations in one
                                                   store, and read each finding's history
    hydo errors  list [DIR] | accept SIG... --reason TEXT [--with F] [--during F] | check
                                                   error logs as findings: list new error kinds, accept
                                                   expected ones into hydo/known-errors.yaml (MANIFEST.md)
    hydo rules   scan [DIR] | check <candidates.yaml> [IMG] [--runs N] [--mutate] [--write-checks DIR]
                                                   list what a project promises; validate proposed rules
                                                   on runs without faults (hydo guide rules)
    hydo compare-versions <"<schedule>"... | --regressions | --seeds A-B>
                 --param KEY=A,B | --git A,B | --images A=IMG,B=IMG [--ignore REGEX]
                                                   run two versions of the system on the same schedules and
                                                   say where they answered or stored something else
    hydo fuzz    [CRATE_DIR] [--fn NAME] [--cases N] [--seed S]
                                                   test each Rust function with a contract on its own:
                                                   inputs from requires, results judged by ensures
    hydo run|repro|explore ... --backend kvm       run the guests on the KVM engine (stock /dev/kvm, no
                                                   module, no root; also HYDO_BACKEND=kvm)

IMG defaults to the one *-disk.img in ./hydo-out, or in ./.hydo for a project whose manifest is
hydo/hydo.yaml (the agreed repository layout; `hydo build` with no manifest uses ./hydo/hydo.yaml).
Runs open /dev/hvx ($HVX_DEV) while holding the shared module lock; `hydo module load/unload` take it
exclusively, so a reload never pulls the module from under a running VM. The lock file is
$HYDO_LOCK (default ~/.hvx-module.lock). A run uses sudo only when you cannot open the device
yourself (see `hydo module udev`; HYDO_SUDO=1 forces sudo). One static program; no Python needed.

"#;

const HELP_MAC: &str = r#"hydo -- deterministic fault testing on an Apple Silicon Mac (the hvm backend).

    hydo onboard [DIR] [--agent NAME] [--no-skill] start onboarding a repository: find its parts, start
                                                   hydo/, install the skill for its AI tool, say what is next
    hydo init    [--dir DIR] [--name NAME]         start a repository's hydo/ folder and its AGENTS.md section
    hydo --version | -V                            print this hydo's version (and commit)
    hydo update  [--check] [--yes] [--version V]   update hydo (as it was installed) and every copy of
                                                   the onboarding skill to the newest release
    hydo guide   [TOPIC | --list]                  this hydo's facts for onboarding, and how to get the skill
    hydo skill   install --agent claude|codex|cursor|copilot|gemini|all [--user] | --to DIR
                                                   copy the onboarding skill where an AI tool reads skills
    hydo skill   update [--check] [--agent NAME | --to DIR] [--version V]
                                                   fetch the newest release's skill (sha256-verified), install it
    hydo setup   [--check | --verify] [--add-to-path] [--offline]
                                                   make this unpacked release usable (install.sh runs it);
                                                   a damaged file is restored from the release's archive
    hydo setup   --get [VERSION] [--add-to-path] | --archive FILE
                                                   install a version from its release into ~/.hydo (verified
                                                   by sha256), or put a downloaded archive into that cache
    hydo doctor                                    check this Mac and the installation
    hydo compose <docker-compose.yaml> [--out hydo.yaml] [hydo-compose options]
                                                   start a hydo.yaml from a Compose file (MANIFEST.md)
    hydo k8s     <manifests | chart | kustomize dir> [--out hydo.yaml] [--helm CHART] [--values F]
                                                   start a hydo.yaml from Kubernetes manifests or a Helm chart
    hydo fake    from-openapi <spec.yaml|json> [--name N] [--port P] [--ops OP,...] [--stateful]
                 [--ref E] [--tls] [-o FILE | --add-to hydo.yaml]
                                                   write a fake outside service from an OpenAPI description
    hydo build   [hydo.yaml] [--out DIR] [--set KEY=VALUE ...]
                                                   compile the manifest into an arm64 guest image
    hydo migrate [hydo.yaml] [--check] [--out FILE | --stdout]
                                                   rewrite a project file in the current format (format: 1)
    hydo run     [IMG] "<schedule>" [--image IMG] [--out DIR] [--known-errors FILE]
                                                   run one schedule from a fresh boot
    hydo repro   <run dir | explore dir | "<schedule>"> [--image IMG]
                                                   run again and compare the fingerprints
    hydo repro   --regressions [IMG]               replay the plan's saved regressions (hydo/regressions/)
    hydo repro   --transcript <control.jsonl> [--image IMG]
                                                   type an agent image's recorded run again
    hydo save    <explore dir> [--to hydo/regressions]
                                                   save the minimal schedules of an exploration as regressions
    hydo shrink  <explore dir> --problem N | --all
                                                   shrink a problem that an exploration reported before its shrink
    hydo explore [IMG] [--seeds 1-20] [--strategy random|swarm|process|...] [--workers N]
                 [--out DIR] [any other explorer option]
                                                   generate, run, re-run and shrink schedules
    hydo report  [DIR]                             print the report of the last (or a given) exploration
    hydo report  --paths [DIR] [--against DIR]     which error paths of the programs ran (error_paths: true)
    hydo report  --live [DIR...] [--against DIR] [--port N] [--showcase [--routes DIR] [--notes FILE]]
                                                   serve the map of the code the runs reached (all_functions: true)
    hydo report  --html [DIR] [-o FILE] [--against RUN_DIR] [--diff DIFF]
                                                   write it as one web page to share (a run, an
                                                   exploration or a CI run; it loads nothing)
    hydo stats   [DIR] [--json] [--budget 2h] [--workers N] [--shards N]
                                                   how much an exploration explored, what it cost, which
                                                   faults it drew, and how many runs fit in a budget
    hydo findings record [DIR] | list | show KEY | history [KEY] [--store DIR] [--json]
                                                   keep the findings of runs and explorations in one
                                                   store, and read each finding's history
    hydo errors  list [DIR] | accept SIG... --reason TEXT [--with F] [--during F] | check
                                                   error logs as findings: list new error kinds, accept
                                                   expected ones into hydo/known-errors.yaml (MANIFEST.md)
    hydo rules   scan [DIR] | check <candidates.yaml> [IMG] [--runs N] [--mutate] [--write-checks DIR]
                                                   list what a project promises; validate proposed rules
                                                   on runs without faults (hydo guide rules)
    hydo compare-versions <"<schedule>"... | --regressions | --seeds A-B>
                 --param KEY=A,B | --git A,B | --images A=IMG,B=IMG [--ignore REGEX]
                                                   run two versions of the system on the same schedules and
                                                   say where they answered or stored something else
    hydo fuzz    [CRATE_DIR] [--fn NAME] [--cases N] [--seed S]
                                                   test each Rust function with a contract on its own:
                                                   inputs from requires, results judged by ensures

IMG defaults to the one *-arm64.cpio.gz in ./hydo-out, or in ./.hydo for a project whose manifest
is hydo/hydo.yaml (the agreed repository layout; `hydo build` with no manifest uses ./hydo/hydo.yaml).
Everything runs on this Mac: `hydo build` formats the data disk inside a small helper VM (mke2fs
in the guest), so no Linux machine is needed. One program; no Python needed.

"#;

fn main() {
    // `hydo report | head`: end quietly when the reader goes away
    // SAFETY: restoring the default action of SIGPIPE before any thread starts.
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }
    let mut argv: Vec<String> = std::env::args().collect();
    // Milestone 502 (tentative number): `--device PATH` of hydo run and hydo explore names the
    // hvx device on the command line, where a script's reader sees it. It sets HVX_DEV before
    // the configuration is read, so the engine, the wrapper hvx-run and every program hydo
    // starts get the same device.
    let device = ctx::take_device(&mut argv);
    if let Some(d) = &device {
        std::env::set_var(hydo_config::registry::HVX_DEV, d);
    }
    // Milestone 568 (tentative number): `--leaks[=N]` sets HYDO_LEAKS before the configuration
    // is read, so the engines of the command and its explorer's workers read the same value
    match ctx::take_leaks(&mut argv) {
        Some(n) => std::env::set_var(hydo_config::registry::HYDO_LEAKS, n),
        None if argv.get(1).map(String::as_str) == Some("repro")
            && std::env::var_os(hydo_config::registry::HYDO_LEAKS).is_none() =>
        {
            if let Some(n) = argv
                .get(2)
                .and_then(|d| ctx::recorded_leaks(std::path::Path::new(d)))
            {
                std::env::set_var(hydo_config::registry::HYDO_LEAKS, n.to_string());
            }
        }
        None => {}
    }
    let mut ctx = Ctx::new(hydo_config::Config::process());
    // Milestone 520: the status of a stop, 2 (or 1 with HYDO_STOP_STATUS=1, as before 0.15.0)
    ctx::set_stop_status(ctx.config.cli.stop_status);
    hydo_engine::set_chan_spin(ctx.config.control.chan_spin_us);
    // Milestone 315: every copy of the skill hydo writes is recorded, so `hydo update` finds it
    hydo_agents::copies::set_registry(Some(
        ctx.config
            .cli
            .cache
            .home
            .join(hydo_agents::copies::REGISTRY),
    ));
    // Milestone 320: hydo compose and hydo k8s find a private registry's credential where
    // Docker keeps it
    hydo_compose::registry::set_docker_config(ctx.config.tools.docker_config.clone());
    // the engine of the commands that run guests (Linux: hvx, or KVM with --backend kvm)
    if matches!(
        argv.get(1).map(String::as_str),
        Some(
            "run"
                | "repro"
                | "explore"
                | "doctor"
                | "inspect"
                | "versions"
                | "rules"
                | "compare-versions"
                | "shrink"
        )
    ) {
        ctx.take_backend(&mut argv);
        // without --backend or HYDO_BACKEND: the engine this machine has (KVM when there is no
        // hvx device and /dev/kvm is usable; 0.3.1)
        ctx.choose_machine_engine();
    }
    if let Some(d) = &device {
        ctx.device_needs_hvx(d);
    }
    // repro and inspect of a recorded run follow the engine it recorded (`hydo repro <dir>`,
    // `hydo inspect <sub> <dir>` and `hydo inspect start <dir>`), unless one was chosen; so does
    // `hydo shrink <explore dir>`, which runs the exploration's engine (Milestone 405: a KVM
    // exploration's shrink on a runner without hvx)
    match argv.get(1).map(String::as_str) {
        Some("repro" | "versions" | "shrink") => {
            if let Some(d) = argv.get(2).filter(|a| !a.starts_with('-')) {
                ctx.follow_recorded_backend(std::path::Path::new(d));
            }
        }
        Some("inspect") => {
            if let Some(d) = argv
                .iter()
                .skip(2)
                .find(|a| std::path::Path::new(a.as_str()).is_dir())
            {
                ctx.follow_recorded_backend(std::path::Path::new(d));
            }
        }
        _ => {}
    }
    // a guest kernel an image names that this release lacks comes from the install cache
    // (Milestone 162: the store, else the release that shipped it, fetched by its pinned sha256)
    hydo_image::kernels::set_source(Box::new(setup::cache_of(&ctx, false)));
    let rc = dispatch(&ctx, &argv);
    std::process::exit(of_command(&argv, rc));
}

/// Whether `hydo <cmd> <rest>` judges something, so that its status 1 says that the thing it
/// judged failed its check (Milestone 520; `hydo guide workflow`, "Exit statuses"): a system
/// that broke a property (`run`, `repro`, `explore --fail-on`, `ci`, `check-history`, `fuzz`),
/// two versions that differ (`compare-versions`), a measure that grew (`perf compare`), or a
/// check of this machine, of the installation or of a file (`doctor`, `setup --check` and
/// `--verify`, `migrate --check`).
fn judges(cmd: &str, rest: &[String]) -> bool {
    let has = |f: &str| rest.iter().any(|a| a == f);
    match cmd {
        "run" | "repro" | "explore" | "ci" | "check-history" | "fuzz" | "compare-versions"
        | "perf" | "doctor" => true,
        "setup" => has("--check") || has("--verify"),
        "migrate" => has("--check"),
        _ => false,
    }
}

/// The exit status of `hydo <argv>`: the command's own, except that a command that judges
/// nothing never exits 1. Its status 1 was a stop (a step that stopped, a file it could not
/// read), which is the stop status ([`ctx::stop_status`], 2) since Milestone 520.
fn of_command(argv: &[String], rc: i32) -> i32 {
    let cmd = argv.get(1).map(String::as_str).unwrap_or("");
    let rest = if argv.len() > 2 { &argv[2..] } else { &[] };
    if rc == 1 && !judges(cmd, rest) {
        ctx::stop_status()
    } else {
        rc
    }
}

fn dispatch(ctx: &Ctx, argv: &[String]) -> i32 {
    let cmd = argv.get(1).map(String::as_str).unwrap_or("");
    let rest = if argv.len() > 2 { &argv[2..] } else { &[] };
    if cmd == "update" {
        return update::cmd_update(ctx, rest);
    }
    if cmd == "skill" && rest.first().map(String::as_str) == Some("update") {
        return skillupdate::cmd_skill_update(ctx, &rest[1..]);
    }
    let linux = ctx.platform == Platform::Linux;
    // `hydo <command> --help` before the command looks for an image, a project or a run (M210)
    if help::asked(rest) {
        // Milestones 296 and 301: `hydo fuzz --vm --help` is the VM's help, not the native one
        // (the 0.4.0 user trial, Milestone 297)
        if cmd == "fuzz" && rest.iter().any(|a| a == "--vm") {
            println!("{}", hydo_contracts::fuzz::vm::USAGE);
            return 0;
        }
        if cmd == "explore" && rest.iter().any(|a| a == "--configs") {
            print!("{}", configs::HELP);
            return 0;
        }
        if let Some(text) = help::of(cmd, linux) {
            println!("{text}");
            return 0;
        }
        // a command with sub-commands answers `hydo <command> <sub> ... --help` with its help
        if help::WITH_SUBCOMMANDS.contains(&cmd) && rest[0] != "--help" && rest[0] != "-h" {
            return dispatch(
                ctx,
                &[argv[0].clone(), cmd.to_string(), "--help".to_string()],
            );
        }
    }
    if matches!(cmd, "guide" | "skill" | "init") {
        return delegated::cmd_agents(ctx, cmd, rest);
    }
    match cmd {
        // the version this program was built as, and the commit when it is known (a tree's git, a
        // release's hydo/COMMIT, a crates.io package's .cargo_vcs_info.json: hydo-image's build.rs)
        "--version" | "-V" => {
            match hydo_image::hydo_commit() {
                Some(c) => println!("hydo {} ({c})", hydo_image::hydo_version()),
                None => println!("hydo {}", hydo_image::hydo_version()),
            }
            0
        }
        "onboard" => onboard::cmd_onboard(ctx, rest),
        "compose" => delegated::cmd_compose(ctx, rest),
        // M243: Kubernetes manifests, a Helm chart or a Kustomize folder (`hydo k8s --help`)
        "k8s" => hydo_compose::k8s::main(rest, ctx.config.cli.init_clock_start),
        // Milestone 249: a fake outside service from an OpenAPI description (`hydo fake --help`)
        "fake" => hydo_compose::openapi::main(rest),
        // Milestone 275: one function at a time, inputs from its contract (`hydo fuzz --help`;
        // docs/design/function-fuzzing.md)
        // Milestone 292: the calls inside the virtual machine, under faults (`hydo fuzz --vm --help`)
        "fuzz" if rest.iter().any(|a| a == "--vm") => hydo_contracts::fuzz::vm::main(rest),
        "fuzz" => hydo_contracts::fuzz::main(rest),
        "build" => build::cmd_build(ctx, rest),
        "run" => runs::cmd_run(ctx, rest),
        "repro" => runs::cmd_repro(ctx, rest),
        "explore" => delegated::cmd_explore(ctx, rest),
        "report" => delegated::cmd_report(ctx, rest),
        // M165: `hydo diff --help`, `hydo explain --help` (the main help is a recorded answer)
        "diff" => diff::cmd_diff(ctx, rest),
        "explain" => explain::cmd_explain(ctx, rest),
        // M178: look inside a recorded run (docs/design/inspect.md; `hydo inspect --help`)
        "inspect" => inspect::cmd_inspect(ctx, rest),
        // hydo in continuous integration (docs/design/ci.md; `hydo ci --help`, `hydo guide ci`;
        // the main help is a recorded answer)
        "ci" => ci::cmd_ci(ctx, rest),
        // M221: in which versions of the system a finding is present (`hydo versions --help`,
        // `hydo guide workflow`; the main help is a recorded answer)
        "versions" => versions::cmd_versions(ctx, rest),
        // Milestone 298: two versions on the same schedules, and what differs
        // (`hydo compare-versions --help`, docs/design/differential.md)
        "compare-versions" => compare::cmd_compare(ctx, rest),
        "rules" => rules::cmd_rules(ctx, rest),
        // Milestone 237: performance tests from deterministic runs (`hydo perf --help`, `hydo
        // guide perf`; the main help is a recorded answer)
        "perf" => perf::cmd_perf(ctx, rest),
        // Milestone 336: how much an exploration explored and what it cost (`hydo stats --help`)
        "stats" => stats::cmd_stats(rest),
        // Milestone 365: the findings store for every run (`hydo findings --help`)
        "findings" => findings::cmd_findings(ctx, rest),
        // ready-made SQL workloads and checks for the hydo/ folder (`hydo sql-gen --help`; the
        // main help is a recorded answer)
        "sql-gen" => sqlgen::cmd_sql_gen(rest),
        "save" => runs::cmd_save(ctx, rest),
        "shrink" => delegated::cmd_shrink(ctx, rest),
        "errors" => delegated::cmd_errors(ctx, rest),
        "check-history" => hydo_history::cli::main(rest),
        "migrate" => migrate::cmd_migrate(rest),
        "setup" => setup::cmd_setup(ctx, rest),
        "doctor" if linux => doctor::cmd_doctor_linux(ctx),
        "doctor" => doctor::cmd_doctor_mac(ctx),
        "module" if linux => module::cmd_module(ctx, rest),
        _ => {
            print!("{}", if linux { HELP_LINUX } else { HELP_MAC });
            if matches!(cmd, "-h" | "--help" | "help") && argv.len() >= 2 {
                0
            } else {
                2
            }
        }
    }
}
