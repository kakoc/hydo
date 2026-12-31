# Instructions for agents and contributors

This file is the instruction file for every coding agent that works in this repository. It
follows the AGENTS.md convention (https://agents.md). `CLAUDE.md` only imports it, so every tool
reads the same text. Update this file, never `CLAUDE.md`.

hydo is a deterministic hypervisor and the testing product built on it. It runs a whole system in
a virtual machine, so the same image and the same schedule give a bit-identical run. A schedule
is the text that names the faults of one run, for example
`disk=none dseed=4d5cb825dfaab05b | run K=redis@11+1 C=24`. hydo injects faults from a seed,
checks the system's properties, and shrinks each failure to a minimal schedule.

The repository has three engines that share no code:

- hvx: the project's own Intel VT-x hypervisor, a Linux kernel module (`hv/hvx/`).
- hvm: the Apple Silicon engine on Hypervisor.framework (`hydo/crates/hydo-hvm`).
- KVM: an engine on stock Linux KVM, without the module (`hydo/crates/hydo-kvm`).

The product that uses the engines is in `hydo/`, the SDKs are in `sdk/`, the skills are in
`skills/`, and the project-wide documents are in `docs/`. `README.md` describes hydo for users.
`docs/ARCHITECTURE.md` describes the parts, and `CONTRIBUTING.md` says how to build and test.

## How to record new work

Follow these steps for each milestone:

1. Add a new milestone section with its details and its evidence to the end of `docs/HISTORY.md`.
2. Add a one-line entry to the end of `docs/MILESTONES.md`, the milestone index.
3. Update the section of `docs/CURRENT-STATE.md` that the milestone changes. Put the summary of
   an onboarded example at the end of its `RESULTS.md`. Update "Current state" below only when
   a value there changes: a release, the epoch, a pinned reproducer, or an engine.
4. Add an item to `docs/OPEN-ITEMS.md` if something stays open. A new item takes the next free
   number. Never renumber an item, because other files cite the numbers.
5. Update the rows of `docs/USE-CASES.md` for each capability that the milestone builds or changes.

Keep this file short. Details, evidence and superseded values belong in `docs/HISTORY.md`. This
file lists only the current values that every agent needs. Write every document to
`docs/STYLE.md` (the `hydo-docs` skill).

## Machines and how to run

Besides this Mac, the project uses two machines. Tracked files call them only `the bare-metal
machine` and `the build machine`. The bare-metal machine runs hvx. The build machine builds
guest images; it is optional since M140, because Nix runs on the bare-metal machine too.

No tracked file says how to reach a machine. The addresses, the logins, and the command that
reaches each machine are only in two git-ignored files at the repository root:

- `AGENTS.local.md`, which `CLAUDE.md` imports.
- `machines.local.sh`, which defines `BARE_METAL`, `on_bare_metal`, `BUILD_MACHINE` and
  `on_build_machine`.

Every script that works on a machine sources the tracked `tools/machines.sh`, which reads
`machines.local.sh` at the repository root. In a git worktree without its own copy, it reads the
main checkout's file. It stops with a message that names the file when the file is missing (M151).

### The bare-metal machine

- Hardware and system: a Xeon E3-1270 v6 (not hybrid, with a working performance-monitoring unit,
  the PMU), 32 GB, Ubuntu with
  kernel 6.8.0-146-generic, passwordless sudo. The main tree is `~/hydo`. hvx runs on the host
  itself, without nesting (M33).
- If the bare-metal machine stops responding, only the user can restart it. Ask the user.
- Module locking: every VM run goes through `~/bin/hvx-run`, a shared flock on
  `~/.hvx-module.lock`. Every module reload goes through `~/bin/hvx-reload`, which takes the lock
  exclusively and builds in `~/hydo/hv/hvx`. Use both, so that a reload never removes the module
  from under another session's run (M35).
- The regression suite: run `hv/hvx/deploy-metal.sh [load] [flagships]` from the Mac. It syncs the
  userspace sources and the Rust workspace to `~/$HVX_METAL_TREE` (default `hydo`), builds there,
  runs the module tests and the two pinned reproducers through `hvx-run`, and compares each result
  with its baseline. It runs `hvx_hugeram_test 8192` (RAM hash `b71aaf1096f96f02`, M192) and
  `hvx_cpucache_test` (M203). Its last run printed `ALL PASS (42 checks)` (the reload of 2026-12-23).
  - It syncs `hvx.c` and `hvx_abi.h` only with `load`, which also rebuilds and reloads the main
    module. `load` refuses when `~/bin/hvx-reload` does not build in `~/$HVX_METAL_TREE/hv/hvx`.
  - `flagships` also runs every real-service verify.
- The main module loaded now is from `main` at `c175f1113`, the module that 0.15.0, 0.15.1 and
  0.16.0 ship. Its srcversion is `379B6AA694B6CA42FAE5DFB`. It was reloaded on 2026-12-23 with
  `deploy-metal.sh load`, which printed `ALL PASS (42 checks)`. It adds these opt-in features to M203's module:
  - M451's sparse disks (`HVX_DISK_SPARSE`) and M454's seeded clock reads (`HVX_VM_TSC_JITTER`).
  - M470's CMOS clock (`HVX_VM_CMOS_CLOCK`) and M476's ticks at the guest's exits
    (`HVX_VM_EXIT_TICK`), so images of the fingerprint epoch 9 run on it.
  - M480's bounds on the loops with interrupts off, and M491's exit window
    (`HVX_VM_EXIT_WINDOW`).
  - M527's disks read from the image file (`HVX_SET_DISK_BASE`, `HVX_DISK_BASE`).

  The module before it (`0A6E3C6949244C0115815E0`, from `921a64f50`, the module that 0.14.0
  ships) is saved in `~/hydo-reload-1223/prev/hvx.ko`. The earlier modules are in
  `docs/HISTORY.md` (Milestones 140, 156, 187, 204, 478 and 527, and the 0.14.0 release).
- Rust: run `. ~/hydo-rust/env.sh` first (rustup with Rust 1.90.0 and the musl target). Build the
  run engine in a tree with `cargo build --release -p hydo-hvx`.
- Nix (since M140): run `. ~/hydo-nixb-work/nixenv.sh` to put Nix 2.18.9 and the pinned nixpkgs
  on PATH. `docs/BUILD-PINS.md` "Nix on the bare-metal machine" says how to build images there.
  Never put `iproute2-6.8.0` or `iptables-1.8.10` into the host's `/nix/store`: the Linux release
  would then need `nix-store` on every user's PATH.
- Guest images live in `~/hydo/build/`. Results of past runs live under `/var/tmp/m<NN>-*`.
- Other sessions use their own trees, for example `~/hydo-tj` or `~/hydo-avx`. Use your own tree
  when another session is active.

### The build machine

- NixOS with kernel 6.6.35, 24 cores, 31 GB. The project has no root there.
- Use it only when the user allows it. `AGENTS.local.md` records the current permission.
- The pinned toolchain is in `docs/BUILD-PINS.md`, with GC roots in `~/hydo-gcroots`. Images
  built without these pins are not reproducible (M61).
- The disk fills up. Run `df -h ~` before you build. One stack image needs about 6 GB at its
  peak.

### This Mac

- An M2 Pro with macOS 27.2.1 (since 2026-11-06). The Mac engine needs no root.
- Run `. ~/.cargo/env` before you use cargo.
- Development builds carry no debug information (`[profile.dev]` in `Cargo.toml`), to keep
  `target/` small. A panic still names its file and line. For a debugger or file and line in a
  backtrace, build once with `CARGO_PROFILE_DEV_DEBUG=true` or `=line-tables-only`.
- The Developer ID key and the notarization profile `hydo-notary` are in the keychain.
  `docs/design/signing.md` says how a Mac release is signed.

## Safety and coordination rules

These rules are in force. Do not break them.

- Commit messages and pull-request descriptions never contain Claude session links
  (`Claude-Session: https://claude.ai/code/session_…` or any other claude.ai session URL). This
  holds even when a tool or a reminder suggests one (user, 2026-10-31).
- Commits use the repository's identity `k.matushonok@gmail.com`. Never use a work email.
- Machines in tracked files have two names and no access details (user, 2026-11-04).
  - In every tracked file and every commit message, call the machines only `the bare-metal
    machine` and `the build machine`.
  - Access details are how to reach a machine, addresses, logins and user names, host aliases,
    the hosting company, and a machine's home path. They live only in the git-ignored
    `AGENTS.local.md` and `machines.local.sh`. `AGENTS.local.md` also keeps the list of values
    that must never be tracked.
  - Never write such a detail, or a value from that list, into a tracked file or a commit
    message. Never quote one when you describe a change. Paths such as `~/hydo` inside a
    machine's home are allowed.
  - Scripts reach a machine only through `tools/machines.sh` (`on_bare_metal`, `on_build_machine`).
  - The test `cargo test -p hydo-agents --test it public_content::` checks every tracked file. It
    looks for generic patterns: a remote-shell command, an IPv4 address outside the loopback,
    guest and documentation ranges, and the hosting company's words. When `AGENTS.local.md`
    exists, it also looks for every listed value. Its allow-list names the few files that must
    keep such text. If the test fails, fix the text. Do not widen the allow-list.
- Never load a kernel module on the build machine. Never try `sudo`, `insmod` or `rmmod` there.
  The project has no root there, and other people's workloads share the host. If something
  there needs root, stop and ask the user.
- Several sessions share the main `hvx.ko` on the bare-metal machine.
  - Reload it only through `~/bin/hvx-reload` or `deploy-metal.sh load`, and coordinate with
    the other sessions first.
  - Develop a module change on a side module with its own device name. For example,
    `hv/hvx/avx/build-hvxavx.sh` gives `/dev/hvxavx`, and `race/side-metal.sh` runs the suite
    against a side module. Two modules can be loaded together, because each run's
    VMXON…VMXOFF section cannot be preempted (M40).
  - Merge into the main module only after the side module passes the full suite and the pinned
    reproducers.
- After any change to `hvx_abi.h`, rebuild every userspace program against the new header. The
  snapshot struct grew in M68, so programs built against an older header are wrong.
- Never run `pkill -f <pattern>` or `pgrep -f <pattern>` through a remote shell when the pattern
  also matches the remote command line.
  - `pkill` then ends your own session.
  - A wait loop such as `until ! on_bare_metal 'pgrep -f "<pat>"'; do sleep; done` then never
    ends.
  - Match with `pgrep -x`, a pid file or a done-marker file instead. Or put the `pkill` into a
    script whose path does not match.
- Give every wait loop a timeout. This includes the wait loops of the agents you start.
- Build guest images one at a time on the build machine. Copy each image to the bare-metal
  machine before you build the next, because the disk fills up.
- Delete only your own files. Several sessions share the machines. For anything else, ask the
  user and name the candidates. Leftovers that are safe to regenerate are the
  `~/hydo/build/rootfs-*-root` trees and the `*-ext4.img` and `*-data.img` intermediates.
- Stop your own background jobs by pid file, never by name. On the shared machine,
  `pgrep -x <script>` once matched another session's script of the same name and killed it
  (2026-10-24). Write each job's pid to a file in your own directory, and kill only that pid.
- No other product in hydo's space appears in tracked files (user, 2026-11-07).
  - Tracked files never present hydo in relation to another product in its space. This means no
    `follows`, `in the style of`, `maps to`, or `differences from`. It also means no such name in
    package metadata, documentation, the skills, or code comments.
  - The only allowed mention is a factual citation of published prior work inside research
    notes.
  - The rule's full text and the names it covers are in the git-ignored `AGENTS.local.md`.
  - Open projects and analyses cited as sources (FoundationDB, Jepsen, rr, papers) are named
    factually.
  - Before a commit, `git grep -i` of each name in that list must find only research-note
    citations (M157).
- Keep existing fingerprints stable. A new module feature must be opt-in and inert when off, so
  that every recorded baseline stays the same. Check this with `deploy-metal.sh` and the pinned
  reproducers before and after the change.
- The fingerprint epoch rule. `hydo_image::EPOCH` names the generation of fingerprints. It is 12
  since M578. It was 11 from M553, 10 from M522, and 9 from M497. Before, it was 8 from M447, 7
  from M376, 6 from M353, 5 from M317, 4 from M269, 3 from M234, 2 from M204, and 1 from M155.
  Raise it by one in the same commit as any change that moves a recorded fingerprint. Such
  changes are changes of an engine, the host controller, the agent pin or the guest kernels, or
  of a default that an image's run depends on. Add a section of
  `docs/REBASELINE.md` that names the new epoch. Runs of one epoch compare fingerprints. Runs of
  different epochs compare only verdicts. A default that changes with an epoch is keyed on the
  epoch in the image's record (`hydo_image::defaults`), so that an image built before keeps
  running as it did.
- Re-recording runs in batches, not per change (user, 2026-11-14). The recorded values stay
  strict, but a change that moves recorded values does not re-record the examples itself. It
  says which values it moves in its milestone and in open item 105. The lead re-records them in
  one pass overnight or before a release (`hydo-bench rebaseline`, the full-tier goldens, the
  KVM runners), and every value is re-recorded before a release is published. Quick checks
  during the day stay the pinned reproducers and the tests of the changed crates.

## Language policy

The user decided this policy (updated 2026-10-30).

- Rust is the project language (user, 2026-10-30). Most code is Rust, and the Rust
  implementation is the reference for everything. There is one `hydo` command in Rust, over one
  engine interface, in the Cargo workspace at the repository root. The Python product layer was
  ported to Rust in M101–M107, and each port was proven identical to the Python version. The
  Python was deleted in M107.
- The kernel module stays in C (`hv/hvx/hvx.c`). Most of its bugs were about hardware semantics
  and determinism, which Rust does not prevent. Its core is VMX instructions and inline assembly
  that would be `unsafe` Rust anyway. A Rust module also needs a kernel built with Rust support,
  which most distribution kernels lack. Its safety net is testing: `hv/hvx/safety/` (`SAFETY.md`,
  M97).
- Do not write prose specifications. Examples and tests are the specification. For example, the
  SDKs share a folder of example files that the Rust SDK's tests generate, and the schedule
  language is defined by its parser and example schedules.
- The Rust SDK is the reference. The Go, Python and JavaScript SDKs follow it by testing against
  the shared example files, with a frozen scope (assertions, BUGGIFY, history records). A format
  change starts in Rust. Add no new SDK languages. Code-first test definitions exist only in Rust
  (`hydo-test`).
- A rewrite must be byte-for-byte neutral. It must give the same fingerprints for the pinned
  reproducers and for every recorded baseline, and the same console and schedule formats. Do not
  rewrite guest-side programs whose bytes are inside recorded images, for example `hvx_seedrng`
  (pinned `c2a440c5…`).
- No Go helpers are left in the product. The hand-written module tests and verify harnesses stay
  in C while they only exercise the module's C ABI.

## Current state

This section gives the current values that every agent needs. `docs/CURRENT-STATE.md` gives the
current values of every feature, one section per area (the list at the end of this section).

**Releases.** hydo 0.16.0 was published on 2026-12-28 from the release commit `9a6c5989` (the
branch `release-0.16.0`, merged into `main`). It holds Milestones 545, 547, and 550 to 555, and
the examples of bug campaigns X and Y, at the fingerprint epoch 11. Its guest kernels, pinned assets and
kernel module source (srcversion `379B6AA694B6CA42FAE5DFB`) are 0.15.1's, and `hydo-drive` has the
epoch 11's pins. The GitHub release `v0.16.0` holds both tarballs, their sources archives, the Mac
signatures, the skill archive and `SHA256SUMS`: `hydo-linux-0.16.0.tar.gz` `99d80221…`,
`hydo-mac-0.16.0.tar.gz` (signed and notarized) `6924bb5f…` and `hydo-skill-0.16.0.tar.gz` `f3e22831…`.
Each platform was built twice to the same bytes, and a KVM runner rebuilt the Linux tarball byte
for byte. The tag's workflow (run 52297747643) published the crates of `cargo install hydo`,
`hydo-assert` on crates.io, PyPI and npm, and the Go tag `sdk/go/v0.16.0`. The Homebrew tap names
0.16.0. The re-pin of `hydo-world`, `hydo-world-tls` and `hydo-grpc` moved 9 hvx and 9 Mac images
and no KVM image (docs/REBASELINE.md section 51). The final files reproduce every recorded value on
hvx, on the Mac and on KVM (AMD and Intel hosts). The record is the section "The 0.16.0 release"
of `docs/HISTORY.md`.

Each older release was published from its release commit. The files, the sha256 values, and the
registries of each are in the section "Releases and publishing" of `docs/CURRENT-STATE.md` and in
the release's section of `docs/HISTORY.md`:

- 0.15.1, 2026-12-24, `88ed6c0b`, which is 0.15.0 with Milestones 546, 548, and 549, and the
  examples of bug campaign W, at the epoch 10.
- 0.15.0, 2026-12-24, `aa3c4692`, with Milestones 498 to 540, 542 and 543, at the epoch 10.
- 0.14.0, 2026-12-22, `f1c2651e`, with Milestones 448, 454, 456 to 458 and 460 to 497, at the
  epoch 9.
- 0.13.1, 2026-12-19, `b2ea6bf9`, which is 0.13.0 with Milestone 472's fix, at the epoch 8.
- 0.13.0, 2026-12-18, `fc8b324b`, with Milestones 435 to 447, 449 to 453 and 459, at the epoch
  8.
- 0.12.0, 2026-12-17, `d9daf22b`, with Milestones 423 to 434, at the epoch 7.
- 0.11.0, 2026-12-14, `4a50766d`, with Milestones 406 to 409 and 412 to 422, at the epoch 7.
- 0.10.0, 2026-12-01, `8fb42cf0`, with Milestones 399 to 405, at the epoch 7.
- 0.9.0, 2026-11-29, `77ed1b96`, with Milestones 389, 390, 392 to 394 and 396 to 398, at the
  epoch 7.
- 0.8.0, 2026-11-28, `21710089`, with Milestones 368 to 388, 391 and 395, at the epoch 7.
- 0.7.0, 2026-11-27, `7d1b66e2`, with Milestones 362 to 367, at the epoch 6.
- 0.6.0, 2026-11-26, `58d443a6`, with Milestones 340 to 361, at the epoch 6.
- 0.5.0, 2026-11-22, `4d43a6bd`, with Milestones 304 to 314 and 317 to 339, at the epoch 5.
- 0.4.1, 2026-11-19, `14e09873`, which is 0.4.0 with Milestones 315 and 316, at the epoch 4.
- 0.4.0, 2026-11-18, `75db9ff9`, with Milestones 254 to 256 and 258 to 303, at the epoch 4.
- 0.3.4, 2026-11-15, `dee7da68`; 0.3.3, `dad45fc9`; 0.3.2, `fbee09d4`, at the epochs 3, 2, and 2.

A release with features raises the middle number, and the last number is for small fixes only
(user, 2026-11-15). A plan's `hydo_version: "0.3"` means 0.3 or any newer 0.x (M262). How to
release: `docs/RELEASING.md` and `docs/PUBLISHING.md`. A tag `v<major>.<minor>.<patch>` starts
`.github/workflows/release.yml`, which publishes the registries with trusted publishing (M186).

**Fingerprints.** The fingerprint epoch is 12 (M578). Its pass re-recorded every value of
`hydo/onboard/recorded.json` at epoch 12 on hvx, the Mac and KVM (docs/REBASELINE.md section 52).
From the epoch 12 the KVM and Mac images boot the guest kernels with the clock page
(`bzImage-kvm-*-io-sc-pv`, `Image-explore-*-io-sc-pv`), which the next release must ship.
`hydo-bench rebaseline` checks or re-records them. The pinned reproducers are
`disk=none dseed=4d5cb825dfaab05b | run K=redis@11+1 C=24` under `hydo run`, on the bare-metal
machine:

- `~/hydo/build/m204` (epoch 2): `a76d7fe857fdb37c` (VIOLATION, order 11) on
  `explore-ob-stack-old-disk.img` and `efbde7b57264be0f` (OK) on `explore-ob-stack-fix-disk.img`.
- `~/hydo/build/rel080` (epoch 7): `db33d71069816103` and `c421af1ccb714225` on hvx, and
  `8460a6161dd8cd55` and `4c26ed448d1ad58d` on KVM (AMD).

The quickstart's Redis example gives at epoch 12 `357e424630e6c1fd` (OK) and `a44e4119fa1ce2ce`
(`C=12 R=everysec`, `k:1` lost) on hvx, the values of the epoch 11. On KVM it gives
`33f4b55bda984de4` (OK) and `47f303ae022fb2f7` (`C=10 R=everysec`, `k:1` lost). The values of the
older epochs and images are in the section "Fingerprints and epochs" of `docs/CURRENT-STATE.md`.

**The engines.** The section "The engines" of `docs/CURRENT-STATE.md` has the details of each:

- hvx: the module `hv/hvx/hvx.c` (ABI `hvx_abi.h`) boots Linux 6.6.35 with guest RAM up to
  8 GiB. Its clock counts VM exits or, with the PMU branch clock, the guest's retired branches.
  Every module feature is opt-in. The run engine is the Rust crate `hydo-hvx`.
- The Mac engine: `hydo/crates/hydo-hvm` runs arm64 Linux 6.6.35 on Hypervisor.framework. Its
  clock counts VM exits. From the epoch 10 it also counts system calls in a stretch without an
  exit (M507). From the epoch 12 the guest reads its clock, counts its system calls, and writes
  its console through a clock page that the engine keeps (M572, M574). On macOS 27 and later
  its shared guest RAM is off unless `HVM_RAM_SHARE` is set (M395).
- KVM: `hydo/crates/hydo-kvm` runs the x86_64 images on stock Linux KVM without the module or
  root, with 1 to 8 vCPUs. Since the epoch 9 its fingerprints are portable, and AMD and Intel
  hosts give the recorded KVM values alike (M474, M497). From the epoch 10 its clock also counts
  system calls (M498), and its guest kernels have SYN cookies (M510). From the epoch 12 the
  guest uses a clock page in its memory for its clock, its system-call count, and its console's
  strings, without an exit each (M564, M569).

The other areas, each a section of `docs/CURRENT-STATE.md`:

- [Releases and publishing](docs/CURRENT-STATE.md#releases-and-publishing): every older
  release's files, hashes, and registries.
- [Fingerprints and epochs](docs/CURRENT-STATE.md#fingerprints-and-epochs): what each epoch
  changed, and the reproducers' values at each epoch.
- [The engines](docs/CURRENT-STATE.md#the-engines): hvx, the Mac engine, KVM, loops without VM
  exits, and the guest's clock on hvx.
- [The guest and its images](docs/CURRENT-STATE.md#the-guest-and-its-images): cgroup2, the CPU's
  caches, image services' mounts and `/tmp`, guest kernels, reboots, and k3s.
- [One service's own clock](docs/CURRENT-STATE.md#one-services-own-clock): `clock: own` on hvx and
  KVM, and in the explorer.
- [Guest control and the product](docs/CURRENT-STATE.md#guest-control-and-the-product): the agent,
  the Rust workspace, the formats, and the explorer.
- [Faults](docs/CURRENT-STATE.md#faults): groups, upgrades, storage and block faults, pauses,
  kills at an event, and aimed reactions.
- [Onboarding, imports, and SDKs](docs/CURRENT-STATE.md#onboarding-imports-and-sdks): `hydo
  onboard`, the skill, `hydo update`, Compose and Kubernetes imports, emulators, and fakes.
- [Fixes from onboardings and trials](docs/CURRENT-STATE.md#fixes-from-onboardings-and-trials):
  the small fixes that each onboarding and user trial named.
- [Rules and audits](docs/CURRENT-STATE.md#rules-and-audits): rule suggestion, and the clock, write
  and sync audits.
- [Looking inside programs](docs/CURRENT-STATE.md#looking-inside-programs): contracts, function
  fuzzing, value history, error paths, the live map, and thread stacks.
- [Web apps](docs/CURRENT-STATE.md#web-apps): a team's Playwright tests, the walk, its frames,
  videos, and the page faults.
- [Messaging checks](docs/CURRENT-STATE.md#messaging-checks): `type: messages` and
  `acked_outcome`.
- [Exploration](docs/CURRENT-STATE.md#exploration): shards, the steered and state searches,
  repeats, shrinks, statistics, and the report before the shrinks.
- [Reports and comparisons](docs/CURRENT-STATE.md#reports-and-comparisons): the web page, `hydo
  versions`, `hydo compare-versions`, `--configs`, and performance tests.
- [Continuous integration](docs/CURRENT-STATE.md#continuous-integration): the project's CI, `hydo
  ci`, and the findings store.
- [Documentation](docs/CURRENT-STATE.md#documentation): the writing standard and its checks.

Each onboarded example's summary is the section "Summary (moved from AGENTS.md)" at the end of
its `RESULTS.md`. The open items are in `docs/OPEN-ITEMS.md`, with their numbers. A new item takes
the next free number there. The milestone index is `docs/MILESTONES.md`.

## Where to look

- `docs/HISTORY.md`: every milestone with its evidence, and the superseded values.
- `docs/CURRENT-STATE.md`: the current values of every feature, by area.
- `docs/OPEN-ITEMS.md`: the open items, by number.
- `docs/MILESTONES.md`: the milestone index, with one line for each milestone and release.
- `docs/USE-CASES.md`: every use case with its status, by testing stage and by who asks, and the
  ideas not built yet.
- `docs/REBASELINE.md`: the recorded fingerprints by section. Sections 13, 19, 24, 26, 29, 30,
  34, 40, 45, 47, 50 and 52 name the epochs 1 to 12.
- `docs/BUILD-PINS.md`: the pinned toolchain and guest programs.
- `docs/CI.md`: what CI runs, where, and how long it takes.
- `docs/RELEASING.md` and `docs/PUBLISHING.md`: the release and publishing steps.
- `docs/design/`: the design of guest control, the KVM engine, the guest's clock on hvx, the
  install cache, signing, `hydo explain`, `hydo inspect`, workloads, and storage faults.
- `hydo/PRODUCT.md`: hydo from a user's point of view, with the known gaps.
- `hv/hvx/`: the module (`hvx.c`, `hvx_abi.h`, `hvx_boot.h`), its tests and harnesses, and
  `images/` for the hand-written guest images.
- `hydo/crates/`: the Rust workspace. `hydo/bench/`: the bug benchmark. `hydo/onboard/`: the
  examples and `MANIFEST.md`.

## Useful tools

- Check a change on the real system, not only by reading code. Run `hv/hvx/deploy-metal.sh` for
  hvx, or the Mac engine's `hydo`.
- Review changes to the determinism engines with special care. Keep the baseline fingerprints
  passing.
- To onboard a project, follow the skill `plugin/skills/onboard/SKILL.md`. After a change, run
  `cargo test -p hydo-agents --test it skill_check:: -- --nocapture`. Put a fact about hydo into
  `hydo/guide/`, never into the skill. Since M332 the skill has hydo's version, and a skill
  change ships with the next hydo release. That release's version bump raises the skill's four
  version fields together (`docs/RELEASING.md`, "The onboarding skill").
- To write documentation, follow the skill `skills/hydo-docs/SKILL.md` and run `sh ci/vale.sh`.
- For kernel and VMX work, use the Intel SDM Vol. 3C (the VMX chapters), the KVM source, and the
  tutorial series Hypervisor From Scratch.
