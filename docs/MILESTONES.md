# Milestone index

This page has one line for each milestone and release, in the order in which they were
recorded. A new milestone adds its line at the end.


Details of each milestone are in `docs/HISTORY.md`. Milestones 1–32 ran inside a nested VM on the
build machine, before 2026-10-13.

- M1: VMXON and VMLAUNCH of a trivial guest in the project's own module
- M2: EPT, the guest in its own physical address space
- M3: `/dev/hvx`, a userspace interface like KVM's
- M4: deterministic RDTSC interception
- M5: the MTF single-step instruction clock
- M6: RDTSC tied to the instruction clock
- M7: snapshot and branch-from-snapshot
- M8: instruction-timed interrupt injection
- M9: canonical fingerprint and verify harness
- M10: I/O-port trap and serial console
- M11: guest RAM beyond 2 MiB
- M12: deterministic CPUID and MSR emulation
- M13: privileged-state persistence and `HVX_SET_SREGS`
- M14: first real Linux serial output as L2
- M15: real Linux boots to the initramfs shell
- M16: whole-boot determinism and branch on real Linux
- M17: PMU clock blocked on the hybrid CPU of the build machine (resolved in M33)
- M18: serial input and an interactive shell
- M19: deterministic multi-vCPU foundation on hand-written guests
- M20: deterministic virtio-PCI block device
- M21: real Linux uses the disk over MSI-X
- M22: deterministic disk fault injection
- M23: deterministic virtio-net device
- M24: deterministic network fault injection
- M25: flagship, a durability bug in hydokv found by a seeded fault
- M26: flagship on unmodified SQLite
- M27: flagship on Redis, the AOF durability window
- (no number): file-system images made byte-reproducible
- M28: page-array disk, disk mmap, RAM to 3 GiB
- M29: ext4 read-only root through switch_root
- M30: a two-service system over loopback
- M31: deterministic OpenJDK; Kafka hit a wall
- M32: the JIT is deterministic; file-backed snapshot
- M33: bare metal, Kafka flagship, PMU branch clock
- M34: MySQL flagship, pinned Kafka image, seven hvx fixes
- M35: the four-service stack with one oracle; `deploy-metal.sh`
- M36: service crashes and network faults on the stack
- M37: the order service made safe to retry, each order sent exactly once
- M38: the fault explorer and assertions; first bug found without a hand-picked scenario
- M39: the explorer's bug fixed and the fix proven by the explorer
- M40: exact guest code coverage with Intel Processor Trace
- M41: coverage-guided exploration, negative
- M42: swarm testing and exhaustive sweeps
- M43: tick jitter and mid-run branching
- M44: coverage growth and a portfolio scheduler, mostly negative
- M45: branch points from assertions, negative
- M46: pause, clock-jump and one-way-loss faults, no new bug
- M47: onboarding v1, one `hydo.yaml` per project
- M48: deterministic arm64 Linux on the Mac
- M49: shorter tick period and inserted ticks
- M50: concurrent clients find three bugs in the order service
- M51: the Mac engine explores real projects
- M52: onboarding follow-ups; the SQLite known bug not reproduced
- M53: tick jitter on the Mac, counted in VM exits
- M54: an 8-defect bug benchmark; five strategies compared
- M55: why d7 was missed; end-of-workload sweep
- M56: fault process, BUGGIFY, depth-1 sweep, cut at the k-th flush
- M57: forced preemption points on the Mac
- M58: a real bug found by the flush cut
- M59: guest RAM, liveness properties, Docker/OCI images
- M60: three-node etcd; a known upstream bug found without being told
- M61: re-baseline on the pinned toolchain
- M62: benchmark defects d8–d12
- M63: MySQL binary log on; Kafka retention after a clock jump fixed
- M65: SMIs counted on the branch clock caused rare fingerprint differences; fixed
- M66: several vCPUs, stage 1, exact branch-counted turns
- M67: strategies draw timed kills and k-th-flush cuts
- M68: opt-in guest AVX and AVX2 (x86-64-v3)
- M69: Linux on 2–4 vCPUs; the stack and the explorer on 2 vCPUs
- M70: freeze a service at an exact packet (`F=`)
- M71: a healed network fault drains the netem queue
- M72: benchmark images with the Kafka retention fix
- M73: the recovery boot continues the first boot's clock
- M74: several vCPUs found no race that one vCPU misses
- M75: the Linux release and the `hydo` command
- M76: the freeze sweep
- M77: example and stack images rebuilt with the netem drain
- M78: etcd 14685's second symptom reproduced again
- M79: the 2-vCPU stack baselines re-measured
- M80: the JavaScript SDK and the node-kv example
- M81: runs without sudo through a udev rule; builds independent of the time zone
- M82: the Rust SDK and the rust-kv example
- M83: the Python SDK and the python-kv example
- M84: Docker Compose import
- M85: cheaper vCPU turn ends; the SQLite WAL-reset corruption reproduced
- M86: the test composer
- M87: history checkers on the host
- M88: store readers `hydo-read` and `hydo-check`
- M89: fake outside services and protocol faults
- M90: gRPC faults through an HTTP/2 proxy
- M91: generated gRPC drivers
- M92: the adaptive freeze sweep
- M93: the onboarding skill in the Agent Skills format
- M94: error logs as findings
- M95: a network namespace per service
- M96: arm64 parity on the Mac engine
- M97: the module's safety net; nine module bugs fixed
- M98: stable compositions
- M99: a second Mac guest kernel for service networks
- M100: the folder layout for a public release
- M101: the Rust workspace and one `hydo` command
- M102: the explorer in Rust
- M103: the image builder in Rust
- M104: the test composer's host side and error logs in Rust
- M105: the history checkers in Rust
- M106: the Compose importer and the agent commands in Rust
- M107: the Python deleted
- M108: the last Python helpers ported or deleted
- M110: the SDKs follow Rust through shared cases
- M111: `hydo-world` in Rust
- M112: `hydo-read` and `hydo-check` in Rust
- M113: the gRPC driver generator and client in Rust
- M114: one versioned project format
- M115: one versioned results format
- M116: design of guest control from the host
- M117: the guest agent and its protocol
- M118: lock-step control in the hvx engine
- M119: lock-step control in the Mac engine
- M120: the host controller for agent images
- M121: agent images
- M122: guest control for liveness, clock steps, BUGGIFY, and recovery
- M123: guest control for histories, error logs, and the composer
- M124: guest control for network faults, the freeze, and service networks
- M125: guest control for the fake outside world
- M126: the host controller wired to the engines
- M127: agent images checked on x86_64
- M128: agent images checked on the Mac
- M129: agent images checked on the bug benchmark
- M130: busy-wait counter loops on agent images
- M131: the freeze in a service's network namespace
- M132: the hvx run engine in Rust
- M133: the lost order after a long Kafka pause explained (franz-go)
- M134: restart policies before the switch to agent images
- M135: the bug benchmark built from its manifest
- M136: the switch to agent images
- M137: the Rust hvx engine is the default
- M138: the host-call port and in-place VM reset on a side module
- M139: reactive exploration (`A=`), negative
- M140: the module package switched on; every example re-baselined
- M141: NATS JetStream onboarded; Jepsen's crash finding found blind
- M142: the schedule parsed once; typed engine calls
- M143: the Mac run engine in Rust
- M144: one typed configuration
- M145: one way to run a guest
- M146: the last shell-image leftovers removed
- M147: the C Mac engine deleted
- M148: one additions-only check for every format
- M149: the Linux release rebuilt for agent images
- M150: the Mac release rebuilt
- M151: public-content fixes; machines named only generically
- M152: the JavaScript SDK declares Apache-2.0
- M153: both tarballs rebuilt with M151's wording
- M154: the install logic moved into `hydo setup`
- M155: image records and the fingerprint epoch
- M156: a PMU branch-clock bug after host NMIs fixed
- M157: no competitor in tracked files
- M158: license-compliant releases and sources archives
- M159: the KVM engine
- M160: the SDKs prepared for their registries
- M161: KVM counter loops and shared snapshot memory
- M162: the install cache
- M163: the SDK APIs cleaned up
- M164: re-baselining is one command per platform
- M165: `hydo diff` and `hydo explain`
- M166: a web app tested through a real browser in the guest
- M167: continuous integration on GitHub Actions
- M168: Homebrew
- M169: `cargo install hydo` prepared
- M170: the skill's process apart from hydo's facts
- M171: a fast development loop
- M172: signed Mac programs; KVM in the Linux release
- M173: libSQL onboarded on KVM
- M174: Medusa onboarded on KVM
- M175: KVM snapshots keep the vCPU's run flags
- M176: TigerBeetle onboarded on hvx
- M177: hydo 0.2.0 built and verified
- M178: `hydo inspect` and the failure diagnosis
- M179: guest RAM up to 8 GiB
- M180: HTTPS for fakes; writable image services
- M181: small fixes from the onboardings
- M182: ready-made SQL workloads and checks
- M183: storage faults of one service
- M184: no silent passes
- M185: one test program per crate
- M186: registry packages published from GitHub Actions with trusted publishing
- M187: the writing standard, Vale, a shorter AGENTS.md and a new README
- M188: the package pages rewritten, every code example a test; `sdk/README.md` for SDK maintainers
- M189: the KVM engine at x86-64-v3 (`guest.cpu: v3` on KVM; every v2 value unchanged)
- M190: hydo 0.3.0 prepared for publication (the version, the guest programs `hydo-world-tls` and
  `hydo-sql` in both releases, every example re-recorded, both releases built twice and verified)
- M191: a plan of only `checks/` or `regressions/` keeps the manifest's own `workload.run` (before, its
  saved regressions passed without running it); `W=` is refused on such an image
- M192: small fixes from the onboardings: `hydo explore --schedule` without `dseed=`, the
  diagnosis of a service that is down, a failing `.sql` check's rows, and `hvx_hugeram_test` in
  `deploy-metal.sh`
- M193: the YugabyteDB onboarding on hvx, with three hydo fixes. The default WAL setting loses
  acknowledged writes at a power cut, and a backward clock step stops the tservers
- M194: guest loops without VM exits on KVM: research, and the opt-in prototype
  `HYDO_KVM_SPIN_STATE=1`, with which TigerBeetle's single replica runs on KVM
- M195: lists and group selectors for `K=`, `P=` and `X=`, partition shapes for `N=`, and
  `--cluster-faults`
- M196: messaging checks, `type: messages` (the checker, the declaration with
  `include:` bundles, `Run.messages`, the Rust recorder)
- M197: hydo in a team's CI, stage 1: `hydo ci run` and `hydo ci compare`, `hydo/ci.yaml`,
  the GitHub action and the GitLab template, `hydo guide ci`
- M198: cost tracking as deterministic work counts, an experiment with the opt-in probe
  `HYDO_COST` (`docs/design/cost-tracking.md`)
- M199: deterministic, branchable environments for AI agents, a spike (`hydo inspect exec
  --branch`, `state_fp`, `docs/design/agent-environments.md`)
- M200: the Ghost onboarding on KVM. A donation is recorded once per webhook delivery (known
  upstream), and a newsletter batch whose answer is lost goes out again
- M201: flaky test verdicts of 31 SWE-bench Lite tasks. No verdict flipped natively or under
  hydo, and stale `.pyc` caches came from the fixed file times (`docs/design/flaky-verdicts.md`)
- M202: seven fixes from the YugabyteDB onboarding: `services[].start_after`, the `cf=` clock
  carry under `guest.clock_after_cut`, `services[].logs`, `clock_start` in new projects,
  `root.fix_pyc`, fixed `hydo inspect` output names, and the Compose importer's header and
  per-architecture fetch script; no recorded value moved
- M203: `guest.cpu_cache` makes CPUID describe a fixed cache hierarchy on hvx (the module flag
  `HVX_VM_CPU_CACHE`, on a side module until the main module is reloaded) and on KVM. With it,
  AlmaLinux 8's glibc copies work at v3. It is opt-in, and nothing recorded moved
- M204: the fingerprint epoch 2. `guest.cpu_cache` and `root.fix_pyc` are on by default, the
  KVM engine's full-state cycles too, and its fingerprint drops KVM's stale event fields. Compose's
  short-form `depends_on` imports as `start_after: started`, and restart policies hold from a
  service's start. An image built at epoch 1 keeps its defaults. Every example is re-recorded; on
  hvx three timing-sensitive verdicts changed with the cache leaves (decided in M206)
- M205: several vCPUs with the host-call port, `--vcpus` on `hydo run`, `repro` and
  `explain`, `hydo explore --sweep turns`, and `workload.kind: test` for test programs, from the
  nats-server flaky-test example; no recorded value moved
- M206: the three epoch-2 verdict changes decided. stack-errors-fix's is accepted (the same
  class), etcd 14685 has a new schedule (`K=etcd2@20+1 P=etcd1@26+1`), and miniflux's API check
  was too strict and is fixed. `recorded.json` takes `vcpus`, and the nats-flaky-8363 pair is in it
- M207 (tentative number): open item 76 explained and fixed. hydo-bench's worker pools read a
  composed plan's manifest without its plan meta, the reading failed, and at epoch 2 their guests
  booted without the CPUID cache leaves. Every boot path now reads the guest's settings with
  `hydo_control::agent::image_guest`, and the fast rebaseline also runs each image's first schedule
  in the pool and requires the fresh boot's values. Nothing recorded moved
- M208 (tentative number): from the Qdrant flaky-test example. `hydo explore --timing --preempt`
  on hvx no longer draws tick jitter that `pp=`'s shorter period makes the module refuse, which
  gave false `test-failed` failures. Engines refuse what they cannot arm before any VM, and the
  explorer never counts a refused run as a failure. On KVM and the Mac, `HYDO_PREEMPT_RECORD=1`
  records where each forced preemption point fired, and `hydo diff` names the first point where
  two runs differ: on the Qdrant pair it is the fortieth point. Nothing recorded moved
- The 0.3.1 release (no milestone number): the version raised, and `hydo-world`,
  `hydo-world-tls` and `hydo-grpc` re-pinned. Release step 6a ran on quick candidates, and its
  fixes are in: hydo takes the machine's engine without `--backend`, `hydo doctor` prints the
  state it found, and the pages are corrected. The examples are re-recorded (epoch 2). Both
  releases are built twice to the same bytes, the Mac one signed and notarized, and verified on
  hvx, KVM and the Mac; nothing is published
- M209: an experimental steered search, `hydo explore --steer` or `--steer-match`. It steers by
  a number the system reports about how close a run came to failing: a Rust SDK record, a
  manifest `steer:` entry, or a pattern. It did not help: on Qdrant's flaky test it found the
  failure later than the plain exploration on KVM (median 118 against 72 schedules), and neither
  found it on hvx. Nothing recorded moved
- M210: `hydo <command> --help` prints the command's options without an image, a project, or a
  run (before, `hydo explore --help` looked for an image). `cargo install hydo` and `hydo setup`
  ran on Linux: on a GitHub runner with KVM the Redis example gave the quickstart's verdicts, so
  the README offers cargo on Linux too (open item 50 closed)
- M211: etcd's flaky `TestCacheCompactionResync` (issue 22796). It needs the test process held
  off the CPU for about 40 ms. It never failed natively without a CPU limit (0 of 8,000) or under
  hydo's timing tokens. With a CPU limit in the guest, `disk=none pp=65536 | run` fails on every
  hvx run and `disk=none | run` passes; the test-only fix passes. The same limit fails it natively
  too. A fjall deadlock (issue 345) was tried with a stress program and not reproduced
- M212: an experimental state search, `hydo explore --search state`. Runs take snapshots at
  rare console features, and branches run the rest of a run from them with new faults (and new
  timing on KVM and the Mac, `br=`). On hvx it did not help: d7 and d10 in 2 of 5 seed ranges
  against 3 of 5 for the plain exploration, and neither found etcd 14685's second symptom.
  Nothing recorded moved
- M213 (tentative number): several vCPUs on the KVM engine, stage 1. The design is
  `docs/design/kvm-vcpus.md`: turns of exits on one thread, and an x2APIC per vCPU in the engine.
  A KVM probe ran on three AMD and one Intel runner model with one hash per turn length.
  The one-vCPU pins, the APIC model and the SMP kernel's recipe are ready; nothing recorded moved
- M214 (tentative number): one import for Compose services with `build:`. `hydo compose` builds
  their images with Docker and pins each file's digest; fetch-images.sh builds a missing file and
  stops at other bytes until they are accepted. Nothing recorded moved
- M215 (tentative number): the Formance Ledger onboarding, an experiment in business bugs on the
  Mac engine. Two first uses of one account in two assets race, and one payment fails with
  `500`. It is a ledger bug since v2.4; the error logs found it, no rule did. Duplicates from
  retries without keys, and payments lost to disk faults, show only to the rule over the client's
  records. Nothing recorded moved
- M216 (tentative number): pauses of the workload. The timed pause names the workload's own
  process tree (`P=workload@0~4:45`), and `hydo explore --pause-workload` draws it. etcd's flaky
  test fails on every run of one such pause without a CPU-limit model, on the Mac and on hvx; its
  neighbours pass. Qdrant's race needs a pause of one thread. Nothing recorded moved
- M217 (tentative number): TigerBeetle's issue 3960, two holds that expire on the same
  nanosecond. 150 blind schedules with holds gave no tie. With the guest's clock set by the
  workload, 0.16.29, 0.16.45 and 0.17.9 stop on every run and at every restart. The pulse 1 ns
  later passes, and so does 0.16.28. Two false findings of the new hold check fixed. Nothing recorded
  moved
- M218 (tentative number): the Lago onboarding, an experiment in business bugs on the Mac
  engine. A subscription cancelled while Redis is down is never invoiced (lago-api issue 6901,
  known), found blind by both kinds of rules. A Redis error in Sidekiq's first scheduler cleanup
  stops all retries. Power cuts, a skipped billing day, and backward clock steps drop acknowledged
  usage by documented or environment causes. Nothing recorded moved
- M219 (tentative number): several vCPUs on the KVM engine, stages 2 to 4. `--vcpus N` runs 2 to 8
  vCPUs in turns of counted exits with an x2APIC per vCPU in the engine and the pinned SMP kernel
  `bzImage-kvm-smp`. A determinism bug is fixed: Linux cleared CR4.TSD on every CPU but the boot
  CPU, so a program's RDTSC there read the host's TSC. With the fixed kernel, every schedule of
  Redis on 2 and 4 vCPUs and of 31 nats settings gave one fingerprint on two AMD models. A run from
  S1 gave the fresh boot's. nats-server's flaky test passes at 7 of 28 turn settings on 2 vCPUs; one
  vCPU gave its recorded values; nothing recorded moved
- M220 (tentative number): `hydo report --html` writes a failure as one self-contained web page,
  for a run, an exploration, or a CI run. It shows the failing run's timeline and its first
  difference from a passing neighbour. Proven on the Redis example's power cut and a swarm
  exploration on the Mac. Nothing recorded moved
- M221 (tentative number): `hydo versions` replays a finding on versions of the system (a
  manifest parameter, git revisions, or images). It bisects for where the finding was introduced
  and whether the newest version still has it. `versions.json` is a results addition, shown by
  `hydo report` and its web page. Formance's account race: introduced in v2.4.0, v2.3.24
  passes, still in v2.4.18, in 2 replays. Nothing recorded moved
- M222 (tentative number): five fixes from the onboardings. The Mac and KVM engines type a
  message only when it fits in the receive queue, so a recovery boot keeps carried records past
  4 KiB. A run holds 65,536 messages. The default error template blanks request ids. `hydo
  errors accept` writes no login name. A service that stops in a run without faults gets its own
  verdict, and the checks still run. The explorer's goldens leave out git-ignored files. Nothing
  recorded moved
- M223 (tentative number): hydo in a team's CI, stage 2. Accepted findings
  (`hydo/known-findings.yaml`, `hydo ci accept`), a time budget cut at a seed boundary
  (`budget:`, `--budget`, `hydo explore --time-limit`), shards merged without a VM
  (`--shard I/N`, `hydo ci merge`, the action's `merge` input), and a directory history store
  (`hydo ci record`, `--history`, `reappeared`). Proven on the Mac with the Redis example's
  `everysec` change. Nothing recorded moved
- M224 (tentative number): the Blnk onboarding, the third experiment in business bugs, on the
  Mac engine and on hvx. Two new Blnk bugs on `main` have tested patches. Coalesced and
  recovered draws ignore their overdraft limit (found by the overdraft rule alone). An atomic
  bulk keeps its first transfer when a later one fails before it is queued (the bulk rule, the
  generic rule, and the error logs). Acknowledged commits of holds are lost with Redis's defaults
  (the generic rule alone). Nothing recorded moved
- M225 (tentative number): what the Lago onboarding lacked. Eventually checks after the eventually
  commands (`after: commands`), the first commands' records in the run (`test.first_records`), a
  failing check's output in `result.json`, `--shrink-causes`, `services[].job`, and clock steps to
  a time (`T=<at>:@<point>`, `clock_points:`). The Lago example without its workarounds still
  finds lago-api 6901, and a step to the billing tick found a subscription invoiced twice.
  Nothing recorded moved
- M226 (tentative number): a pause of threads of the workload,
  `P=workload/<thread>[#<k>]@<at>~<off>:<dur>`, with the guest kernel's cgroup v2 freezer, and
  `hydo explore --pause-thread`. On hvx a pause of Qdrant's test thread fails its flaky test on
  every run, its neighbours pass, and the fixed test passes. The Mac and KVM engines refuse it
  (no cgroups in their guest kernels). Nothing recorded moved
- M227 (tentative number): `hydo explore --backend kvm --vcpus N` draws turn lengths in exits
  (`--turns`) and searches them (`--sweep turns`); on the nats example both find passes and
  failures, and every failure reproduced. M219's kernel fix holds on Intel. On Intel a run from a
  worker's S1 on 2 vCPUs differed from a fresh boot. The snapshotting machine now goes on in a
  fresh VM; its proof run passed on five Intel and three AMD hosts. Nothing recorded moved
- The 0.3.2 release (no milestone number): the version raised, `hydo-world`, `hydo-world-tls`
  and `hydo-grpc` re-pinned, and the SMP guest kernel in the Linux release. Release step 6a ran
  on quick candidates, and its fixes are in: one install block per method in the README, what
  `hydo init` writes, and a `hydo build --check` warning for its placeholders. The released
  schemas are the current ones, the explorer's full identity golden is re-recorded, and the
  examples are re-recorded (epoch 2). Both releases are built twice to the same bytes, the Mac one
  signed and notarized, and verified on hvx, the Mac and KVM (GitHub's runners). A first build
  was not published: its KVM run showed that on Intel a KVM fingerprint holds for one CPU model,
  and the pages were corrected. Published on 2026-11-14
- The 0.3.3 release (no milestone number): the version raised, `hydo-world`, `hydo-world-tls` and
  `hydo-grpc` re-pinned. Release step 6a ran on quick candidates with two readers who played new
  developers. Its fixes are in: the `hydo: VERDICT` line and terms defined where first used.
  `hydo onboard` comes first in both quickstarts and prints an ordered `First:`/`Next:`. `--check`
  warns of `hydo compose`'s placeholders, and a report says why its command is not shrunk.
  The released project schema is the current one, and the examples are re-recorded (epoch 2).
  Both releases are built twice to the same bytes, the Mac one signed and notarized, and verified
  on hvx, the Mac and KVM (GitHub's runners); published on 2026-11-14
- M228 (tentative number): `hydo report --html` in plain words, from the user's approved mockups.
  It says what broke, when it happens, whether it is a bug, what hydo saw, and how to see it
  again. The specialists' details are folded at the bottom. Every schedule token has words
  (`hydo_schedule::describe`) and every failure class a label and advice
  (`hydo_explore::advice`). Nothing recorded moved
- M229 (tentative number): `hydo onboard` finds a repository's parts, starts `hydo/` with
  `hydo compose` or `hydo init`, installs the skill for the AI tools it finds, and prints the next
  step. The plugin is `hydo` in `plugin/` and the skill `onboard`, so the command is
  `/hydo:onboard` (skill 2.0.0). docs/ONBOARD.md has a worked messages example that runs on the
  Mac engine. Nothing recorded moved
- M230 (tentative number): `hydo report` prints an exploration's problems as the page does, in
  plain words, and `hydo report --details` prints the technical report. `hydo explore` in a
  terminal ends with how many runs failed and in how many ways; outside a terminal, or with
  `--json`, it ends with the summary line as before. The README's terminal shows a real run.
  Nothing recorded moved
- M231 (tentative number): the onboarding of Temporal 1.32.2 with business rules on the Mac
  engine and hvx. The new candidate is a server down for the length of a backward clock step after one
  crash of PostgreSQL, because the SQL handle's reconnect throttle reads the wall clock.
  It reproduced natively. `hydo onboard --compose FILE`, and a messages check's `duplicates`
  with nothing acknowledged no longer ends a run in ERROR. Nothing recorded moved
- M232 (tentative number): the onboarding of Valkey 9.1.3 with `hydo onboard` on the Mac engine, with
  a primary and two replicas. The new candidate is a backward clock step that delays a replica's
  full sync by its size. hydo found it blind, and it reproduced natively. The known issue 5354
  was found blind too.
  `hydo save` inside `hydo/` fixed. Nothing recorded moved
- M235 (tentative number): one VM reaches Jepsen's NATS 2.12.1 findings 3.3 and 3.5 with the
  storage faults of one service on hvx. A node's power loss (`L=`) loses acknowledged messages,
  and a node's corrupted metadata snapshot (`G=`) deletes the stream. 3.2 is not reached; it
  needs two corrupted nodes in one run and a larger stream, not a second VM. Nothing recorded
  moved
- M239 (tentative number): what an onboarding of a project's own binaries lacked: `ready:
  tcp:<port>`, service logs in `<run>/logs/`, and `hydo run --memory`. A memory refusal names
  the inspect sessions. `--check` warns about missing sources. The guide gained `minimum-path`,
  the static musl recipe and the messages value rules. The skill (2.0.1) finds an installed
  hydo off `PATH`. Five frictions of the Valkey onboarding are fixed too. Nothing recorded moved
- M240 (tentative number): what a user's first explorations of a message queue taught. The
  drain outlasts leases and recovery inside `workload.timeout`, with a shell drain in `hydo guide
  messages`. An `eventually_` command retries by itself. A clock step against durations on the
  wall clock is a real finding. A long step reads in hours and minutes. Skill 2.0.2. Nothing
  recorded moved
- M238 (tentative number): upgrade testing. `services[].versions` and `U=` switch a service to
  another version during a run, member by member, with rollbacks. `hydo explore --upgrades` draws
  them. An etcd cluster grown with learners reaches etcd issue 19557 ("too many learner
  members in cluster") on 3.6.0-rc.2 and 3.6.0 with one token. The documented path through
  3.5.26 passes. Nothing recorded moved
- M236 (tentative number): rule suggestion, first version. `hydo rules scan` lists what a
  project promises: its schema, state columns, API, documentation, and tests. `hydo rules check`
  validates candidate rules on runs without faults, with planted changes. The skill (2.1.0)
  proposes rules from the project's own sources and shows the owner only the validated ones. On Blnk, Lago, and the
  never-seen listmonk, 23 of 25 rules held on clean runs. On the examples' saved regressions they
  caught Blnk's overdraft bug, Blnk's lost commits, and all four Lago findings. Blnk's
  atomic-bulk bug was caught only by a rule written after the miss. Nothing recorded moved
- M233 (tentative number): the River onboarding (a job queue for Go on PostgreSQL), started with
  `hydo onboard` and run on hvx. A crash of PostgreSQL gives two River leaders for seconds, and
  both insert one run of a periodic job, because River's leader table is unlogged. Reproduced
  without hydo in 5 of 30 crashes and 0 of 30 clean restarts; no report found. Four fixes of the
  messages check across clock steps and power cuts, and `hydo onboard` names the release's image
  fetcher. Nothing recorded moved
- M237 (tentative number): performance tests from deterministic runs. `perf:` in the manifest
  runs each step as its own call, `result.json` gets `perf` (hvx: retired branches per step,
  from the engine's `HYDO_WORK_RECORD`), and `hydo perf compare` names each change in words. On
  hvx 0.1 % more handler work showed as +0.088 % in every run, and an unchanged build as 0.000 %.
  Nothing recorded moved
- M241 (tentative number): function contracts, a prototype. `// hydo: requires` and `ensures`
  comments, compiled with DWARF into a plan; the Mac engine checks every call at hardware
  breakpoints without changing the run (4 of 4 fingerprints equal). A planted double debit
  breaks `ensures` only under a pause or a lost answer (Rust and Go). uprobes on hvx cost
  6.9 µs per stop and change the fingerprint. Nothing recorded moved
- M243 (tentative number): `hydo k8s` writes a starting hydo.yaml from Kubernetes manifests, a
  Helm chart or a Kustomize folder, through the Compose importer; `hydo onboard` runs it. Secret
  values stay out of hydo.yaml through the format-1 addition `services[].env_file`. Bitnami's
  Redis chart and the voting app's manifests ran on hvx. Nothing recorded moved
- M242 (tentative number): ready-made emulators of outside services. `emulators:` with `use:
  stripe | smtp | s3` runs stripe-mock, Mailpit or rclone's S3 server from a pinned image, behind
  a fault proxy of the same name; `idempotent: true` on an `http` proxy's route. The checkout
  example's double charge found blind on hvx. Skill 2.2.0. Nothing recorded moved
- M234 (tentative number): a pause of threads on the Mac and KVM engines. The fingerprint epoch 3
  gives their images guest kernels with cgroups (`Image-explore-cg`, `Image-explore-netns-cg`,
  `bzImage-kvm-cg`, `bzImage-kvm-smp-cg`); an image built before keeps its kernels and its
  values. Qdrant's flaky test fails under a pause of its thread on the Mac and on KVM with one
  vCPU, and the fix passes. Every recorded value moves and waits for the next pass (open item
  105); on KVM with one vCPU the quickstart's `C=12 R=everysec` passes at epoch 3
- M252 (tentative number): open item 102. KVM fingerprints differed between Intel CPU models
  only in DR6's bits 11 and 16, which KVM reads back from the hardware. From the fingerprint
  epoch 3 on they leave the fingerprint, so Intel models agree; older images keep their values.
  `HYDO_KVM_DIAG` writes every part of the end state. Nothing recorded moved
- M247 (tentative number): the report gaps of 0.3.3's fresh readers. `hydo report <run dir>`
  prints the run page's plain summary, and `--details` the old text. An exploration's problem
  has numbered steps, its own `hydo ci accept` lines, and the failing service's last log lines
  from one more run that `hydo explore` makes (`--no-diagnose` skips it; run on the Mac). A
  service that did not start again is one problem. The disk-error page starts with the disk.
  `hydo explore` prints its fault kinds in words, with the JSON in `fault-space.json`. A replay
  takes the run conversation's schedule, not an explorer boot's. Nothing recorded moved
- M248 (tentative number): the clock audit. `hydo rules scan --kind clock` finds code that
  measures a duration with the wall clock, ranks one place per function, and proposes
  clock-step schedules for the 5 most likely. With each example's hydo.yaml the known places of
  Valkey, Temporal and River rank in the top 5, and 122 of 130 sampled places are real.
  Its Valkey schedule reproduces valkey-io/valkey#5406 on the Mac engine. Skill 2.3.0. Nothing
  recorded moved
- M249 (tentative number): `hydo fake from-openapi` writes a fake from an OpenAPI 3.0 or 3.1
  description. It writes routes, bodies from examples or schemas with templates, `save:`/`load:`
  pairs, the idempotency header, and the error answers in the new route key `errors:`. The
  openapi-payouts example's retry bug showed on the Mac engine, and the fix passed. Skill 2.3.1.
  Nothing recorded moved
- M246 (tentative number): k3s in the guest on hvx, an experiment. The image carries the guest
  kernel's own modules, so no kernel changes. Two boots give one fingerprint; a StatefulSet's
  pods elect a leader on a Lease, and a forward clock step gives two leaders at once. The Mac and
  KVM kernels lack the options; an opt-in variant is designed, not built. Nothing recorded moved
- M245 (tentative number): `G=` on several services, as a list or a group's selector, and
  `hydo explore --corrupt-several`. The strict power loss `L=...:strict` turns off the periodic
  writeback from the run's start and silences the node while it is down. On hvx the NATS
  example's `blocks/` reaches Jepsen's finding 3.2 with them. Corrupted middle blocks on two of
  three nodes leave the replicas different, and lose 2,456 acknowledged messages when the intact
  node is killed. Nothing recorded moved
- M253 (tentative number): web apps through their own Playwright tests. `browser:` runs a team's
  Playwright tests unchanged in a pinned Playwright image and watches every page for uncaught
  errors, spinners that stay, failed requests the page never shows, and broken texts. On hvx the
  React example `web-shop` gave one fingerprint per schedule; its flaky test fails on every run of
  one `H=` delay and passes without it; its stuck spinner was found blind. hydo-build leaves out
  layer entries with a backslash in the name. Nothing recorded moved
- M250 (tentative number): the Hatchet onboarding (a task queue and workflow engine on
  PostgreSQL), started with `hydo onboard` and run on hvx. A crash of an engine loses the messages
  it read from Hatchet's PostgreSQL queue: acknowledged scheduled runs and triggers never run, and
  finished runs run again. Reproduced with Docker, no upstream report found. A cancelled run that
  becomes `COMPLETED` (issue #2655) and a scheduled run that runs twice (issue #4129) are known.
  Nothing recorded moved
- M244 (tentative number): the epoch-3 re-recording. Every value of `recorded.json` is
  re-recorded at epoch 3 on hvx, the Mac and KVM (AMD hosts); on hvx only the image bytes moved.
  Two KVM verdicts changed: the quickstart's lost write is `C=11 R=everysec` on KVM now, and
  Qdrant's KVM failure is a pause of the test's thread. Open item 105 is empty
- M251 (tentative number): the Saleor onboarding on hvx, with rules from the rule suggestion on a
  project hydo had never seen. Two new candidates were found blind and reproduced natively. They
  are reported as saleor#20022 and #20023: a refund request lost with its Celery task, and a gift
  card charged without a record.
  Two known bugs reproduced, and the scan misses Django's `models.py`. Nothing recorded moved
- M257 (tentative number): `hydo explore --protocol-cover` gives each schedule one `H=` token
  from a walk over the cells of the fakes and proxies. A cell is a route, a step, and a rule
  type; the pairs that a probe run saw called come first. On hvx the web-shop double order came
  at seed 3 and its stuck spinner at seed 4. The random draws first lose the order's answer in
  its step at seed 120. openapi-payouts' retry bug came at seed 3 instead of 28. The fixed images
  pass. Nothing recorded moved
- The 0.3.4 release (no milestone number): the version raised, `hydo-world`, `hydo-world-tls` and
  `hydo-grpc` re-pinned, and the four guest kernels with cgroups in both releases. Release step 6a
  ran on quick candidates with two fresh readers, and its fixes are in. The pages name the epoch
  and the engines' vCPUs right. A power cut reads as after N steps, `--check` names
  fetch-images.sh, `hydo onboard` prints one list, the accept lines are explained, and `hydo
  module build --dry-run` builds nothing. The released
  project and results schemas are the current ones, and the examples are re-recorded (epoch 3).
  Both releases are built twice to the same bytes, the Mac one signed and notarized, and verified
  on hvx, KVM and the Mac; published on 2026-11-15
- M254 (tentative number): web apps, continued. A passing Playwright test is acknowledged work,
  so a clean run is not called vacuous. The pages' screenshots go to the run directory's
  `screens/` after the verdict, and `hydo report --html` shows them under the finding that names
  them. `browser.screens: compare` checks each page against a recorded reference, pixel for
  pixel. On KVM (seven GitHub hosts, Intel and AMD) the web-shop example gave hvx's verdicts and
  the same screenshots on every host, and `hydo build` fetched the Playwright image itself. Some
  runs first stopped in early boot, cause not found. Nothing recorded moved
- M256 (tentative number): the guest kernel for containers, `guest.kernel: containers`, an opt-in
  variant named in the image record (`kernel_variant`): `Image-explore-containers`,
  `bzImage-kvm-containers` and `bzImage-kvm-smp-containers`, each built twice. On the Mac engine
  and on KVM a probe runs runc, overlayfs, NAT, conntrack, and ipsets. k3s does not start: kine
  loops without VM exits (open items 13 and 119). Nothing recorded moved
- M255 (tentative number): function contracts, continued. The report counts the calls a run did
  not judge. Contracts read Rust strings, vectors, slices, `Option` and `Result` and Go strings,
  slices and later results. The KVM engine stops at them with three debug registers and finds a
  position-independent program's load address. The hvx side module is designed. On the Mac every
  proof gave one fingerprint with and without the plan, and the one-off KVM workflow passed on
  two Intel and two AMD models. Nothing recorded moved
- M260 (tentative number): function contracts against business rules on Blnk, on the Mac engine.
  Contracts on three functions where money moves found nothing new in 24 blind schedules. The
  overdraft contract broke in the same runs as the rule and named the call and the draw's values;
  in two of three runs the end state hid the overdraft. The cause, a `float64` limit in a map,
  cannot be stated, nor the atomic bulk. Go named slices (`math/big.nat`) are read now. Nothing
  recorded moved
- M258 (tentative number): hydo walks through a web app's pages itself. `browser.explore` replaces
  the tests with a seeded walk named by `I=`. The explorer draws one for every schedule, and the
  shrinker gives it fewer actions or leaves actions out. Each run leaves the walk as a Playwright
  test, and a recording replay adds a video and a trace. On hvx the web-shop example without
  tests had both planted bugs found blind in 20 schedules. Memos 26.11.0 onboarded: no saved memo
  lost in 40 walks with faults. Two new candidates: a share link's copy button over plain HTTP,
  and a reaction lost without a message. Nothing recorded moved
- M259 (tentative number): software updates of embedded devices. RAUC 1.15.2 and SWUpdate
  2026.05.1 update one device with two slots and U-Boot's environment, under power cuts at every
  point of an install and a reboot. RAUC held. SWUpdate never flushes a written image before it
  switches the slot, so a cut before the reboot boots the slot's older contents. What hydo lacked
  for devices. Nothing recorded moved
- M262 (tentative number): a plan's `hydo_version: "0.3"` builds on 0.3 and every newer 0.x, so
  a release raises the middle number without breaking projects. An older hydo refuses and names
  the release it needs; a plan of a newer patch only warns; `>=` and `HYDO_VERSION_CHECK=warn` are
  unchanged. Only the old refusal's golden answers moved. Nothing recorded moved
- M265 (tentative number): why KVM boots on GitHub's runners stopped as `SPIN` in early boot. The
  host never stalled. The KVM engine's spin observer looked at the guest's memory setup for 2 s
  at each kick. In a look the guest moves only from one breakpoint to the next. The SPIN
  limit now counts only the guest's own running, and a look gets at most that much time.
  `HYDO_KVM_GAPS` shows where a long stretch's time went. On six hosts every boot with the fix
  gave its fingerprint with no early stop. A 4 GiB boot fell from 25 s to 5 s, and a loop without
  exits still ended `SPIN`. Nothing recorded moved
- M261 (tentative number): the device examples' two hydo errors. The hvx engine pads the
  host-call port's staged bytes, so a line put during the agent's read keeps its first bytes. A
  `cf=` run is cut at the first stop after its disk lost power, instead of waiting at the
  workload's end on the dead disk. If the agent itself waits on it, the run ends in ERROR. The
  examples drop `workload.timeout: 60`. Nothing in `recorded.json` moved; hvx runs with `cf=` did
- M263 (tentative number): a reboot that the guest asks for (`guest.reboot`, the console line
  `HYDO-REBOOT`, the engines' `REBOOT`) on hvx, the Mac, and KVM. Added disks with caches of
  their own (`guest.disks`) on the Mac and KVM. With a real reboot and the slots and the
  environment on separate disks, the SWUpdate candidate holds; RAUC held. Nothing recorded moved
- M264 (tentative number): the gaps of the walks through the pages. A page invariant's signature
  blanks generated ids, and a walk shrinks by whole steps, halves, and single actions. Memos's
  share-link walk shrank from 72 actions to 31. A clock step moves 9 of 72 actions, 24 before.
  An unmatched `watch.failures_of` warns. Recordings no longer end in `TIMEOUT check`: the hvx
  engine's buffer of the agent's lines was full. On KVM one fingerprint per schedule on four
  hosts. Nothing recorded moved
- M266 (tentative number): open item 128. The KVM fingerprints of the SWUpdate reboot schedules
  differed between builds of the image, not between AMD models: cpio put the build's time into
  each bundle. With one image the EPYC 7763, 9V45, and 9V74 agree, with 0, 1, or 14 reboots.
  `make-swu.sh` sets the bundles' times, and `HYDO_KVM_DIAG` covers the boots a reboot ends.
  Nothing recorded moved
- M267 (tentative number): why M264's walker reached neither Memos finding. The share link is
  four controls deep, and M258's walker reached it in 1 walk of 40. The walk now acts in the menu
  or dialog that opened last. It fills only editable fields and clicks only controls that take a
  trial click. It counts the families it used per step. A dropped clock step moves 7.4 of 72
  actions on average over five walks (19.8 for M264's). web-shop's two bugs were found blind, Memos's
  were not. A finding's recording replay records the step the finding names. Nothing recorded
  moved
- M268 (tentative number): open item 105's two `cf=` schedules after M261. The Saleor gift
  card regression breaks both rules at `cf=271` now; `cf=270` had stopped reproducing when its
  image was rebuilt. d11 of the bug benchmark is no longer found at any flush cut. A saved
  regression changes the bytes of the image it tests (open item 132). Nothing recorded moved
- M271 (tentative number): two small fixes. Every test removes the folder it makes in the
  temporary directory when it ends, also when it fails, and `HYDO_KEEP_TMP=1` keeps them. A
  `cf=` run makes the storage faults' mounts and reads in a child process, so a cut at an
  `L=`'s mount reaches its recovery boot (open item 127). Nothing recorded moved
- M270 (tentative number): open item 131, a recording that shows the failing run. A walk with
  `rec` repeats the actions that the same schedule without `rec` took, by the same role and
  name. Each run prints them as `walk-act` lines. A missing control is left out and named.
  Five Memos recordings repeated their run's 72 actions exactly. The reaction finding and
  web-shop's two bugs kept their verdicts when recorded; the share-link finding has no
  recording, because the new walker's image changes the walks that reached it. Nothing
  recorded moved
- M272 (tentative number): the Mender client 5.2.0 in standalone mode on a device with A/B
  partitions and U-Boot's environment on one eMMC, with real reboots. Two new candidates. An empty
  version file of the Artifact scripts after a power cut leaves an update that can be neither
  committed nor rolled back. An interrupted commit makes the next commit roll back and exit 0.
  mender-artifact writes state scripts in a random order. Nothing recorded moved
- M274 (tentative number): loops without VM exits. Of GitHub's runners only the Xeon 6975P-C
  hosts count a guest's branches, exactly with `0x11c4` and 26 branches late. `guest.branch_tick`
  makes the KVM engine stop a vCPU after 2^26 user-mode conditional branches without an exit, at
  the exact count, and deliver the timer there. k3s's kine loop gives way, and k3s-lease runs on
  KVM with 2 vCPUs, one fingerprint per schedule. The Mac has no such counter and refuses the
  key. Its observer looks at the return address, so TigerBeetle boots on the Mac. Nothing
  recorded moved
- M275 (tentative number): function fuzzing from contracts. `hydo fuzz` generates inputs from
  a Rust function's `requires` and `input` lines, calls it in a copy of its crate, judges each
  call by `ensures`, and shrinks a failure to an input that replays. It found the
  contracts-ledger bug from the contract alone; on Qdrant's `common` crate nine of 12 functions
  held, and a decoder panics on a header its encoder never writes. The VM run is designed only.
  Nothing recorded moved
- M281 (tentative number): the onboarding playbook, `docs/ONBOARDING-PLAYBOOK.md`. It is one
  process for every onboarding of a real project. It covers the choice of a target, the rules that
  worked, the faults that found bugs, five phases with time limits, and the judgment of a finding. It also covers the
  write-up, the upstream report, the retro, throughput, and common setup problems. Skill 2.3.2 links it. Nothing
  recorded moved
- M280 (tentative number): an evaluation of `hydo fuzz` on six crates as a new user. The
  harness fails on `no_std` crates and private fields of other modules, runs that test nothing
  pass, and short values miss real paths. Two candidates in num-integer and byteorder, not
  posted. A developer would not keep using it yet. Nothing recorded moved
- M276 (tentative number): the Mender example on hvx. The x86_64 tools build on the Mac under
  QEMU, with each compile command tried again after a compiler crash; two builds still differ
  in `mender-update`. Finding 1's regressions give their Mac verdicts; finding 2's give its
  violation in the earlier form, and a cut 69 to 87 ms after the event gives the Mac's form.
  Each schedule gave one fingerprint over two runs. Nothing recorded moved
- M273 (tentative number): a second web app for the walk, Vikunja 2.8.0 on SQLite. The walk
  records the ids of a REST API's answers (`<METHOD>:<path>=<id>`), and `watch.failures_of`
  matches the method. There are two new candidates, not posted. A power cut loses the tasks that
  Vikunja acknowledged in the last seconds (WAL with `synchronous=NORMAL`). The quick actions
  dialog loses a task that the server refuses and leaves the error unhandled. Nothing recorded
  moved
- M278 (tentative number): the onboarding of Dragonfly 2.1.0, one primary and two replicas, on
  hvx. In a new candidate, Dragonfly loads the snapshot with the latest file time. After a
  backward clock step, a restart (also a clean SHUTDOWN) loads a snapshot from before the step
  and loses every saved write since. It was found blind and shrunk to `T=8:-18`. A power cut loses acknowledged
  snapshots (known, #8646), and Dragonfly's Lua needs AVX (known). REPLTAKEOVER kept its promise.
  Nothing recorded moved
- M277 (tentative number): the SurrealDB 4.0.1 onboarding on SurrealKV, on hvx, and on the Mac
  engine. A new SurrealKV candidate: after a damaged value of the value log, the next open drops
  every later acknowledged commit when none of them has a large value. With one, it refuses.
  Found blind 7 times in 167 schedules, reproduced with Docker, not posted. Two known SurrealDB
  clock bugs reached; the experimental upgrade from 3.3.5 held. Nothing recorded moved
- M279 (tentative number): the Redpanda v26.2.7 onboarding, three nodes on hvx, with a messages
  check over idempotent produces, transactions, and a consumer group. Strict power losses and
  whole-guest cuts lost nothing. Three new candidates. A damaged `tx.snapshot` stops its node at
  every start. A transaction recorded as `empty` by its coordinator is never aborted. A
  committed transaction is visible on only one of its partitions. A follow-up from KVM: after a
  change of leader, a produce answer names an earlier transaction's offset, and a new request
  can get one without being written. The messages check's `duplicates` message names a wrong
  acknowledged id. Nothing recorded moved
- M282 (tentative number): what the evaluation of `hydo fuzz` found, fixed before 0.4.0. The
  harness builds on `no_std` crates and around private fields, function by function. Each
  function ends with a verdict, and `vacuous` and `too few inputs` exit 3 with a fix. `input`
  takes lengths, characters and examples, sizes stay bounded, and `with T = i64` fuzzes a
  generic function. On the six crates every harness built, and the planted memchr bug and
  num-integer#55 came from the functions' own contracts. Nothing recorded moved
- M269 (tentative number): open item 132. The saved regressions leave the image: `hydo build`
  writes them beside it as `<image>.regressions.json`. An edited, new, or removed regression
  leaves the image's sha256 the same (hvx and the Mac), and an `# expect: fp=` line holds its
  own image's value. The fingerprint epoch is 4; an image built before keeps its regressions
  inside. Every image built at epoch 4 has new bytes, and its values wait for the pass before
  0.4.0 (open item 105)
- M283 (tentative number): the guest mounts cgroup2 on `/sys/fs/cgroup` at every boot from the
  fingerprint epoch 4. The host controller sends the agent's `mount` before S0, so the agent pin
  and the images' bytes stay; `guest.cgroup2: false` turns it off, and an older image mounts
  nothing. Dragonfly and Redpanda start on hvx without their `setup:` mounts. The pinned
  reproducers keep their values. Every epoch-4 run moves and waits for the pass (open item 105)
  committed transaction is visible on only one of its partitions. Nothing recorded moved
- M285 (tentative number): value history. `// hydo: key` and `// hydo: record` lines record
  values at every call through the contracts' breakpoints, and `hydo inspect values` shows them
  per key with each change. Floats, strings, Go interfaces and small Go maps are read. On Blnk
  the overdraft limit is 50.0 in the API, absent from the saved metadata, and 0.0 in the
  worker's coalesced copy. One fingerprint with and without the plan. Nothing recorded moved
- M286 (tentative number): hydo in a team's CI, what makes a team keep it. `hydo ci page`
  writes the history store as one page that loads nothing: each finding across commits and
  branches, a timeline, and the runs. The pull-request comment shows only what the change did,
  each finding with its replay and accept lines, edited in place. A `workflow_run` recorder
  comments on and records pull requests from forks. `seeds_from: history` turns a budget into a
  seed count. Nothing recorded moved
- M284 (tentative number): web apps on the Mac engine. `guest.root: disk` (a format-1 key, the
  default with `browser:`) puts an arm64 image's root on its disk as a read-only ext4 file
  system. `hydo build` makes it in a helper VM, and a small initramfs mounts it. The guest kernel
  did not change, and no run ended in `SPIN`. web-shop's flaky test fails on every run of its
  schedule, the walk found both planted bugs blind in 20 seeds, and a Memos walk and its
  recording gave hvx's verdicts. Each schedule gave one fingerprint over two runs. Nothing
  recorded moved
- M288 (tentative number): a second evaluation of `hydo fuzz` as a new user, on strsim, hex,
  httparse, bytes, num-traits and chrono. Candidates: strsim's `sorensen_dice` divides by byte
  lengths, httparse accepts a chunk size line without a digit, and num-traits' `abs_sub` returns a
  negative difference. A clause on an `f64` result passes unchecked. Nothing recorded moved
- M289 (tentative number): the blockers of M288 fixed. `hydo fuzz` reads and generates `f32`
  and `f64` values, and a clause it cannot decide is `not judged`, never `held`. The harness
  builds under `#![forbid(unsafe_code)]` and keeps the `[lints]` tables. Skipped functions exit 3
  (`--allow-skipped`). `like b"..."` and `--show-inputs N` are new. Nothing recorded moved
- M291 (tentative number): value properties. `// hydo: keep <name> [once set] [from <function>]
  [to <function>] [across boots]` judges a recorded value along each key's history, and a broken
  line is a `values` finding and a `VIOLATION` that names the line, not the key. On Blnk the run
  without faults, where every business rule held, now fails, and the fixed build holds. In 30
  blind schedules the line broke in 9 (first seed 4), the overdraft rule in 1 (seed 21). One
  fingerprint with and without the plan. Nothing recorded moved
- M290 (tentative number): a cheaper fingerprint, part of the fingerprint epoch 4. On the Mac
  and KVM engines the disk's part is a tree of 4 KiB block hashes. The base's hashes are made
  once per process while the guest runs, and only written blocks are hashed again. web-shop's
  run takes 8 s in the engine instead of 42 to 55 s. Older images keep their values. Every
  epoch-4 Mac and KVM fingerprint moves (open item 105)
- M293 (tentative number): the guide topic `hydo guide strategies`. It lists the 28 techniques
  that found bugs with hydo. Each entry says what to write, when it fits, what it found and
  missed, and its cost. A first table maps a type of system to the techniques that found most.
  The playbook and the skill (2.3.3) point to it, and the retro updates it. Nothing recorded
  moved
- M292 (tentative number): `hydo fuzz --vm` fuzzes Rust functions inside hydo's VM under power
  cuts, disk errors, clock steps and pauses, and `// hydo: durable <check>` checks each call
  again after a power cut. On hvx redb's commits held, and a save by rename without a sync lost
  its text at every cut. The verdict: keep it for code that writes files. Nothing recorded moved
- M300 (tentative number): `docs/USE-CASES.md`, every use case that hydo serves or could serve.
  It maps the techniques of a common chart of testing stages to hydo's commands, each `built`,
  `partly built`, `idea`, or not hydo's job, with its evidence. It lists the questions of seven
  kinds of teams and 33 ideas. Each idea names its need and its source. "How to record new
  work" gains step 4. Nothing recorded moved
- M297 (tentative number): a new user's trial of 0.4.0's features on the Mac engine, from the
  guide alone (`docs/design/0.4.0-user-trial.md`). Web apps, value properties, CI, `hydo fuzz`,
  and the strategies topic each gave a first result within minutes. The fixes before 0.4.0: one
  step numbering, a true CI history page, and walk recordings that show the failure. Nothing
  recorded moved
- M294 (tentative number): a cheaper RAM part of the fingerprint, part of the fingerprint epoch
  4. On the Mac and KVM engines guest RAM is hashed by a tree of 4 KiB page hashes on half of the
  cores. KVM takes the hashes of the pages not written since its base from the base. web-shop's
  RAM hash takes 43 ms instead of 1 s, and its run 5.8 s in the engine instead of 7.9 s. Older
  images keep their values. Every epoch-4 Mac and KVM fingerprint moves (open item 105)
- M298 (tentative number): differential testing between versions. `hydo compare-versions` runs
  given, saved or drawn schedules on two versions and compares the verdicts, the client's
  outcomes and histories, and the stored state (`services[].compare`), with normalization rules.
  It shrinks drawn differences and writes `compare.json`. On the Mac engine Redis `always`
  against `everysec` differs on 4 of 10 drawn schedules. Two builds of one source and `hz` agree.
  Formance v2.4.0 shows the account race that v2.3.24 does not. Nothing recorded moved
- M296 (tentative number): faults inside a call and the Mac engine for `hydo fuzz --vm`. A named
  call (`E=`) reports its start, and a reaction cuts the power, steps the clock, pauses the call
  or its thread, or kills it a few milliseconds later. Planted wall-clock and missing-wait bugs
  broke and their twins held, rs-snowflake gave a smaller id after a backward step, and the Mac
  repeated M292's results. A host timeout per run, and native calls in folders of their own.
  Nothing recorded moved
- M299 (tentative number): configuration as a dimension that hydo explores. `configs:` lists a
  build parameter's values with `tradeoff:` notes, and `hydo explore --configs` explores one
  image per combination with the same seeds. Its table gives each combination's failures with
  minimal schedules, the values each failure needs, and a "documented trade-off" label (results
  type `configs`). On the Mac, Redis's `everysec` and `no` and NATS's default and 10 s
  `sync_interval` lost acknowledged writes at every power cut of seeds 1-20, by design, and the
  durable values passed. Nothing recorded moved
- M301 (tentative number): the trial's frictions fixed. Its stuck-spinner problem was the
  watcher's: a spinner of a page that the walk left stayed open; a new document ends it now. The
  report links every recording and says when one did not fail. Steps carry the schedule's
  numbers everywhere. The CI page's headline counts every line, and runs show their start
  (`started`). `hydo setup` names the guest files a release lacks, and `HYDO_RELEASE_DIR` runs a
  tree build. Nothing recorded moved
- M295 (tentative number): the Meilisearch v1.57.0 onboarding on the Mac engine, against what
  its task queue promises. Three new candidates, not posted. An index swap runs twice after a
  crash between its two commits, also after a SIGKILL in Docker. A power cut empties an enqueued
  addition's payload, and a succeeded dump is empty after a power cut. Nothing recorded moved
- M287 (tentative number): the TiKV v8.5.8 onboarding on hvx: three PD members and three
  stores. Snapshot isolation, linearizable raw registers, the bank, and acknowledged writes held
  under every fault kind. One new clock-effect candidate: after a backward clock step, PD's
  timestamps keep their physical part, and TiKV judges lock expiry by it. So a crashed
  transaction's locks block writers for the length of the step. A known PD bug was reached
  blind: tikv/pd#11596, a member that restarted shortly before a power cut never starts again.
  Nothing recorded moved
- M303 (tentative number): the onboarding of Restate v1.8.1-hotfix.2, with a deployment on its
  Rust SDK. An effects file beside the journal, four rules, and a messages check. One new
  candidate, not posted: after a backward clock step, a restart of the server holds accepted
  invocations until the wall clock reaches their creation time. The explorer reads an image's
  `guest:` with its parameter values. Nothing recorded moved
- M302 (tentative number): the epoch-4 re-recording before 0.4.0. Every value of `recorded.json`
  is re-recorded at epoch 4 on hvx, the Mac and KVM (AMD hosts). Every image and every run
  moved on all three. Two verdict changes are accepted. Five findings have new schedules. They
  are Qdrant's pause at 208 ms, nats at `q=19783`, Redis's liveness pause at step 17, the racy
  composer at `q4`, and etcd 14685 by its first symptom. A tick jitter that delays no
  timer at epoch 4 is replaced. Whole-RAM dumps showed that the RAM's tree hash follows the RAM.
  Open item 105 is empty
- M304 (tentative number): explorations spread over GitHub's KVM runners. `hydo explore --shard
  I/N` explores one part of a seed range, and `hydo explore --merge` makes one exploration of the
  parts without a VM, equal to one exploration on the scripted engine. The workflow `explore.yml`
  builds once, explores up to 20 parts and merges them; `ci/remote-explore.sh` starts it. Redis
  in 8 parts gave one runner's verdicts; Dragonfly in 20 parts found its finding in 31 minutes
  against 75; Redpanda found findings 1 and 2. Nothing recorded moved
- M307 (tentative number): `hydo fuzz` covers enumerations, trait methods, and types built by a
  constructor. `matches(e, <pattern>)` names a variant, `with Self = <type>` fuzzes a trait's
  method on a type, and `build` and `read` lines make and read a type with pointers, such as
  bytes' `Bytes`. `requires sorted(v)` sorts the generated list. On the second evaluation's six
  crates and byteorder, refused contracted functions fell from 59 of 66 to 2; no new finding.
  Nothing recorded moved
- M306 (tentative number): which error paths ran. `error_paths: true` lists a program's
  error-handling places from its sources and debug information. The Mac engine watches each with
  a one-shot `BRK` in guest RAM without a change of the run. `hydo report --paths` lists what
  only faults reached and what never ran. On Blnk 46 of 1,326 places ran only with faults, 27 also
  without, and 1,253 never; every fingerprint stayed. `hydo explore --no-faults`. Nothing
  recorded moved
- M305 (tentative number): a kill at the moment of a console event. `kill-now-<svc>` kills a
  service from a real-time relay in the guest that the event's own write wakes, before any
  thread of the service runs on; no engine, agent, kernel or image changed. `hydo explore
  --kill-now` draws it. Meilisearch's swap runs twice at 13 and 14 ms after its `202` on the Mac
  engine and at 34 to 40 ms on hvx, where `kill-<svc>` never did. Old schedules keep their
  fingerprints on the Mac and hvx. Nothing recorded moved
- M310 (tentative number): fixes of explorations on many runners. `hydo explore --merge` adds
  up the parts' error paths. The report's command for more runs names the image without its
  folder. `ci/remote-explore.sh` writes the report again where it downloads it, and `explore.yml`
  passes the example's `known-errors.yaml` to the parts. Nothing recorded moved
- M308 (tentative number): a third evaluation of `hydo fuzz` by a new user, on heck, half,
  either, humantime, percent-encoding and arrayvec. hydo fuzzed 57 of 73 contracted library
  functions and reproduced 9 known upstream bugs, none new. A list of built values gives a false
  `broken`; `Self::Owned` results, a name used by two enumerations, const generics, `&'static`
  parameters and closures stop contracts on the API. Nothing recorded moved
- M309 (tentative number): `--kill-now` on a project with one service. Half of its fault
  reactions, drawn from a stream of their own, kill any service at the event's moment, and the
  schedule's `K=` or `P=` on that service is left out. Explorations without `--kill-now` draw the
  same schedules. On Meilisearch 101 of 360 schedules carried such a kill, against none of 24
  before. Finding 1, the swap that runs twice, was found blind at seed 101 and shrunk to one
  reaction. Nothing recorded moved
- M312 (tentative number): the onboarding of the VictoriaMetrics cluster v1.156.0 on hvx, two
  vmstorage nodes with `-replicationFactor=2`. Without clock steps one node's loss lost nothing,
  and queries returned each sample once. Three new clock-effect candidates, not posted. A step
  back deletes the current month's partition on every node (since v1.141.0). New samples wait in
  memory for the step's length. Spurious `i/o timeout`s leave a batch with one copy. Nothing
  recorded moved
- M311 (tentative number): the ClickHouse v26.10.6.18 onboarding on hvx with two replicas and
  three Keepers. No retried insert was stored twice, with hashes, tokens and async inserts, and
  every acknowledged quorum insert was on the other replica at once. A known bug (#53143): with
  the fsync after a merge and a fetch off, the defaults, a power cut loses merged parts on both
  replicas. Replication then stops for good with rows on one replica. `hydo explore --configs`
  labeled the default settings' loss the documented trade-off. Nothing recorded moved
- M315 (tentative number): `hydo update` updates hydo the way it was installed: Homebrew,
  cargo, the release archive's `install.sh`, or the install cache. It updates every copy of the
  skill too: the known folders, every Claude Code configuration folder, the registry of copies,
  and the marketplace install through `claude plugin update`. Only this platform's archive is fetched,
  checked by sha256. `--check` exits 0 or 3, and `hydo doctor` names a newer release once a
  day. Skill 2.4.0 runs `hydo update --check` first. Nothing recorded moved
- M313 (tentative number): faults of the disk's blocks on the Mac and KVM engines. A torn write
  at a power cut (`torn=`), a misdirected write (`mis=`), bad sectors (`lse=`, and
  `G=<svc>@<at>:bad|rot` under a file), and a request without an answer (`hang=`), with
  `hydo explore --block-faults`. Each broke the careless store of the `disk-faults` example and
  not the careful one, one fingerprint per schedule. hvx refuses them. Nothing recorded moved
- M314 (tentative number): the onboarding of Apache Iggy server 0.10.0 on hvx: one server, and
  a client on the Go SDK. With `durability: persisted`, no acknowledged message was lost, stored
  twice or read out of order, and no stored group offset was lost, in 112 blind schedules. With
  the default `replicated`, a kill alone loses acknowledged messages, which `hydo explore
  --configs` labels the documented trade-off. A backward clock step stops a partition's message
  expiry for the step's length, a clock effect by design. Nothing new. Nothing recorded moved
- M316 (tentative number): five fixes from a user's onboarding with 0.4.0 on the Mac, each its
  own commit for 0.4.1. The reader of `hydo.yaml` takes YAML anchors and `x-` keys, an image's
  FIFOs reach its root, and emulators run with `network: bridge`. The diagnosis claims no lost data when a
  service's environment stopped it. The text about the Mac's service networks and memory is
  true. The missing tmpfs was not reproduced; its race fix waits for 0.5.0. Nothing recorded
  moved
- M318 (tentative number): the first six fixes of the third `hydo fuzz` evaluation, each its own
  commit. Built elements in a list compare as their read values, and `Self::Owned` results are
  read. A name of two modules resolves by the function's module. Const generics, `&'static`
  parameters and closures are fuzzed, default strings hold case-changing characters, and `read`
  lines take `to_string()`, `collect()` and turbofishes. On the six crates, 30 refused or wrong
  of 71 became 0. Nothing recorded moved
- M320 (tentative number): images in private registries. `hydo compose` and `hydo-fetch-image`
  log in with the credential that `docker login` saved: an `auths` entry, or the helper of
  `credHelpers` or `credsStore`, in the registry's token flow or as basic authentication, and
  never print a secret. A 401 says where hydo looked. `hydo compose --from-docker` saves an image
  that hydo cannot fetch from the local Docker and pins its digest. Proven with a registry in the
  test process and with `registry:2`. Nothing recorded moved
- M317 (tentative number): the fingerprint epoch 5. An image service's launcher and its `hydo-oci`
  helpers mount the shared tree, the system folders and the service's `mounts:` in one block per
  boot under one lock. So a readiness check no longer binds `/dev` again over the `/dev/shm`
  tmpfs. On hvx seven PostgreSQL image services showed the race before
  the fix and not after it. Images built at epoch 4 keep their launchers and values. Every
  recorded value waits for the pass before 0.5.0 (open item 105)
- M319 (tentative number): the ClickHouse runs that ended `TIMEOUT workload` after 900 s were
  the guest's clock on hvx, not its agent. `refined-jiffies` counts a tick as 999,848 ns, and the
  periodic tick sets ticks 1 ms apart. So a tick is due 19 ms ahead after 2 minutes, and a busy
  guest's clock nearly stopped. `guest.exact_tick: true` boots it with `clocksource=jiffies`;
  seed 20 then ends with finding 1's verdict. Nothing recorded moved
- M321 (tentative number): two tests that only Linux ran, and command output without a pipe. On
  Linux the launcher test of M317 replaced its own folder's path with the scripts' `/tmp/hydo`.
  The registry test of M320 left image files that let a wrong password pass. Both
  tests are fixed; hydo's code was right. `host_cpu` and `available_mib` read `sysctl` and
  `vm_stat` through a file, so a pipe that another child inherits no longer keeps them waiting.
  Nothing recorded moved
- M322 (tentative number): `hydo update`, `hydo skill update` and `hydo doctor` under GitHub's
  rate limit. They send `GH_TOKEN`, `GITHUB_TOKEN` or `gh auth token` to `https://api.github.com`
  only, and never show it. At the limit the commands say so in one line, with the reset time
  and how to lift it, and exit 4; the doctor stays quiet. One request per command, and a kept
  answer of 10 minutes. Nothing recorded moved
- The 0.4.1 release (no milestone number): 0.4.0 with Milestones 315 and 316, cut from 0.4.0's
  release commit on the branch `release-0.4.1`. The version raised, `hydo-world`,
  `hydo-world-tls` and `hydo-grpc` re-pinned, and the released project schema is the current
  one. The examples are re-recorded at epoch 4: 9 images on hvx and 9 on the Mac moved, as at
  0.4.0. Release step 6a checked the changed pages. Both releases are built twice to the same
  bytes, and the Mac one is signed and notarized. They are verified on hvx, the Mac and KVM (six of
  GitHub's runners). Published on 2026-11-19 with the skill release `skill-v2.4.0`; the branch
  is merged into `main`
- M325 (tentative number): the busy Keeper threads of the ClickHouse runs are a ClickHouse
  candidate. A server that gives up its session sends `Close` and closes its socket. A Keeper
  without a quorum cannot answer, and its handler polls the closed socket without a pause until
  the session timeout of 30 s. On hvx with `guest.exact_tick` two such threads of `keeper2` took
  a third of the guest's CPU. No report found; nothing posted. Nothing recorded moved
- M324 (tentative number): three gaps of a user's onboarding with 0.4.0, each its own commit.
  `hydo compose` writes `root.share_images: true` commented out for services of one image, and `hydo build` warns
  when the roots exceed the Mac's guest RAM or hvx's disk. Each problem of an exploration
  names the `hydo run --out` of its run directory, and `hydo inspect diagnose` of the
  exploration reads it. The clock audit leaves out test code and ranks the code of the Cargo and
  Go programs that the services run first. Nothing recorded moved
- M323 (tentative number): hvx's guest clock right by default from the fingerprint epoch 5. An
  x86_64 image built at epoch 5 boots with `tsc=reliable` and a virtual TSC step of 1 µs, so its
  clocks follow the TSC exactly and read in steps of 2 µs. `clocksource=jiffies` ran a busy
  guest's clock at 0.44, and `tsc=reliable` alone made a read cost 82 µs and broke ClickHouse's
  start. Epoch-4 images keep their values; every epoch-5 hvx value waits for the pass (open item
  105)
- M326 (tentative number): what M318 left of the third `hydo fuzz` evaluation, each its own
  commit. A test module that does not build names its cause in the user's files, and a private
  field's refusal names the `build` line with the crate's constructor. Contracts take bit
  operators, two lists of one length and `{ .. }` patterns; `--fn codec::`, `&'static mut`,
  glob imports and more closure shapes work. The six crates kept every verdict. Nothing
  recorded moved
- M327 (tentative number): a fourth evaluation of `hydo fuzz` by a new user, on semver, base64,
  smallvec, time, textwrap and ordered-float. hydo fuzzed 71 of 88 contracted library functions
  and all 60 property functions, and reproduced 3 known upstream issues, none new. A list of
  unread `A::Item` values gives a false `broken`; associated types of a type parameter, private
  error fields, and fallible or argument-free constructors stop contracts on the API. Nothing
  recorded moved
- M328 (tentative number): small fixes from a user's second onboarding round, each its own
  commit. `hydo explore` exits 5 when it refuses before any run, with a JSON line. `hydo
  inspect stop --all`, sessions named with their memory and age, a 300 s idle time, `.id` at
  the top, and a hint after the second one-shot call. Failure classes name the fault families
  without a power cut. `hydo save` says what unconfirmed means. A root too big for guest RAM
  and a used-up exit budget get their own verdicts. Nothing recorded moved
- M329 (tentative number): three gaps of a user's onboarding with 0.4.1. The s3 emulator's
  proxy keeps the service's `Content-Length` and whole bodies, so uploads through it no longer
  vanish (open item 162). rclone answers conditional writes 412 as S3 does, and the routes
  `put_if_absent` and `put_if_match` let an `H=` rule answer them 412. Both releases ship the
  shell assertion SDK, and `hydo guide hydo_assert.sh` prints it. Nothing recorded moved
- M330 (tentative number): what a user's second onboarding round of a distributed query engine
  taught. `hydo guide strategies` gains four entries: production's topology, the features behind
  a flag, the checks of how each unknown outcome ends, and pauses of a service past its failure
  detector. The skill and the playbook ask for production's shape and for promises from the
  manifests when no owner answers. They read the build's RAM warnings before the first run and
  ask for a second round before a report of no bugs. The skill's version is unchanged. Nothing recorded moved
- M331 (tentative number): each image service has a `/tmp` of its own from the fingerprint epoch
  5. Open item 147 blamed `root.share_images` for TiKV's lock files that met in `/tmp`. But every
  image service bound the guest's own `/tmp`, shared or not, as three services of one image
  showed on the Mac at epochs 4 and 5. The service's `/tmp` is now `/tmp/oci/<service>`, with
  `/tmp/hydo` bound inside. `hydo compose` writes `share_images: true` again: three Dragonfly
  services left 241 MiB more guest RAM with it. The 7 images with image services wait for the
  pass (open item 105)
- M332 (tentative number): the onboarding skill has hydo's version. Its four version fields equal
  `hydo/VERSION`, and `skill_check::` fails when they differ. From 0.5.0 on the release
  `v<version>` carries `hydo-skill-<version>.tar.gz`, and `hydo skill update` and `hydo update`
  take the skill from the same release list. A skill of the old line 1.0.0 to 2.4.0 counts as
  older than any hydo version. The `skill-v` releases go after 0.5.0. Nothing recorded moved
- M333 (tentative number): the fixes of the fourth `hydo fuzz` evaluation, each its own commit.
  No comparison with an unread value breaks; `A::Item` resolves through the `with` line's type;
  an error with a private module's field builds. `build` lines take no arguments and fallible
  constructors, and the refusals name lines that build. The `with` types reach parameters'
  types. On the evaluator's first contracts hydo fuzzed 76 of 88 against 51, and all three known
  issues showed again. Nothing recorded moved
- M334 (tentative number): the failing run's own frames, and the pages read back. Every run of a
  walk keeps a small screenshot of every action with its sentence. A failing run keeps the
  Playwright trace of every step, and a power cut takes them along. `hydo report --html` shows them
  as the run's timeline. `browser.read_back` checks that the pages show every object the server
  acknowledged, also after a power cut. On hvx it found Vikunja's lost tasks from the home page
  alone. Nothing recorded moved
- M335 (tentative number): copy-on-write guest RAM on the Mac engine. A snapshot is a RAM base:
  a file named by its bytes, which the workers of one exploration share. Guest RAM is mapped from
  it privately, so a worker holds the pages it writes, 68 MB instead of 4,118 MB for a 4,096 MiB
  Redis guest. The explorer counts the shared part once and lets as many workers boot at once as
  fit. Redis at 4,096 MiB ran 60 seeds in 54 s on 3 workers instead of 297 s on 1. Every
  recorded Mac value of the two release images held. `HVM_RAM_SHARE=0` turns it off. Nothing
  recorded moved
- M336 (tentative number): statistics of an exploration. `stats.json` holds the curve of new
  behaviour with a judgement, the cost by role and by worker, the faults drawn against
  `faults:`, and how many runs fit in a budget; `hydo explore --merge` merges it. `hydo stats`
  prints it, and `hydo report` and its page show it with inline SVG charts. The Redis
  quickstart's seeds 1-60 on the Mac engine were flat over the last 15 runs, and its 2-part merge
  gave the same curve. Nothing recorded moved
- M337 (tentative number): research on shared beginnings of runs. On 13 hvx explorations the
  first runs shared 0.07 % of their time, because each schedule's seed, composition, walk, and
  early first fault reach the guest at once. Other draws would save 3 % to 11 % and lose the
  early faults of 69 % of the failing runs. Shrinks share 10 % to 43 %. A no-go for a tree of
  snapshots; the first version to build takes the result of a repeated schedule. Nothing
  recorded moved
- M338 (tentative number): four fixes at the fingerprint epoch 5, each its own commit. An arm64
  root keeps an image's hard links (the busybox image: 259 MB to 6.4 MB of initramfs). The
  root's estimate counts the whole root and the compressed archive, so PostgreSQL in 1,024 MiB
  warns. An image service binds `/sys` recursively and sees cgroup2's files. A timed pause of
  threads leaves out a thread that ended and takes the largest session. The pinned reproducers
  kept their values; every epoch-5 value waits for the pass (open item 105)
- M339 (tentative number): three explorer and command-line changes for 0.5.0, each its own
  commit. A first run or shrink candidate whose schedule ran before takes the earlier result
  without a VM, and drawn schedules write `dseed=0` where the seed decides nothing. The explorer
  shrinks a service that does not start again and a workload that does not end, but not the
  system's detection of damage unless asked. `hydo run`'s memory refusal exits 5. Nothing
  recorded moved
- The 0.5.0 release (no milestone number): prepared, not published. The version is raised
  with the skill's four version fields, `hydo-world`, `hydo-world-tls` and `hydo-grpc` are
  re-pinned, and the released project and results schemas are copied. Every recorded value was
  re-recorded at the fingerprint epoch 5 on hvx, the Mac and KVM, and nine verdict changes were
  decided. etcd issue 14685's second symptom is in the list again. Both releases were built
  twice to the same bytes, with the skill's archive for the first time. The Mac one is signed
  and notarized. Both were verified on hvx and the Mac, and open item 105 is empty
- M340 (tentative number): shrinks from snapshots. The reruns and the shrink candidates
  snapshot where a step range or a composed round starts. A later candidate on the same worker
  continues from the deepest one its controller reaches. `--check-continued` compares each with
  its run from S1. Every compared run matched on the Mac engine and on KVM. It is on by default
  with KVM, where the shrinks took 1 % to 7 % less, and off on the Mac, where they took longer.
  Mac snapshots mid-run skip the RAM tree hash and the new mapping. Nothing recorded moved
- M341 (tentative number): 0.5.0's features on the engines that had not run them. On hvx the
  statistics and their merge of shards, the repeats, the error shrinks, TIMEOUT shrinks, the
  recursive `/sys` of an image service, and the s3 proxy held. The s3 proxy held on the Mac
  engine. On KVM all of these and the filmstrip and read-back of web-shop and Vikunja held. A
  run past its engine's limit has no fingerprint, and the report says so now; `hydo
  explore --schedule` does not shrink, and the guide says so now. Nothing recorded moved
- M342 (tentative number): the onboarding of Prometheus v3.16.0 on hvx: an agent, and a central
  server with remote write, out-of-order samples, blocks of one minute, and snapshots. One new
  candidate, not posted: a snapshot with the head lacks every out-of-order sample of the head,
  in every run without faults. Two known bugs with new details: after a step back the scrapes
  keep one timestamp (#8312), and remote write holds back new samples (#11496). Acknowledged
  samples held under every fault kind. Nothing recorded moved
- M343 (tentative number): the GreptimeDB v1.3.1 onboarding on hvx, in cluster mode with region
  failover, the WAL in Kafka and the data on hydo's S3 emulator. Every acknowledged row held,
  once and with its value, under every fault kind but a power cut of the guest, and through
  failovers, migrations, and DDL. One new candidate, not posted: a short copy in a datanode's
  manifest cache stops the datanode at every start. Nothing recorded moved
- M344 (tentative number): `hydo rules scan --kind writes` lists the routes of a project's API
  that write, with each handler's file and line and why it counts. It reads the router code of
  Rust, Go, JavaScript, Python and Java, `.proto` files and gRPC servers, and OpenAPI files. It
  groups the routes by resource and ranks durable writes before logins and metrics. On six
  examples' sources 109 of 114 sampled routes wrote, and every known write was listed. The skill's
  workload step runs it. Nothing recorded moved
- M345 (tentative number): three explorer changes from automated onboardings. `hydo explore
  --reactive-at <event>` tries every delay of a range with each action, one schedule per seed,
  and `A=<event>#<k>` acts at a later record. Options the engine or the image cannot use are
  refused before any VM, one line each. `hydo report A B C` lists several explorations'
  problems once each. Meilisearch's swap ran twice at schedule 29 of the aimed grid, against
  seed 101 blind. Nothing recorded moved
- M346 (tentative number): a ready-made claim of the messages check, `acked_outcome`. Every
  acknowledged send ends succeeded in the read-back's `status` records, or failed with an error
  the client causes. No final state contradicts its recorded effect. The Meilisearch example
  declares it, and its finding 2 and an index deletion that runs twice after a kill break it on
  the Mac engine. Nothing recorded moved; the example's own fingerprints are new
- M347 (tentative number): two gaps of a user's test project. On a Mac, `hydo compose` refused
  an image with only a linux/arm64 build unless `--from-docker` was given, because it asked for
  amd64 too. Such an image is imported now, with its settings from the arm64 build. A warning
  says that it runs on the Mac engine only, and fetch-images.sh stops on an x86_64 machine. `hydo compose --help` names `--from-docker`. Nothing recorded moved
- M348 (tentative number): five gaps of recent onboardings, each its own commit. `guest.path:
  true` gives the commands hydo starts a `PATH`, so a program finds `hydo-oci` by name; it is the
  default from the next epoch. A failing composed command leaves its last lines in `one.log`,
  and the diagnosis writes the workload's output to `logs/`. On hvx a boot past 16 MiB of agent
  lines ends at once with an ERROR that names the error-log scan. `hydo explore` refuses an
  option that draws nothing. The saved Meilisearch regression `+14` fails on M346's image, so it
  stays. Nothing recorded moved
- M349 (tentative number): the onboarding of Garage v2.5.0 on the Mac engine, three nodes with
  replication factor 3. Two new candidates, not posted. After a node comes back, ListObjectsV2
  and ListMultipartUploads list deleted keys and aborted uploads for up to 10 minutes, because
  each node filters its copy before the merge. A cluster formed with `garage node connect`
  loses its peers at a power loss in its first minute. A CopyObject after a backward clock step
  has no effect, fixed on `main-v2` but not released. Nothing recorded moved
- M350 (tentative number): the three gaps of the Garage onboarding, each its own commit. `hydo
  rules scan --kind writes` reads Rust enumerations of endpoints and lists Garage's 42 write
  routes with their handlers; the six projects of M344 keep their lists. The clock audit lists
  wall-clock readings kept as an order or a version of data, and names Garage's CopyObject; the
  known places of Valkey, Temporal, and River keep their ranks. A messages claim with nothing to
  judge beside one that judged is no vacuous pass. Nothing recorded moved
- M351 (tentative number): the onboarding of Apache Kvrocks 2.17.0 on the Mac engine, a master
  and two replicas with `WAIT 2` and failovers by the client. Two new candidates, not posted. A
  node that has just rejoined by a full synchronization does not start again after a power loss,
  because the fetched checkpoint is never synced. After a backward clock step, `WAIT` answers 0
  for the step's length, because a replica's acknowledgement waits for the wall clock. Nothing
  recorded moved
- M352 (tentative number): the work of Milestones 345, 346 and 348 on KVM, on three Intel runners.
  The aimed grid over Meilisearch's swap found the swap that runs twice, and the grid over the
  index deletion broke `acked_outcome` by the deletion's effect at 6 ms. Every failure ran again
  with its fingerprint, and both hosts' models gave the same values. The refusals stopped with
  status 5 before any run. Nothing recorded moved
- M353 (tentative number): the fingerprint epoch 6, the first step of the next release. An
  image built at epoch 6 carries the first boot's outcomes into the recovery boot after a power
  cut (`guest.outcomes_after_cut`, open item 62 closed). It gives the controller's commands a `PATH`
  (`guest.path`). A manifest's `false` turns either off. An image built before keeps its
  epoch's defaults. Every epoch-6 value waits for the 0.6.0 pass (open item 105)
- M354 (tentative number): the s3 emulator keeps its acknowledged writes across a power cut.
  `durable: true` on an `s3` entry gives its folders ext4's attribute `S`, so rclone's writes,
  renames and deletes reach the disk before it answers. On the Mac engine the new example
  `checkout/hydo-s3-cut.yaml` lost 10 to 13 acknowledged writes at four power cuts without the
  key, and none with it. Opt-in; nothing recorded moved
- M355 (tentative number): seven gaps of the Kvrocks onboarding, each its own commit. A reaction
  that never fires is named in the run and counted in an exploration. `--reactive-at`'s seeds are
  cells, and the words say so. The clock audit follows a C++ wrapper of the clock and names
  Kvrocks's finding 2. The write scan reads command tables (142 Kvrocks commands). A failed
  restart after `L=` quotes the log. A regression names its build parameters (`# params:`), and
  `powerloss-<svc>` is a reaction. Nothing recorded moved
- M356 (tentative number): the onboarding of Apache Pulsar 5.0.1 on hvx: three ZooKeeper servers,
  three bookies, and two brokers. Deduplication and transactions are on. With pulsar-client-go
  v0.21.0 an aborted transaction's messages are delivered (known, pulsar-client-go#1498). The
  transaction coordinator has two new bugs. After a restart, a transaction that a crashed client
  left open waits for a transactional client. After a clock step back it waits the step's length.
  Meanwhile its partitions deliver nothing after it. Nothing recorded moved
- M357 (tentative number): a ClickHouse candidate from an automated onboarding, verified on hvx.
  After a power cut, a `MODIFY COLUMN` of a column that a later `DROP COLUMN` removed fails for
  good. Every later mutation of the part waits behind it. The variant
  `clickhouse/single/` fails `disk=cut | run C=6` and passes with the merge fsync on. Nothing
  recorded moved
- The 0.6.0 re-recording pass (no milestone number): every value of the list at the fingerprint
  epoch 6. It covered hvx (43 images, 141 runs), KVM (6 images, 19 runs, AMD values) and the Mac
  (21 images, 76 runs). Every image built twice the same, and every run gave one result twice;
  every value moved. Six verdict changes were decided. One was accepted (the same class). The
  others got new schedules: the nats turn boundary, both symptoms of etcd issue 14685, the KVM
  Redis power cut (`C=11 R=everysec`), and Qdrant's KVM pause (179 ms). No Mac verdict changed. The pinned
  reproducers' epoch-6 images are in `~/hydo/build/rel060`. Open item 105 is empty
- M358 (tentative number): the features of `main` since 0.5.0 on hvx and KVM (Intel and AMD
  runners). The epoch-6 outcomes reached the recovery boot, and a Go program ran `hydo-oci` by
  name. `durable: true` kept every acknowledged s3 write across `C=` and `A=` cuts, and on hvx
  across `cf=` cuts. On hvx a full buffer of agent lines ended its run in 35 s. The note of an unfired reaction,
  `powerloss-<svc>`, `# params:` and the aimed Meilisearch grid held, with no vacuous pass. One
  fix: a checkout's hydo ran the release's hvx engine. Nothing recorded moved
- M359 (tentative number): a new user's trial of 0.6.0's features on NSQ v1.3.0, on the Mac
  engine (`docs/design/0.6.0-user-trial.md`). Every feature gave a first result from the guide
  alone. The worst friction was a messages check's ERROR about a missing `drained` record that
  was there. Also `no-loss` passes a received message that never came back, and `hydo save`
  writes no `# params:` and drops findings of one filename. Three NSQ candidates, not posted.
  Nothing recorded moved
- M360 (tentative number): the trial's frictions, each its own commit. The messages check
  judges a group by what it received and names the real cause of its ERROR. `no-loss` with a
  lease judges a received message that never came back. `hydo save` writes `# params:` and keeps
  every finding. A problem's command is its minimal schedule, and the property table counts long
  violation records. `hydo stats` refuses two folders. A target folder outside the checkout
  knows its checkout. `hydo ci run` names left-out regressions, and `--reactive` draws one
  service's power loss. Nothing recorded moved
- M361 (tentative number): the equivalence corpora of hydo-manifest and hydo-build pass again,
  on the Mac and on the bare-metal machine. Each mismatch was a list of known keys or a mutant
  of the Meilisearch manifest that M346 changed. The tests answer from a copy of the
  repository's own files and leave out the host-dependent `root.files` warning. Each file's
  mutants have their own seed. Their goldens and three answers of `cli.jsonl` are recorded
  again; no product code changed
- M362 (tentative number): the NSQ project of the 0.6.0 trial as the example `nsq`, with hydo
  0.6.0 on the Mac engine. New: a kill of `nsqd` in a new topic's or channel's first seconds, or
  a power cut soon after, loses its messages. go-diskqueue starts a queue empty when its metadata
  file is not on the disk yet. Known: a kill loses a message in flight (nsqio/nsq#1386,
  documented), and a backward clock step holds every publish (#1124). The trial's aimed schedule
  was the first finding, not the in-flight loss. Nothing recorded moved
- M363 (tentative number): a test that every topic of `hydo guide --list` prints text of its
  recorded size, and the 0.6.0 trial's smaller frictions, each its own commit. The import's
  placeholder names the service that takes the writes, and the clock audit a known service. The
  Go SDK has `Drained`, and `hydo inspect diagnose --text` prints lines. A problem names the
  faults after a long `W=` word, and `hydo save` names the default build parameters. Nothing
  recorded moved
- M364 (tentative number): the onboarding of SeaweedFS 4.55 on hvx with the released hydo 0.6.0.
  It runs three Raft masters, three volume servers with replication `001`, a filer, and S3.
  With the filer's fsync rule no acknowledged write was lost in 342 schedules. That includes
  power cuts aimed after acknowledgements and compactions. Without it power cuts lose writes, the
  documented trade-off. Damaged files stop their server, by design. No new bug. Nothing
  recorded moved
- M365 (tentative number): one findings store for every run. `hydo findings record` records a
  plain `hydo run` or `hydo explore` into the history store of `hydo ci record`, in its format.
  `hydo findings list|show|history [--json]` read each finding's line of runs, and
  `--record-findings` records at the end. On the Mac a run, two explorations and two replays gave the line new,
  failing, not found, fixed, back again. Nothing recorded moved
- M366 (tentative number): the onboarding of Typesense 30.2 on hvx, three Raft nodes. Three new
  candidates, not posted. A node that replays its log after a kill applies a delete by a filter
  in batches out of order. It then lacks acknowledged documents for good. After a backward clock step
  an export of more than one batch stops after its first part, for the step's length. A failure
  of the leader then brings no election. Nothing recorded moved
- M367 (tentative number): the gaps of the NSQ and SeaweedFS onboardings, each its own commit.
  `--check` counts the services' own file systems. A stopped `hydo explore` stops its engines and
  names their pids. `hydo save` keeps one regression per finding, and the write scan reads
  gorilla/mux chains and a switch on the method. The verdict names a check that judged, `hydo
  stats` counts `disk=cut` with the cut, and a failed check keeps the services' logs. `inspect
  exec --service` enters an image service's root, and the guide names the FIPS limit. Nothing
  recorded moved
- M368 (tentative number): the gaps of the Typesense and Pulsar onboardings, each its own commit.
  A console that hvx cut warns, and a messages claim it breaks is an ERROR that names the cut. A
  process may have several operations in flight (`<process>#<op>`). A group's primary is asked
  for 30 s. The shrinker leaves out storage faults it does not need and keeps a reaction delay
  whose check's words change. The write scan reads C++ registrations, a folder of two images
  takes one, and a kept `ipv4_address` gives no warning. Nothing recorded moved
- M369 (tentative number): the onboarding of rqlite 10.8.0 on hvx, three Raft nodes, with a
  list-append check at strict serializability beside the messages check. One known bug was
  reached: a queued write with `wait` is answered 200 after the queue dropped it, at a kill or a
  slow link of the leader (rqlite#3027, open). Two new candidates, not posted. A graceful stop of
  a node loses the queued writes that it has answered. A node removed while it was down
  never joins again after its restart. A list-append check in a file is dropped when hydo.yaml
  has `checks:`. Nothing recorded moved
- M370 (tentative number): the onboarding of RabbitMQ 4.4.1 on hvx, three nodes with quorum
  queues and a stream. Two new candidates, not posted. A power loss of one node while a second
  node is paused loses a confirmed message of the stream for good. The election leaves out the
  third node, which holds it, and that node deletes its copy. After a
  backward clock step, a kill of the stream's writer leaves the stream without a writer for the
  size of the step. A power cut of the whole guest loses unsynced stream data, as documented.
  Nothing recorded moved
- M371 (tentative number): the onboarding of Microsoft Garnet 2.2.14 in cluster mode, three
  primaries with one replica each, on hvx, and on KVM. New: a failover right after a slot migration
  into the same shard leaves the slot without an owner on every node, for good. With Garnet's
  default `--cluster-replication-reestablishment-timeout 0`, a replica never replicates again
  after its primary restarts, and it reports its link up. A power cut loses acknowledged writes
  with the default device (known, #2281). Transactions, scripts, and expiries held. The three
  untraced failures were traced later. A replica stops answering under `--aof-commit-wait`. A
  failover of a migration's source gives a slot two primaries. A replica's AOF file is damaged
  below its new tail. Nothing recorded moved

- The 0.6.0 release (no milestone number): prepared, not published. The version is raised with
  the skill's four version fields, `hydo-world`, `hydo-world-tls` and `hydo-grpc` are re-pinned,
  and the released schemas are copied. The re-pins moved 9 hvx and 9 Mac images (docs/REBASELINE.md
  section 32), and no KVM image. A fresh reader's review found `hydo guide strategies` empty since
  the Pulsar merge; it is restored. The release commit drops the build tree's path from `bin/hydo`.
  Both releases were built twice to the same bytes, the Mac one signed and notarized, and verified
  on hvx and the Mac
- M372 (tentative number): one service's own wall clock, a prototype on hvx. `clock: own` starts
  a service under hydo-clock, a tracer that hides the vDSO and answers its wall-clock reads with
  an offset; `T=<svc>@<at>:<change>` steps or drifts that clock alone. Time namespaces offset no
  wall clock. A lease example fails `T=n2@3:5` and passes `T=3:5`, twice with one fingerprint
  each; a read costs 40.5 µs of guest time against 4.4 µs. Nothing recorded moved
- M373 (tentative number): the NSQ, SeaweedFS and Typesense examples on KVM, on GitHub's AMD
  and Intel runners. NSQ (its first x86_64 run) and SeaweedFS gave the verdicts of the Mac
  engine and of hvx. Each schedule gave one fingerprint per CPU vendor. Typesense stops with SIGSEGV
  at every start: the KVM guest kernels have no `/proc/<pid>/io`, and its bundled brpc reads the
  file in a static initializer. The design page proposes kernels with I/O accounting at a new
  epoch. Nothing recorded moved
- M374 (tentative number): the gaps of the rqlite, RabbitMQ and Garnet onboardings, each its own
  commit. A history check file beside a `checks:` section is judged. A group may restart its
  killed members together (`restart: together`) and link them all (`links: all`, which `hydo
  compose` writes for one image's nodes). A relay's SIGKILL is hydo's in the diagnosis. The
  smaller ones: the Go SDK's version of `Drained`, a shared drain, and `T=<step>:+<secs>`. A
  warning names a `storage:` file system that its user cannot write, and the input key leaves
  out hydo's outputs. Nothing recorded moved
- The 0.7.0 release (no milestone number): prepared, not published. The version is raised with
  the skill's four version fields, `hydo-world`, `hydo-world-tls` and `hydo-grpc` are re-pinned,
  and the released results schema is copied. The re-pins moved 9 hvx and 9 Mac images
  (docs/REBASELINE.md section 33), and no KVM image. Release step 6a fixed two sentences. Both
  releases were built twice to the same bytes, and the Mac one is signed and notarized. They were
  verified on hvx, the Mac and KVM, where a runner rebuilt the Linux tarball byte for byte
- M375 (tentative number): one service's own clock in the explorer and on real systems. `hydo
  explore --service-clocks` draws steps and drifts of one service's clock from a stream of its
  own. The shrinker removes and halves them, and the clock audit proposes them; the explorer's
  goldens did not change. On hvx, TiKV's PD leader 5 minutes ahead and then killed blocks
  writers (known tidb#44822). One Typesense node 30 s behind loses a document for good after a
  delete by a filter (new). A Prometheus sender 10 minutes ahead loses its samples (by design).
  Nothing recorded moved
- M376 (tentative number): the fingerprint epoch 7. The Mac and KVM guest kernels get
  per-process I/O accounting as new builds beside the old ones. So an image built at epoch 7 has
  `/proc/<pid>/io`, which Typesense's brpc reads at start. `guest.proc_io: false` keeps the
  kernels of epoch 6, and an image built before keeps its kernels and values. On KVM Typesense's
  clean run passes and its three regressions fail as on hvx; the Mac kernels have no run yet.
  Every value of the list waits for the 0.8.0 pass
- M380 (tentative number): a ledger of the 223 findings of the onboarding examples
  (`docs/design/findings-ledger.csv`). Each row says how its finding came first and what it
  cost. A blind process
  exploration found 60 of the 105 bugs first, most within 20 schedules; the clock audit, the
  scan of write routes and explored settings found none. Clock steps were needed in a third of
  the bugs. A second commit adds the check that noticed each finding. The generic set of checks
  would have caught 63 of the 105 bugs. Business rules alone caught 19, and made 21 of the 30
  false findings. The page proposes a first hour and default oracles. Nothing recorded moved
- M381 (tentative number): the sync audit, `hydo rules scan --kind sync`. It lists the writes and
  renames that a system can answer before they are synced, and streams synced before their flush.
  It also lists `O_DIRECT` without `O_DSYNC`, settings that turn syncing off, and syncs on a
  timer. Each place has the answer that follows it and a power loss aimed right after that
  answer. Every one of 12 known
  places of hydo's findings was listed as `high`; 25 of 30 sampled places were real. Nothing
  recorded moved
- M385 (tentative number): the time to a first real run and to a first bug, measured from the
  records (`docs/design/time-to-first-bug.md`). An agent writes a client of about 1,200 lines,
  and a first clean run comes after a median of 23 to 68 minutes. Re-runs and shrinks take 85 %
  to 94 % of an exploration before its report. A generated client with the generic checks would
  reach 37 of the 105 bugs. The page proposes the report before the shrinks, then that client.
  Nothing recorded moved
- The 0.8.0 release (no milestone number): published on 2026-11-28 from `21710089`. The
  version is raised with the skill's four version fields. `hydo-world`, `hydo-world-tls` and
  `hydo-grpc` are re-pinned, and the released schemas are copied. Every recorded value was
  re-recorded at the fingerprint epoch 7 on hvx, the Mac and KVM (docs/REBASELINE.md section 35).
  Qdrant's KVM pause moved to 243 ms. Release step 6a fixed five pages. Both releases were built
  twice to the same bytes, and the Mac one is signed and notarized. They were verified on hvx, the
  Mac and KVM, where a runner rebuilt the Linux tarball byte for byte. The release branch is
  merged into `main`
- M388 (tentative number): a benchmark of 72 unexplained or late-explained failures for
  debugging tools (`docs/design/debug-benchmark.md`). By primary tool, the first divergence from a
  passing run serves 21, watchpoints 15, thread stacks 12, a message's path 12, and the existing
  logs 9. The page proposes stacks first, then the divergence, watchpoints, and the path, each
  with five first proofs. Nothing recorded moved
- M390 (tentative number): the walk through the pages signs in again when its session ends
  (`browser.explore.sign_in`), and clicks a checkbox through its label. It drags between lists
  (`browser.explore.drag`) and chooses a list's alike controls by their row's text. A reaction
  to the walk's records acts inside a step (`A=walk.action#<k>@<step>`), and `hydo explore` draws
  one for 40 % of a walking image's schedules; a run with a reaction had walked seed 0.
  A dropped clock step moves 5.4 of 72 actions of five Memos walks, 13.6 before. Nothing
  recorded moved
- M379 (tentative number): one service's own clock on the KVM engine, for an image of
  `guest.kernel: containers`. hydo-clock's feature `words` reaches the traced memory with
  `PTRACE_PEEKDATA` where `process_vm_readv` answers `ENOSYS`, and its default build keeps its
  bytes. The KVM engine refuses other images with `clock: own`. On four Intel and two AMD runners
  the lease example gave hvx's verdicts, one fingerprint per vendor, and Prometheus's `skew/` its
  by-design loss. Nothing recorded moved
- M382 (tentative number): the clock audit's blind spots. It reads bundled code (`vendor/`,
  `third_party/`, `deps/`, Bazel's external repositories) after the project's own, a library's
  timers first, and Erlang and Elixir. It follows a project's clock by data flow, cached clocks,
  Go's ticks and deadline chains, and stored readings compared later. Without a place it gives
  fallback schedules. Every missed place of six projects is named now. Nothing recorded moved
- M386 (tentative number): the onboarding follows the measured first hour of M380's ledger. The
  playbook's phase 3, the skill, and a new section "The first hour of exploring" of `hydo guide
  workflow` give one order. It starts with production's shape and the default checks before the
  first run, then 20 seeds of the process strategy without shrinks. Operator actions, aimed
  grids, and the audits as reading aids come after. `hydo guide strategies` ranks its entries by
  yield and adds which check noticed each bug. No code changed; nothing recorded moved
- M383 (tentative number): every guest thread's stack at any stop, read by the hypervisor without
  a change of the run. The engines' `DUMP` writes the vCPUs' registers and the guest RAM (hvx,
  no module change). `hydo inspect stacks` reads the kernel's task list through its own BTF and
  its `System.map`, and the kernel and user stacks. It reads a Go program's goroutines, the locks
  with their likely holders, and the cycles of waits. The example `deadlock` names both locks
  and both frames of a Go and a Rust deadlock, and `--check-run` proves the fingerprint
  unchanged. It gave M325's Keeper loop in one call, and the Garnet replica's 78 blocked
  workers. Nothing recorded moved
- M387 (tentative number): the report before the shrinks. `hydo explore` writes its report once
  the first runs and the re-runs are done. Each problem shows its failing run and command until
  its shrink ends, and the report is written again as each shrink ends. `--shrink-later` shrinks nothing,
  and `hydo shrink <explore dir> --problem N` shrinks one problem later in the same folder.
  Shrinks made later give the files of shrinks made as it went. Nothing recorded moved
- M384 (tentative number): the sync audit's new places run on hvx, each in a new manifest of its
  example. Power cuts right after an answer reproduced three known bugs at the first try. The
  SQLite engine of Garage loses acknowledged writes also with `metadata_fsync` (#1571), and
  ClickHouse reverts an acknowledged `ADD COLUMN` and `EXCHANGE TABLES` (#111348). A new Meilisearch
  database never starts again (#4584, which nobody had reproduced). New and minor: a Kvrocks
  backup that `BGSAVE` reported done is the older one after a power cut. Nothing recorded moved
- M378 (tentative number): the onboarding of Apache RocketMQ 5.5.0 in controller mode: a
  NameServer with the controller and three brokers. It ran on hvx and on KVM. New, a clock effect:
  after a backward step the broker writes no commit or rollback records of transactions. So the
  check stores a committed transaction again at every interval, or checks none. Known in its parts:
  a power cut leaves the slaves' epoch files empty, and they never start again. Known: a failover
  moves consumer offsets back by up to 10 s. Nothing posted, nothing recorded moved
- M377 (tentative number): the onboarding of CockroachDB v26.4.1 on hvx, three nodes, with one
  node's own clock (`clock: own`). New: one node's clock 1 s off, ahead or behind, stops the two
  healthy nodes too. A healthy node of three counts two clocks, and one bad clock of two stops
  it. At 300 ms every rule held. Known (#25109): a step back of 300 s and a restart of every node
  leave the cluster unavailable for longer than 180 s. Not traced: a store full of unflushed
  WAL files. Nothing recorded moved
- M391 (tentative number): which web-app bugs 15 self-hosted web apps report on GitHub
  (`docs/design/web-bug-benchmark.md`). Of 343 bugs drawn at random, 86 % need one user and no
  fault. Stale pages and answers in another order are 12, outside services 9, upgrades 8, time
  zones 7, two users 6, and backend crashes 0. The page proposes a reload check, then two
  browsers, a browser time zone, upgrades of image services, reordered answers, and partitions.
  Nothing recorded moved
- M395 (tentative number): the Mac engine's shared guest RAM (M335) is off by default on macOS 27
  and later. On macOS 27.2.1 the kernel panicked twice in `hydo-hvm` with `[SPTM]
  VIOLATION_ILLEGAL_DOWNGRADE`, the page-table monitor refusing a permission change. With the
  sharing off, 34 schedules of the Redis example ran without a panic. `HVM_RAM_SHARE=1` turns it
  on again. Nothing recorded moved
- M394 (tentative number): the live map of the code an exploration reaches. `all_functions: true`
  watches every function of a program with the Mac engine's one-shot breakpoints, and
  `result.json` gets each function's first run. `hydo explore --live` and `hydo report --live`
  serve a map of the code that shows what ran without a fault, only under faults, or never. A
  program that reads its own file met the breakpoints, so pages with them are execute-only, off
  on macOS 27 (`HVM_BRK_PROTECT`). On Blnk 15 of 30 runs with faults kept their fingerprints, all
  30 without; a Rust server kept all. Nothing recorded moved
- M392 (tentative number): upgrades of image services. Each version of a service from an image
  names its own image, and `U=` starts it on the service's data and mounts; `hydo compose
  --upgrade-to` pins it. `U=<target>@<at>~<ms>` switches while a step runs, so a walk's old
  pages meet the new backend. Vikunja 2.7.1 to 2.8.0 held with the pages open on hvx. A page
  opened during the downtime leaves a promise rejection unhandled, also after a plain kill.
  Nothing recorded moved
- M393 (tentative number): answers in another order, double submits, and offline pages. `H=`
  rules `order=<k>` and `twice` on fakes and HTTP proxies, `N=<svc>@<at>~<off>:<dur>` cuts one
  service's link while a step runs, and `browser.watch.answers` fails a page that shows an older
  answer than the newest. `hydo explore --answer-faults` and `--link-cuts` draw them. web-shop's
  planted search bug fails on hvx and was found blind; Vikunja ran through a proxy. Nothing
  recorded moved
- M397 (tentative number): the showcase page of the live map (`--showcase`), and the flow of
  first calls. The Mac engine reads x30 at each function's one-shot stop to name its first
  caller, and the page draws the code as a tree from the entry points that `--routes DIR` names.
  On Blnk 30 runs kept the fingerprints of M394's engine; the first run broke the atomic bulk.
  A video, a GIF and stills of the played-back exploration stay local. A follow-up adds the
  static call graph of the program's own code to the plan (arm64 `bl` and `b`). A new view lays
  every function out as a partition from left to right from the entry points, by those calls and
  the runs' first callers, with each root's coverage.
  Nothing recorded moved
- M389 (tentative number): the onboarding of Gitea 28.4.0 on hvx and KVM, the third web app of
  the walk. Rules judge its database, counts, search, Git repository, and tracked times. Two
  new candidates, not posted. A timer that runs while the clock goes back records a negative
  time. A power cut half a minute after a repository is created with a README leaves its branch
  broken, because Gitea runs Git without `core.fsync`. Nothing recorded moved
- M398 (tentative number): `hydo inspect stacks` on the KVM engine. The engine answers `DUMP` with
  hvx's file. `kernel-symbols.nix` makes each epoch-7 KVM kernel's `System.map`, and its layouts
  as BTF from a build with debugging information, to keep beside the kernel. No kernel or guest
  file changed. On GitHub's AMD and Intel hosts, with 1 and 2 vCPUs, the deadlock example gave hvx's
  locks, holders and cycle, and `--check-run --every 10` kept every fingerprint. Nothing recorded
  moved
- M396 (tentative number): the walk loads its pages again, walks with two accounts, and walks in
  two time zones. `browser.explore.reload_check` compares a fresh load of a page with the walk's
  page after an action. `second` walks a second account beside the first, with checks of leaks,
  of changes that reach the other account, and of lost updates. `zone` with `second.twin` repeats
  the walk in another zone and compares the saved dates. On hvx each planted bug of web-shop failed
  its check and its fix passed, and Vikunja's two accounts showed a lost update (a candidate).
  Nothing recorded moved
- The 0.9.0 release (no milestone number): prepared, not published. The version is raised with
  the skill's four version fields, `hydo-world`, `hydo-world-tls` and `hydo-grpc` are re-pinned,
  and the released project and results schemas are copied. The re-pins and Milestone 393's
  `hydo-world` moved 9 hvx and 9 Mac images (docs/REBASELINE.md section 36), and no KVM image.
  Release step 6a fixed the guide's engine notes, the quickstarts and the skill's compatibility
  line. Both releases were built twice to the same bytes, and the Mac one is signed and notarized.
  They were verified on hvx, the Mac and KVM, where a runner rebuilt the Linux tarball byte for
  byte. Open item 105 is empty
- M399 (tentative number): guided videos of web-app findings. `browser.explore.film: full` keeps
  a frame of 1920 by 1080 pixels after every action, with the element's box and click point.
  `show` opens the pages after a power cut, signed in, with the error boxed. `hydo report --video`
  makes an MP4 from a run's frames in the words of `hydo report`; Chrome and ffmpeg draw it. On hvx it
  made videos of Gitea's power cut, Vikunja's lost tasks, and web-shop's double order, each run
  twice with one fingerprint. Nothing recorded moved
- M400 (tentative number): an exploration without a fault kind or a known finding. `hydo explore
  --without <kind>` draws none of a kind and the shrinker never adds one. `--known-findings FILE`
  counts the failures of known keys and neither re-runs nor shrinks them. `faults:` and a check's
  claims take build parameters, which `hydo explore` reads with the image's values. On the
  scripted engine `--without corrupt` gave VictoriaMetrics's manifest copy file for file. A known
  finding saved 21 of 84 shrink runs. Nothing recorded moved
- M401 (tentative number): three faults that the explorer draws by itself. A graceful stop
  (`K=...:term`, `term-<svc>`, the kind `term`), power cuts and kills right after the writes of a
  walk's setup (`walk.setup_acked`, `--setup-faults`, ids from redirects), and a cluster's
  membership change (`groups[].remove:` and `add:`, `J=`, drawn by `--cluster-faults`). On hvx
  rqlite's finding 2 was found blind and shrunk to the stop alone, and NSQ kept its messages at a
  graceful stop. Gitea's finding 2 was found blind in 4 of 20 schedules. rqlite's finding 3 was
  found blind, and its shrink kept five other faults. Nothing recorded moved
- M402 (tentative number): onboarding without a hand-written client. `hydo onboard --auto`
  imports the Compose file and writes the plan of hydo's ready-made client `hydo-drive`. The
  client writes its own items to a Redis-compatible store or an HTTP API, known from the image,
  an OpenAPI description or the write routes. A messages check reads every acknowledged item back. Then it
  builds, runs once without faults, and explores 20 seeds. On hvx the first clean run came 37 to
  149 s after the start. The first exploration reached Dragonfly's findings 1 and 2, Valkey's
  finding 1 and Meilisearch's finding 2, and on the stranger ntfy a power cut lost its last
  acknowledged message. Nothing recorded moved
- M403 (tentative number): the onboarding of Weaviate 1.41.0 on hvx, three nodes with a
  collection of replication factor 3 and asynchronous replication. New: a node's power loss
  within about 30 s after a shard is created leaves the shard's `proplengths` file empty. That
  node never loads the shard again, and it reports `HEALTHY`. Two clock effects: after a step
  back, asynchronous replication holds back the objects written before it for the step's
  length. An acknowledged re-insert of a deleted object is removed when its time is earlier
  than the delete's. The first is posted as weaviate/weaviate#14107 (2026-11-30). Nothing
  recorded moved
- M404 (tentative number): the onboarding of Directus 12.7.0 on hvx, the fourth web app of the
  walk. It runs PostgreSQL and its Redis data cache as Directus's documentation deploys them. One
  new candidate, not posted. With `CACHE_AUTO_PURGE` the data studio reads its lists from the
  cache. Redis may start again from its periodic snapshot, after a crash of Redis alone or a power
  cut. Then the lists lack items that Directus acknowledged, because Directus never purges its
  cache at a start. Without Redis's snapshot the same schedules pass. Nothing recorded moved
- M405 (tentative number): one shrink per problem of a merged exploration. Parts explored with
  `--shrink-later` leave each problem of the merged list, and each new error kind, to one shrink:
  `hydo shrink <merged dir>`, or one machine per problem with `--problem N` in copies and
  `--fold`. `explore.yml` runs a shrink job per problem by default. A part whose engine never ran
  a schedule counts as not run (`unrun_seeds`). On the scripted engine the merged folder equals
  one exploration of the range. On GitHub's KVM runners Redis, Dragonfly, and Redpanda gave the
  old way's minimal schedules with 4 shrinks instead of 7, 3 instead of 10, and 12 instead of 16.
  Redpanda's failures had their minimal schedules after 53 minutes instead of 2 hours 40, and the
  run took 2 hours 18 minutes. Nothing recorded moved
- M403's follow-up, Weaviate's finding 3 with the nodes' own clocks. A client deletes an object
  through one node and inserts it again 9 ms later through another, with one link cut. The
  acknowledged re-insert is lost when the deleting node's clock is 20 ms ahead, and stays with
  10 ms. Posted as weaviate/weaviate#14110 (2026-11-30). The example's image changes, and its recorded values were not re-recorded
- M407 (tentative number): three fixes that many onboardings asked for. `hydo compose` takes a
  service's port from what the Compose project names before the image's first `EXPOSE` (112 of
  117 hand-written example ports, from 81). `hydo build --check` sizes the whole x86_64 disk as
  the build does and refuses one that hvx does not map. A fault at a group without a primary lets
  the run reach its checks, and the release's `guest/store.tar` message names `hydo setup`.
  Nothing recorded moved
- M406 (tentative number): each service's resources at its exit and at the verdict, read by the
  host from the stop's state. The engine writes the stop's RAM (`DUMP`). The host reads each
  service's threads, resident memory, and open files from it, and each `storage:` file system's
  use from ext4's counters, through the kernel's BTF and the ext4 module's. `result.json` keeps them
  (`resources`), and the diagnosis names a full file system and a service with far more threads
  than its peers. CockroachDB's first node: its store at 601 of 613 MiB when it exited with
  status 10 and 6. Garnet's replica: 90 threads against 16 to 20. Nothing recorded moved
- M408 (tentative number): bug campaign C onboarded Consul 2.1.0 (three servers, the key-value
  store and sessions) and n8n 2.49.9 (webhook workflows with PostgreSQL) on hvx. Two candidates,
  not posted. Consul: a server writes its "last seen" time at its start and every hour. It
  refuses to start when the wall clock is more than 168 h past that time. So a forward clock step
  of more than 7 days and a restart leave it down for good, and a power cut then leaves no
  server. n8n: a restart of PostgreSQL of about a second leaves acknowledged webhook executions
  `running` for good, because n8n tries their save twice and drops the run. Nothing recorded
  moved
- M413 (tentative number): two gaps of the n8n onboarding. `hydo build` reads zstd-compressed
  layers with a pure-Rust decoder, and an image with zstd layers gives the same disk as the same
  image made plain. A service's `restart:` policy is in force while hydo starts it again after a
  fault, so n8n comes back after PostgreSQL's restart. No recorded value of
  `hydo/onboard/recorded.json` moved
- M412 (tentative number): `hydo explain --why`, where a failing run first differs from a
  passing one. It names the first thing the system did differently beyond the schedule's faults,
  each service's log lines that only one run has, and every thread's stack there in both runs.
  On hvx it named RabbitMQ's stream writer of epoch 2 and Garnet's collision of config epoch 10.
  Nothing recorded moved
- M409 (tentative number): the test client on its own partition. With `client.partition: true`
  the folder's files, the test composer's plan and `client.files` are on a file system of their
  own on `/hydo`. On x86_64 it is partition 4, and on arm64 a second archive in the initramfs. A
  build whose other inputs did not change writes only that part. Its image is the full build's,
  byte for byte. On hvx a client change of the Redpanda example took 1.1 to 5.3 seconds instead
  of 144 to 150 seconds. On the Mac a composed Redis project took 0.13 seconds instead of 4.1.
  Nothing recorded moved
- M416 (tentative number): the KVM engine's scripted tests failed now and then on a busy Mac,
  with a fingerprint that differed from the pinned one. Two tests that started an engine in the
  same microsecond shared one temporary folder, and an engine could read the empty initrd that
  the other test had just truncated. Each engine of the tests now gets a folder of its own. The
  engine and the real KVM runs were not affected, and nothing recorded moved
- M415 (tentative number): a check reads the faults of its own run. With `guest.faults_file:
  true` every command gets `$HYDO_FAULTS`, one line per fault and per end of one with the guest's
  clocks before and after it, and the host sees the same lines as `HYDO-FAULT` records. The
  Prometheus example's rules read it instead of the build parameter `powerloss`. An image without
  the key runs as before, so no recorded value moved
- M418 (tentative number): thread stacks and the resource account on the Mac engine. The Mac
  engine answers `DUMP` with its vCPU's registers and guest RAM. The stacks' reader reads arm64
  guests: three levels of tables, arm64's `pt_regs`, frame records for the kernel stacks, and
  `adrp` references for the likely holders. `SYMBOLS=1` of the Mac kernels' scripts makes
  each kernel's `System.map` and `.btf`. On this Mac the deadlock example gave hvx's locks and
  cycles, and Garnet's replica showed 113 threads against 16 to 19. The 9 recorded runs of the
  release's Redis and Ledger examples kept their fingerprints with dumps and without them.
  Nothing recorded moved
- M414 (tentative number): bug campaign D onboarded Apache Kafka 4.4.0 and Mattermost 12.1.0 on
  hvx. Kafka ran as three KRaft nodes with idempotent and transactional producers and a consumer
  group. Mattermost ran posts, threads, and reactions with PostgreSQL. Two candidates in
  Mattermost, not posted. A channel header change writes back the channel's old message count
  over concurrent posts. A post whose separate counter update fails after its commit is never
  counted. Both keep posts out of the unread counts. Kafka held every promise; a power cut of all
  three nodes loses acknowledged records, as its default flush settings say. Nothing recorded
  moved
- M419 (tentative number): the releases ship the guest kernels' symbol files. The Linux tarball
  has the hvx kernel's `System.map` and the `System.map` and `.btf` of the four KVM kernels of
  epoch 7. The Mac tarball has both files of its three epoch-7 kernels. Each file is a pinned
  asset that `hydo setup` checks. An installed Linux candidate gave the four pinned reproducers'
  values on hvx with the resource account, and the stacks of a run. Nothing recorded moved
- The 0.10.0 release (no milestone number): published on 2026-12-01 from `8fb42cf0`. The version
  is raised with the skill's four version fields, `hydo-world`, `hydo-world-tls` and `hydo-grpc`
  are re-pinned, and both releases ship `guest/hydo-drive`. The re-pins moved 9 hvx and 9 Mac
  images (docs/REBASELINE.md section 37), and no KVM image. Release step 6a fixed the guide's
  engine notes, five guide topics, and the Mac quickstart. Both releases were built twice to the
  same bytes, and the Mac one is signed and notarized. They were verified on hvx, the Mac and KVM,
  where a runner rebuilt the Linux tarball byte for byte. The tag's workflow published the crates,
  `hydo-assert` and the Go tag, and the Homebrew tap names 0.10.0
- M417 (tentative number): bug campaign E onboarded ScyllaDB 2026.4.0 and Outline 1.13.0 on hvx.
  The ScyllaDB example has three nodes, writes at QUORUM and ALL, logged batches, and lightweight
  transactions. The Outline example has documents and attachments with PostgreSQL and Redis. Three
  candidates, not posted. On Outline an edit never gets a revision when a delete and a restore
  follow it within 5 minutes, without faults. An acknowledged upload on Outline's local storage
  is gone after a power cut a few seconds later. On ScyllaDB, held back: an applied lightweight
  transaction is missing on two of three replicas after a power cut, and the cause is not found.
  Nothing recorded moved
- M420 (tentative number): four gaps of the Kafka and Mattermost onboardings. A group's member
  that cannot come back alone while its peers are down now starts again with them. A guide
  topic names `restart: together`. Mattermost's restart during a database fault already passes
  with Milestone 413. An engine line that says the host has no memory gives the verdict `ERROR
  host out of memory`. The explorer runs such a schedule again or counts it as not run. An
  exploration no longer ends with exit status 141. Every composed command's output is kept in the run's
  directory. Nothing recorded moved
- M421 (tentative number): four small open items. The KVM engine's SPIN test counts the engine's
  checks of the SPIN limits, not host time, so a loaded host no longer fails it. The KVM kernels'
  `symbols-check.txt` has no hash of the debug `bzImage`, so `CHECK=1 SYMBOLS=1` passes, and the
  shipped files kept their bytes. `hydo explain --why --lines N` shows more of each log's own
  lines and picks those that name the other run's objects. The Compose import leaves out a
  `user:` placeholder such as ntfy's `UID:GID`. Nothing recorded moved
- M422 (tentative number): four gaps of campaign E. A reaction's power cut in a composed plan now
  comes when it is due, not after the composition's last round (a bug since M139). A service that
  dies of SIGILL is named with the guest's CPU level and the features no level lists, such as
  ScyllaDB's PCLMULQDQ. A service's own file system has an empty root without `lost+found`, so
  Redis 8 writes to it without a `setup:`. The workflow guide says how to replay a finding of an
  older client. Nothing recorded moved
- M423 (tentative number): campaign F, the Immich and Paperless-ngx examples. Three candidates,
  not posted. On Immich a photo uploaded again within seconds of a permanent delete is answered
  "duplicate" with the deleted asset. The deletion job then removes it, without faults. On
  Paperless-ngx a document that the API accepted is lost when the worker stops during its
  consumption. The originals of the last 30 s before a power cut download as empty files.
  Immich held every acknowledged upload across power cuts. Nothing recorded moved
- The 0.11.0 release (no milestone number): published from `4a50766d` on 2026-12-14. It raises the
  version in the skill too and re-pins `hydo-world`, `hydo-world-tls` and `hydo-grpc`. Both
  releases ship the guest kernels' symbol files of Milestone 419. The re-pins moved 9 hvx and 9 Mac
  images (docs/REBASELINE.md section 38), and no KVM image. Release step 6a fixed the upgrade line
  of docs/INSTALL.md and both quickstarts. It also fixed five guide topics and the manual. The full
  CI tier found two tests that failed on GitHub's runners. The KVM engine's SPIN test had a timing
  bound, and a SIGPIPE test cannot pass on macOS (open item 224). Both releases were built twice to
  the same bytes, and the Mac one is signed and notarized. They were verified on hvx, the Mac and
  KVM, where a runner rebuilt the Linux tarball byte for byte. The tag's workflow published the
  crates, `hydo-assert` and the Go tag, and the Homebrew tap names 0.11.0
- M424 (tentative number): the gaps of campaign F. A graceful stop (`K=...:term`, `term-<svc>`)
  sends SIGTERM to the service's main process only, as `docker stop` does. `hydo build --check`
  warns about four traps of image services: a top-level `env:` that they do not see, no
  `/dev/shm`, a folder written outside the mounts, and a PostgreSQL storage smaller than its
  WAL. It refuses a storage under 40 MiB. A run keeps the output of the
  `eventually_` commands, the checks and a failing `first_` command. `hydo repro --regressions`
  names a regression saved after the build. The recorded runs with a graceful stop can move
  (open item 105)
- M427 (tentative number): drivers for `hydo onboard --auto`. `hydo-drive` speaks NATS JetStream,
  S3, Kafka and HTTP with a sign-in, and SQL databases get `hydo sql-gen`'s workloads. The
  import gives every image service a writable `/var/tmp` and a non-root user a writable home,
  `--auto` fits the disk to hvx, and Kafka's members start together. On hvx, Directus, n8n,
  Mattermost and Kafka reached a clean run 3 to 5 minutes after the start, from the Compose file
  alone; Paperless-ngx stopped at its supervisor. `hydo-drive` is re-pinned (open item 105)
- M426 (tentative number): campaign H, with the examples `plausible` and `authentik`. One
  candidate, not posted. Plausible answers 202 for an event and keeps it in memory. It loses the
  event when the flush to ClickHouse fails: a restart or a stall of ClickHouse, or a pause of
  Plausible itself. authentik held every check in two rounds; its
  entrypoint `ak` (AWS-LC in FIPS mode) cannot start in the guest, so its Python programs run.
- M428 (tentative number): the gaps of the Plausible and authentik onboardings. `own_parent:`
  gives an image service's program a parent of its own that takes the signals a program sends
  its parent, so authentik's gunicorn runs unchanged. `ulimits:` sets a service's resource
  limits, and `hydo compose` writes them. `guest.violation_logs` keeps the end of each service's
  log after a failed verdict, and `hydo inspect logs` keeps the end of a long log. The hazards
  and the diagnosis name AWS-LC's FIPS mode. The two keys are defaults of the fingerprint epoch
  8; no recorded value moves (open item 105)
- M429 (tentative number): the operations of real findings for `hydo onboard --auto`. The plan
  of `hydo-drive` reads lists and their counts. It changes a parent while children are written
  and compares the parent's count with them, follows acknowledged jobs to their end, and keeps
  the ids that setup requests make. A loss that a system documents (Kafka without `fsync`,
  Redis's `appendfsync everysec`) is a known finding. On hvx, from the Compose file alone, n8n
  reached the example's executions left running in 10 minutes. Mattermost reached the channel
  count that loses posts in 7 minutes, and Kafka's 7 power-cut losses were known. Directus
  reached nothing. `hydo-drive` is re-pinned (open items 105, 229 and 231)
- M425 (tentative number): campaign G with the Plane and NocoDB examples. Four candidates,
  not posted. On Plane two creates with one `external_id` that arrive together both make a work
  item, without faults, so the API's duplicate check does not hold for a create sent again. A
  create during a RabbitMQ outage answers 500 but is saved, without its activity, and the API
  does not start again after a power cut that follows its restart. On
  NocoDB an attachment of the last 30 s before a power cut downloads as an empty file. Rows,
  bulk inserts, states, comments, and activities held. Nothing recorded moved
- M430 (tentative number): the Mastodon and Strapi examples of bug campaign I. In Mastodon 5.0.2 a
  favourite given right after taking it back is undone by the late `UnfavouriteWorker` job, and
  favourites at the same moment lose counts in `favourites_count`. In Strapi 5.66.0 an
  acknowledged upload is an empty file after a power cut, and a retried create duplicates a
  `unique: true` value (held back). Four candidates, none posted. `hydo onboard --auto` reached
  neither web app's API (open item 232)
- M431 (tentative number): the gaps of the Plane and NocoDB onboardings. With
  `guest.resolv_conf`, a name that `/etc/hosts` lacks fails at once instead of after musl's 5 s.
  `guest.ready_as_user` runs a readiness check's `hydo-oci` as the service's user. Both are
  defaults of the fingerprint epoch 8. `aliases:` keeps a Compose name with a hyphen in
  `/etc/hosts`, and a mount may take `/tmp`. `hydo repro --regressions` replays a regression of
  other build parameters on their build beside the image. The messages claim `effects:
  at-most-one` judges two records of one request. Nothing recorded moved (open items 105, 227
  and 233)
- M432 (tentative number): the gaps of campaign I. `hydo rules scan --kind writes` reads Ruby on
  Rails's routes, and `--auto` drives Mastodon (a token that `rails runner` makes) and Strapi (its
  content types and uploads). From the Compose files alone, Strapi's uploads emptied by a power cut came in 7 of 20 schedules, 10 minutes after the start. Mastodon's run found a thread whose `replies_count` missed 4 of its 22 replies, in 1 of 20 schedules. An `eventually` check stops waiting when it prints
  `HYDO-DECIDED`, or 60 s after its anchor when its violation is a known finding. `hydo build
  --check` warns about a folder that the image gives to the service's user, and `--auto` mounts a
  tmpfs there. A tree with too many files for `mke2fs`'s inodes gets an inode count, and the SQL
  checks wait for the database. Nothing recorded moved
- M433 (tentative number): the `Rocket.Chat` and Zulip examples of bug campaign J. A send to `Rocket.Chat`
  9.0.1 that fails after its insert is answered 400, but it stays in the room, uncounted. Its
  resend with the same `_id` is refused. A read of a direct room during a send leaves an unread
  count of 1 (held back). In Zulip Server 13.5 a backward clock step locks active users
  out with 429 for the step's length. A 30 s database stall drops a bot's outgoing webhook. Both
  are held back. Four candidates, none posted. `hydo onboard --auto` reached neither chat
  server's API (open item 235)
- M434 (tentative number): the gaps of campaign J. `writable: overlay` gives an image service a
  root whose changes go to a layer on the data disk. On hvx overlayfs is a module, and on the Mac
  and KVM the image boots the kernels for containers. `drop:` leaves paths out of an image's tree, and
  the Zulip example runs the published image with both. `hydo-drive` signs in into named headers
  (`token json <path> as <Header>`), `--auto` knows `Rocket.Chat`, and the route scan reads
  `API.v1.addRoute` and `API.v1.post`. The Mac's size estimate reads the layers' members near the
  room, and the diagnosis names `Rocket.Chat`'s air-gapped restriction. A re-pin of `hydo-drive`;
  nothing recorded moved
- The 0.12.0 release (no milestone number): published from `d9daf22b` on 2026-12-17. It raises the
  version in the skill too and re-pins `hydo-world`, `hydo-world-tls` and `hydo-grpc`, which moved
  9 hvx and 9 Mac images (docs/REBASELINE.md section 39) and no KVM image. The Linux release ships
  the overlayfs module of Milestone 434. Release step 6a fixed both quickstarts, and three
  directed schedules of Mastodon's and Strapi's results that failed `main`'s full CI tier. Both
  releases were built twice to the same bytes, and the Mac one is signed and notarized. They were
  verified on hvx, the Mac, and KVM. A KVM runner rebuilt the Linux tarball byte for byte only with
  the bare-metal machine's C compiler (open item 237). The tag's workflow published the crates,
  `hydo-assert` and the Go tag, and the Homebrew tap names 0.12.0
- M436 (tentative number): four examples of bug campaign K, the apps Vaultwarden, Uptime Kuma,
  Chatwoot and Twenty. `hydo onboard --auto` on each release's own Compose file stopped at step 4
  or before it (open item 239). A power cut rolls back acknowledged vault items in Vaultwarden
  1.37.5, and acknowledged monitors and heartbeats in Uptime Kuma 2.5.13. Both run SQLite with
  `synchronous = NORMAL` in WAL mode, and `FULL` passes the same schedule.
  In Chatwoot 4.20.3 a kill between a customer's message and the reopen after its commit leaves
  the conversation resolved. Twenty 2.72.0 answers 400 to writes whose database answer timed
  out, and the writes took effect. Four candidates, none posted; nothing recorded moved
- M435 (tentative number): the Compose import starts what Docker starts. A service without
  `depends_on` starts after the services that its environment or command names as a host. A
  one-shot container that no service waits for is a job that runs once for the data disk, in the
  setup of the service that needs it. MongoDB 5.0 and later get `guest.cpu: v3`. `--auto` on `Rocket.Chat`'s
  own Compose files passed its run without faults and found an uncounted message in 1 of 20
  schedules, 41 minutes from the start. The
  `Rocket.Chat` checks leave out their comparisons by time after a clock step back. Nothing
  recorded moved
- M436 (tentative number): four examples of bug campaign K, the apps Vaultwarden, Uptime Kuma,
  Chatwoot and Twenty. `hydo onboard --auto` on each release's own Compose file stopped at step 4
  or before it (open item 239). A power cut rolls back acknowledged vault items in Vaultwarden
  1.37.5, and acknowledged monitors and heartbeats in Uptime Kuma 2.5.13. Both run SQLite with
  `synchronous = NORMAL` in WAL mode, and `FULL` passes the same schedule.
  In Chatwoot 4.20.3 a kill between a customer's message and the reopen after its commit leaves
  the conversation resolved. Twenty 2.72.0 answers 400 to writes whose database answer timed
  out, and the writes took effect. Four candidates, none posted; nothing recorded moved
- Milestone 439 (tentative number): the pinned C compiler of the Linux release. The pinned
  nixpkgs's `pkgsStatic.stdenv.cc` from cache.nixos.org compiles ring's C and assembly in
  `bin/hydo` and `bin/hydo-fetch-image`, not the host's `cc` (open item 237). Builds with
  two host compilers and on a GitHub runner gave the same tarball. The model of a release's KVM
  workflow, `hydo/dist/linux/kvm-release-check.yml`, fetches the compiler. Nothing recorded moved
- M437 (tentative number): what `hydo onboard --auto` lacked on campaign K's four apps (open item
  239). The route scan reads Rocket's prefixes and ranks settings, credentials and AI pages after
  the data. The import fills in what the guides have a person do: the example `.env`, a test
  secret, a first-start setting or command, PostgreSQL without a password. A first start may run
  its migrations past its readiness limit while its output grows (`ready_while_output`).
  Vaultwarden is a known web app, and `hydo-drive` signs in with a form (a re-pin).
  `--auto` passed its run without faults on Vaultwarden, Chatwoot
  and Twenty and explored each; 6 of Vaultwarden's 20 schedules found its power-cut loss, and
  4 of 20 of Twenty's failed. Uptime Kuma stops at step 1 (`Socket.IO`). Nothing recorded moved
- M440 (tentative number): the Mac engine runs what only hvx ran. The keys of Milestones 428 and
  431 work there. `writable: overlay` needed a fix: the Mac's image booted the default kernel,
  which has no overlayfs. The arm64 build now picks the kernel for containers. `hydo onboard
  --auto` ran Directus and Mastodon with the arm64 `hydo-drive`, after a person raised
  `guest.ram_mib`, because the import's guess leaves out the Mac's root in RAM (open item 241).
  Nothing recorded moved
- M443 (tentative number): s6-overlay's process 1, and the Mac's guest RAM under `--auto`.
  `pid_namespace: true` starts an image service as process 1 of a PID namespace of its own, as
  Docker does, so s6-overlay's `/init` starts. `hydo compose` writes it for such images, and such
  an image boots the Mac and KVM kernels for containers. `--auto` raises `guest.ram_mib` when the
  Mac's root does not fit. Karakeep's own Compose file passed both under `--auto`, and Syncthing
  of the LinuxServer project ran under kills, stops, pauses, and power cuts. Nothing recorded moved
- M442 (tentative number): four examples of bug campaign M on the Mac engine. The apps Actual
  Budget, Karakeep, Mealie and Linkding keep their data in SQLite. `hydo onboard --auto` on
  each release's own Compose file stopped at step 4 or before it, first for the guest's RAM
  (open item 244). A kill or a power cut in the first milliseconds of a budget's first sync
  leaves Actual Budget 26.12.0's message store without a table. The budget never syncs again. Karakeep 0.36.0's search index keeps a bookmark's old text when the change comes while
  the bookmark's index job runs, and loses the changes made while Meilisearch restarts. Two
  saves of one new URL at once make two bookmarks in Linkding 1.47.0. Mealie 3.33.0 held. Four
  candidates, none posted; nothing recorded moved
- M441 (tentative number): campaign J's three unexplained results. `Rocket.Chat`'s thread parent
  with a reply count of 1 and no reply is a new candidate. An edit of a thread's first message
  writes back the reply count that it read, so a concurrent reply or delete is lost from the
  count. The new command `threadrace` stages it, and a saved regression keeps it. Zulip's burst sends without a final state
  were a mistake of the client's history records: five writes in flight had one process. Both
  chat clients now write `<command>#<key>`. Zulip's three webhook calls lost at a power cut soon after
  a restart are RabbitMQ's documented behaviour: classic queues never `fsync`, and Zulip
  publishes without confirms. Nothing recorded moved
- M438 (tentative number): four examples of bug campaign L, the apps Firefly III, Listmonk, ntfy
  and Windmill. `hydo onboard --auto` on each release's own Compose file stopped at step 4 or
  before it. Firefly III and ntfy reached the exploration after fixes by hand (open item 248).
  In Firefly III 6.7.21 a kill during a delete leaves the transfer's journal and group without
  legs. No write there runs in a database transaction, and the API shows the transfer deleted.
  ntfy's streams and cache held under 220 schedules. One candidate, not posted; nothing
  recorded moved
- M444 (tentative number): four examples of bug campaign N, the apps Gotify, Trilium, Navidrome
  and Grafana. `hydo onboard --auto` on each release's own Compose file stopped at step 4 (open
  item 243). A power cut rolls back acknowledged notes in Trilium 0.108.1, and acknowledged
  playlists, adds, and plays in Navidrome 0.65.0. Both run SQLite in WAL mode with `synchronous =
  NORMAL`, and `FULL` passes the same schedule. Grafana 13.4.0 accepts two saves of a dashboard
  from the same version, without any fault, and one acknowledged change is lost. Gotify 3.2.0
  held. Three candidates, none posted; nothing recorded moved
- M446 (tentative number): three apps from the LinuxServer images on the Mac engine, namely
  Wiki.js, FreshRSS, and Nextcloud. `--auto` started s6-overlay and fit the guest RAM without a
  hand edit, also for Firefly III's image. A stop of Wiki.js during a save leaves the page
  unrendered for good. Nextcloud answers `201` before an upload's bytes are on the disk, so a
  power cut empties the file. FreshRSS held. Two candidates, none posted; nothing recorded moved
- Milestone 449 (tentative number): four faults of hydo itself from campaign O on the Mac. A SPIN
  with no proven loop is not run again in the rewind mode; only a counter loop's own verdict is.
  A person's `kill` of an engine ends one run, not the exploration, and the engine's pipe sends
  no SIGPIPE on macOS. A run that the engine ended keeps its services' logs, read from the page
  cache of its last stop's state, and the diagnosis names them and a full file system. `--auto`
  names `hydo-drive`'s stop once. Nothing recorded moved (open item 250).
- Milestone 451 (tentative number): engine limits that stopped real projects. hvx maps a sparse
  disk of up to 32 GiB, whose pages take memory at their first write (`HVX_DISK_SPARSE`, on the
  side module `hvxbd`; the main module's reload needs the user). The engine asks for one past
  4 GiB, and `hydo build` reads the module's limit. KVM ran `writable: overlay`, the keys of
  Milestones 428 and 431, `pid_namespace: true` with Redis, and `--auto` on Directus. On the
  Mac `--auto` gives a service whose first start fills its root an overlay on the data disk, and
  writes `guest.root: disk` for a root that guest RAM cannot hold. Nothing recorded moved (open
  item 252).
- M445 (tentative number): what `hydo onboard --auto` lacked on campaigns L, M and N (open
  items 248, 244 and 243). The route scan reads mounted Express routers, FastAPI's includes,
  Django's converters and REST framework routers, Laravel's routes, gin chains and OpenAPI's
  `servers:`. Listmonk, Mealie, Linkding, ntfy, Windmill and Grafana are known web apps with a
  sign-in, and ntfy's documented loss is a known finding (a `hydo-drive` re-pin). The import
  leaves out `deploy.replicas: 0` and makes a non-root service's output writable; `--auto` uses
  `writable: overlay` for a program's own tree and says what to leave out of a disk too large.
  ntfy, Listmonk, Mealie, and Linkding now reach their exploration. Twenty's restarted server reached no
  connection to Redis (not a lock of its migrations). Nothing recorded moved.
- Milestone 450 (tentative number): speed. The logs of campaigns K to O showed where the time
  went. Re-runs of failures of an already repeated finding took up to 40% of an exploration. The
  first answer waited for the whole exploration. Image builds read and wrote the disk several
  times. A check that waits out its deadline costs little wall time. `hydo explore`
  runs one failure of each finding again (`same_as`, `--repro-each`) and prints each new problem
  at once. `hydo build` assembles and hashes the disk in one pass and keeps the trees' counted
  sizes; `HYDO_BUILD_TIMES` prints its steps. Nothing recorded moved (open item 251).
- Milestone 453 (tentative number): speed, round 2. `hydo onboard --auto` runs its run without
  faults on the first exploration's first worker (`hydo explore --first-run`), so the guest boots
  and provisions once for both. An x86_64 build keeps the unpacked layers in its folder and links
  them in the next build. It makes the root and data file systems in their partitions of the disk
  file instead of copying them in. The Mac's build cost is its compressed initramfs. Nothing
  recorded moved (open items 251 and 254).
- Milestone 452 (tentative number): three engine follow-ups. Twenty's restart under `--auto`
  failed because the guest ran out of memory at the import's guess. `--auto` now sizes guest
  RAM from the run without faults, and doubles it after a SPIN at the guess. Syncthing on KVM
  waited for its hashing benchmark under a clock that moves only at exits; the KVM engine now
  names a crawling clock and ends such a run. `--auto` reached `guest.root: disk` on the Mac
  both ways, and a root on the disk no longer carries the bind mounts in its initramfs. Nothing
  recorded moved (open item 253).
- M447 (tentative number): the fingerprint epoch 8. It turns on the defaults that M424 to M443
  kept waiting for it. These are an image service's own `/dev/shm` and parent process, the
  guest's `/etc/resolv.conf`, the checks as the service's user, and the logs of a failed run. It
  adds three: a volume with `copy_up` is filled once, a user id without a name
  runs with the group 0, and an x86_64 image's kernel choice reads its image services. An
  epoch-7 image keeps its values; every value of `recorded.json` moves at the pass before 0.13.0
- Milestone 459 (tentative number): the Mac engine delivers a timer interrupt that masked exits
  starve. MySQL 8.4 in an image service waited in a loop on `times()` at its start, and each
  call's only exit came with interrupts masked. The engine raised the IRQ line only at an
  unmasked exit, so the tick count never moved and the run used up its exit budget. Now a timer
  interrupt can wait one tick period. Then the engine single-steps the guest to its unmask
  instruction. An image of the epoch 7 or before waits one second, so its recorded values stay.
- The 0.13.0 release (no milestone number): published from `fc8b324b` on 2026-12-18. It raises the
  version in the skill too and re-pins `hydo-world`, `hydo-world-tls` and `hydo-grpc`. It records
  every value of `recorded.json` at the fingerprint epoch 8 on hvx, the Mac, and KVM
  (docs/REBASELINE.md section 41). One verdict changed: etcd 3.5.5's power cut, now before step
  20. The Linux release ships 0.12.0's kernel module source. Release step 6a fixed both
  quickstarts and made the report count only the replays that ran. Both releases were built
  twice to the same bytes, and the Mac one is signed and notarized. They were verified on hvx, the
  Mac, and KVM, where a runner rebuilt the Linux tarball byte for byte. The tag's workflow
  published the crates, `hydo-assert` and the Go tag, and the Homebrew tap names 0.13.0
- Milestone 456 (tentative number): speed, round 3. `mke2fs` and `debugfs` run without waiting
  for the disk. The layers are decompressed in parallel threads, the long hashes use the CPU's
  faster code, and the last root tree is removed while the build goes on. A worker's boot that
  ends before its snapshot gives `--auto`'s run folder, so the guest is not booted once more for
  it, and the image is hashed once. `--auto` decides Milestone 452's RAM fit before the
  exploration's first schedule. A second worker on hvx boots at the same time as the first, so
  a copy of the first one's snapshot was not made. Nothing recorded moved (open items 254 and
  257).
- Milestone 467 (tentative number): speed of a boot on hvx. The engine measures a boot part by
  part (`HVX_EXPLORE_PHASES=1`). The host says `QUIET` where its controller would only go on, and
  the hvx engine then skips the stops that bring nothing, without the host. A boot makes
  its disk, scans the image and takes its snapshots on up to four threads. The Vaultwarden
  example's boot took 5.5 s instead of 8.2 s. Chatwoot's boot of 80 s to 100 s took 2 s to 13 s
  less. The kernel's two waits for an unanswered CMOS clock remain. Nothing recorded moved (open
  item 267).
- Milestone 468 (tentative number): `QUIET` on the KVM engine and the Mac engine. A boot and run of
  the Redis example make about 410 stops on them, against 183,000 on hvx. Their round trips to the
  host cost 3 µs to 41 µs each. Skipping the stops that bring nothing saved 0.01 s per run on KVM
  and 0.002 s on the Mac. Nothing recorded moved (open item 267).
- Milestone 463 (tentative number): speed, round 4. A failed run keeps the agent's events, which
  hvx's console does not carry. Its diagnosis takes the kept logs and events as evidence and
  replays the run only when they do not explain the failure. `hydo build --check` names the
  folder that the Rails server makes at its start, and `--auto` gives it a tmpfs before the first
  build. Chatwoot's `--auto` lost its failed try. Nothing recorded moved (open item 257).
- Milestone 457 (tentative number): KVM fingerprints across CPU vendors. A KVM run makes the
  same exits on AMD and Intel hosts; only bytes the CPU writes differ (MXCSR_MASK, the x87
  pointers, AF where it is undefined, unusable segments, DR6). `HYDO_KVM_PORTABLE_FP=1` hashes a
  view that reads them alike: 13 Redis schedules and the stack's two reproducers gave one
  fingerprint on three AMD and three Intel CPU models. `hydo repro` repeats a run in its recorded
  form and compares a run of the other vendor by its verdict. Nothing recorded moved (open item
  258).
- Milestone 460 (tentative number): portable KVM fingerprints on several vCPUs and at
  x86-64-v3. On 4 vCPUs the guest kernel saved RFLAGS after MUL, whose ZF and PF the vendors set
  otherwise; at v3 the XSAVE headers' x87 bit differs. The view reads SF, ZF, AF, and PF as 0, and
  the x87 and SSE bits as set. Then 35 schedules, a two-service system on 1, 2 and 4 vCPUs, and the
  stack on 1 vCPU gave one portable fingerprint on AMD and Intel runners. The explorer's cache and `--merge` treat portable runs of both vendors as one
  machine. Nothing recorded moved (open items 258 and 261).
- Milestone 464 (tentative number): the stack on several vCPUs on KVM. In `mysqld
  --initialize-insecure` two InnoDB threads spun on two vCPUs, each waiting for a thread that
  needed a timer tick. Each proven loop ended its turn, so the vCPUs took turns forever and the
  clock stood still. The parking rule jumps the clock when every vCPU that can run spins over
  unchanged memory. On AMD and Intel runners the stack's reproducers gave their verdicts on 2 and 4
  vCPUs, each twice with one fingerprint. Nothing recorded moved (open items 261 and 265).
- Milestone 466 (tentative number): every thread's stack where the engine ended the run. A SPIN,
  the exit budget and hvx's time limit end a run without a verdict, so no replay reached a stop
  to read. At the engine's last stop the host reads every user thread's stack and keeps it as
  `stacks-at-end.json`. `hydo inspect stacks` and the diagnosis name each vCPU's thread and the
  threads that wait for a vCPU. MySQL's hung starts were named without help: `IB_thread::start` on
  KVM and `__arm64_sys_times` on the Mac. Nothing recorded moved (open item 265).
- M458 (tentative number): bug campaign Q took Apache DataFusion and its Ballista. The flaky
  doctest of DataFusion issue 20027 fails on every run of one schedule. The schedule runs one vCPU
  with two tokio worker threads and forced ticks. The test passes with pull request 20159, which
  already fixes it. A turn
  sweep on several vCPUs found nothing. Issue 26354's memory test did not fail on up to 8 vCPUs.
  Ballista 56.0.0 returned no wrong answer and ended every job in 110 explored schedules.
  `hydo onboard --auto` stopped at its first step (open item 259). One candidate, none posted;
  nothing recorded moved
- M461 (tentative number): the flaky-test gaps of campaign Q. `hydo explore` of a test program on
  one vCPU draws `--preempt --timing` by default. DataFusion's flaky doctest then failed after
  8 s, where the same command drew one schedule before. On hvx a run that a short turn makes too
  slow ends with `ERROR host time` and counts as not run. `--run-limit SECS` sets the limit, and
  the explorer prints each run that takes long. `hydo build --set` writes each variant
  into its own folder, and `hydo run --set` takes it. The guide has a Rust test program. Nothing
  recorded moved (open item 262)
- M462 (tentative number): the limit of host time on the KVM and Mac engines. `--run-limit SECS`
  sets `HYDO_KVM_WALL_SECS` and `HVM_WALL_SECS`, off by default. A phase out of its time ends with
  `TIMEOUT`, or with `ERROR host time` when the guest's clock moved less than a hundredth of the
  host time, which the explorer counts as not run. On KVM a workload that crawled ended after
  123 s, where it had not ended in an hour, and on the Mac after 60.7 s. The recorded Redis values
  stayed on 7 AMD hosts and on the Mac, with and without a limit (open item 263)
- Milestone 454 (tentative number): programs that time their own work. With
  `guest.clock_jitter` each read of the guest's clock moves it by a seeded amount. The hvx
  engine does it with `HVX_VM_TSC_JITTER` (on the side module `hvxcj`), KVM at its clock port.
  Go's and AWS-LC's FIPS modes then start (the example `fips-entropy`). With `guest.work_clock`
  the KVM engine's clock moves 2 ns per user-mode conditional branch between exits, on hosts
  with a counter of the guest's branches. Syncthing then starts in seconds instead of hours.
  Nothing recorded moved (open item 255).
- M448 (tentative number): four examples of bug campaign P, the apps Metabase, Baserow, Payload
  and Appsmith. `hydo onboard --auto` on each release's own Compose file stopped at step 4, or at
  step 1 for Payload (open item 249). Without any fault, two requests at once on one object break a
  promise in each app. Metabase 0.66.1 hands out two public links for one dashboard, and one is
  dead. Baserow 3.0.1 leaves a count field one short. Payload 3.97.0 loses one of two changes of
  one document, and Appsmith 2.8.2 saves two queries of one name. A power cut loses Payload's
  acknowledged writes, because MongoDB keeps its default write concern. Five candidates, none
  posted; nothing recorded moved
- Milestone 465 (tentative number): hvx's safety net on GitHub's Intel runners. `safety.sh
  runner` boots the debug kernel and runs syzkaller there, and each job compares a module change
  with the baseline on its own host, because nested VMX differs by CPU model. Milestone 451's
  sparse disks and Milestone 454's `HVX_VM_TSC_JITTER` passed: no splat, no leak, no crash in hvx,
  and no test that fails with a change and passes with the baseline.
- M469 (tentative number): the crawl watcher on the Mac, a default limit of host time on KVM and
  the Mac, and a hang told from a crawl. The Mac engine runs KVM's watcher of a crawling clock
  (`HVM_CRAWL_SECS`, 300 s), now shared in `hydo_engine_proto::crawl`, and both engines measure
  each phase afresh. A phase on KVM and the Mac ends after 7,200 s of host time by default,
  about three times Twenty's longest run. A crawling phase stays not run, because the system did
  not get the guest time that its own limits count; its verdict names the address where the
  guest computed. On the Mac an awk loop that crawled ended after 338 s as the
  watcher's SPIN, and a stuck service ended with `TIMEOUT check`. Nothing recorded moved (open item 263)
- M471 (tentative number): why a shell loop's crawl on the Mac had a fast window and a SPIN in
  memory reclaim. The loop unmapped memory, and the guest kernel frees its records of each
  unmapped region after a timer tick, which the loop's work between exits does not bring. When a
  tick came, the kernel's catch-up read the clock 100,000 times and moved it 273 ms. Without a
  tick the records filled the guest's 1 GiB, and the reclaim ran 10 s without an exit. One window
  whose clock moved now pauses a crawl instead of ending it, and a SPIN after a crawl comes with
  the watcher's own line, which `hydo run` names first. Nothing recorded moved (open item 269)
- Milestone 470 (tentative number): the CMOS clock and the RAM's tree hash on hvx, keyed on the
  fingerprint epoch 9. The module answers the CMOS clock's ports with the guest's virtual TSC
  (`HVX_VM_CMOS_CLOCK`, side module `hvxrtc`), so the guest kernel no longer waits two seconds of
  guest time at boot. An image of the epoch 9 also has its RAM hashed by the tree of the Mac and
  KVM engines. The epoch stays 8, so nothing recorded moved (open items 105, 267 and 270).
- Milestone 473 (tentative number): speed of the Mac's arm64 build. The archive goes to zlib
  while it is made, the disk is made beside the initramfs, and the image services' trees are
  unpacked on up to four threads. Two builds of the voting example took 193 s instead of 233 s,
  with every recorded byte. From the fingerprint epoch 9 the initramfs is one gzip member made on
  every thread at level 6. A test build at the epoch 9 took 30 s for the same two builds. The
  epoch stays 8, so nothing recorded moved (open items 105 and 254).
- Milestone 474 (tentative number): the KVM engine at the fingerprint epoch 9. An image of the
  epoch 9 gets the portable fingerprints by default, which are equal on AMD and Intel hosts
  (`HYDO_KVM_PORTABLE_FP=0` keeps the host's form). The view also reads saved RFLAGS in a general
  register alike, which two schedules with disk faults needed. A RAM base keeps its pages'
  portable leaves. The KVM guest kernel never reads the CMOS clock, so the engine gets no clock
  and its boot does not change. The epoch stays 8, so nothing recorded moved (open items 105,
  258, 261 and 270).
- Milestone 472 (tentative number): speed of `hydo onboard --auto` on KVM. `HYDO_KVM_PHASES`
  shows where a run's host time goes. The spin observer's full-state looks no longer
  write-protect guest RAM before an arrival in the kick's state, and dumps write runs of pages.
  The import no longer puts `chpst -u` before a check that epoch 8 runs as the user. Twenty's run
  without faults took 285 s to 392 s instead of 714 s to 1,242 s, and Vaultwarden's `--auto`
  about 97 s instead of 117 s. Nothing recorded moved (open item 272)
- Milestone 475 (tentative number): the Mac's empty data file systems and volumes are made by
  `hydo-build` itself (`hydo_build::emptyfs`), with the bytes of the helper VM's `mke2fs`. From
  35 MiB to 6,144 MiB no helper VM boots for them. 312 sizes gave the same bytes both ways, and
  all 21 recorded Mac images kept their bytes. The voting build's disk thread took about 1 s
  instead of 6 s to 12 s. At a test epoch 9, two builds of three images took 31 s instead of 40 s
  to 47 s. The epoch stays 8 (open item 254).
- The 0.13.1 release (no milestone number): published from `b2ea6bf9` on 2026-12-19. It is 0.13.0
  with Milestone 472's fix of the Compose import's readiness check and a warning of `hydo build
  --check` for a check that an older import wrote with `chpst -u`. It raises the version in the
  skill too and re-pins `hydo-world`, `hydo-world-tls` and `hydo-grpc`, which moved 9 hvx and 9 Mac
  images (docs/REBASELINE.md section 44; section 42 on the release branch). Both releases were built twice to
  the same bytes, and the Mac one is signed and notarized. They were verified on hvx, the Mac and
  KVM. The tag's workflow published the crates, `hydo-assert` and the Go tag, and the Homebrew tap
  names 0.13.1.
- Milestone 476 (tentative number): ticks at the guest's exits on hvx, keyed on the fingerprint
  epoch 9. The module stepped about 1,700 instructions to land each tick of the branch clock on
  its branch. With `HVX_VM_EXIT_TICK` (side module `hvxtl`) a tick lands at the guest's next
  retired exit instead, or 65,536 branches after its target with half the steps. Chatwoot's boot
  of the epoch 9 spent 7.1 s in steps instead of 17.1 s. The epoch stays 8, so nothing recorded
  moved (open items 105, 267, 270 and 276).
- M477 (tentative number): three examples of bug campaign R, the apps Umami, Docmost and
  PhotoPrism. `hydo onboard --auto` on each release's own Compose file stopped at step 4 after 2.5
  to 5 minutes. Its image builds were 1.4 to 6 times faster for each MiB than in campaigns K to P
  (open item 277).
  Umami's stop was a fault of hydo: the import's `chpst -u` in a Compose healthcheck fails since
  the fingerprint epoch 8 (Milestone 472 fixed the import). Without any fault, Umami 3.5.1
  accepts a website and a link with one id, and PhotoPrism loses one of two edits of one album.
  Two candidates, none posted; nothing recorded moved.
- Milestone 478 (tentative number): the combined module of `main` checked, and the main module
  reloaded with it. Main's `hvx.c` has sparse disks, seeded clock reads, and the CMOS clock. It
  passed the side suite (37 checks), `hvx_hugeram_test`, the four pinned reproducers, and the
  safety net on GitHub's Intel runners (five hosts, no splat, no leak, no crash). syzkaller's description
  now covers the CMOS clock. After 0.13.1 was published, `deploy-metal.sh load` reloaded the main
  module (srcversion `50189A3BAE396F349F4F6A8`) and printed `ALL PASS (38 checks)`.
- Milestone 483 (tentative number): a second `hydo compose` or `hydo k8s` keeps the person's edits
  of `hydo.yaml`. The import keeps a copy of what it wrote (`.hydo.yaml.generated`) and merges the
  new import with the file against it. An edit and a change of the same key are a conflict with
  both versions in the file. A file without the copy is not overwritten (`--base`, `--replace`).
  On Docker's voting app a re-import kept 10 edits, applied a new volume and an environment value,
  and the merged file built and ran `OK` on hvx. Nothing recorded moved.
- Milestone 490 (tentative number): where a many-service run's host time goes on hvx and KVM.
  `hydo` started a `debugfs` for each file it read out of an x86_64 image, 67 times in a run of
  the 16-service example `hydo/onboard/examples/many-services`. Each start calls `fsync` on the
  whole image, 9 s in all on the loaded bare-metal machine. Now `hydo` reads `/etc/hydo` with two
  `debugfs` starts per process. Runs took 29.6 s to 33.3 s instead of 32.9 s to 55.0 s, with the
  same fingerprint. `explore.yml` runs again: a release file without a kernel pin failed its
  build job since 0.13.0. Nothing recorded moved (open item 278).
- Milestone 480 (tentative number): no snapshot or ioctl sequence holds a host CPU with
  interrupts off on hvx. With the in-kernel scheduler, a branch count far past the next tick
  made the module land every missed tick in one loop. This was the `rcu detected stall` of
  Milestone 476's syzkaller run. A loop top now lands at most 256 ticks. Snapshots with more than 8 RX
  frames and NMIs to reinject get `EINVAL`, and a virtio-blk kick moves at most 1 GiB.
  `hvx_bounds_test` checks each. Nothing recorded moved (open item 280).
- Milestone 485 (tentative number): smaller gaps of a user's onboarding with 0.13.1 on the Mac.
  `hydo update` reads the plugin's installed version back. Claude Code installs what its copy of
  the marketplace lists, and the published `main` still listed 0.13.0. `sh
  hydo/dist/registries.sh marketplace <version>` checks it after a release. `hydo build --check`
  names known large parts of an image that a server does not run, such as MySQL Shell (491 MiB of
  `mysql:8.4`'s 787 MiB), with the `drop:` entry. The guide says how to seed a heavy database
  and what an image service's process gets from hydo. A seeded MySQL reached its workload after a
  tenth of the VM exits. `hydo run --memory` suggests a `guest.ram_mib` that counts the root: on
  the Mac a run took 36 s at 1,024 MiB and 50 s to 54 s at 3,072. No recorded value moves (open
  item 281).
- Milestone 486 (tentative number): where a many-service run's host time goes on the Mac. `hydo`
  read each file of an arm64 image's `/etc/hydo` by decompressing the whole initramfs, about 46
  times per run. Now it reads the image once per process. A run of the 16-service example
  `hydo/onboard/examples-mac/many-services` took 57.3 s and 40.8 s instead of 101.8 s and 105.8 s,
  with the same fingerprint. An exploration of three seeds gave its report after 581 s instead of
  703 s. Nothing recorded moved (open item 282).
- Milestone 487 (tentative number): guest RAM sized from the runs. On macOS 27 the Mac engine's
  snapshots and restores read only the pages they hold. The resource account's dump writes runs
  of pages. An exploration of Redis at 3,072 MiB took 30 s instead of 89 s to 100 s, with the
  same fingerprints. Every run's account reads the guest's memory. `hydo run` and `hydo explore`
  name a guest that used far less than its size, and `hydo onboard --auto` lowers a new
  manifest's size. No recorded value moves (open item 281).
- Milestone 484 (tentative number): a phase that uses up the Mac or KVM engine's exit budget says
  what the guest did in its last exits. It gives the kinds of exit, the named addresses, the clock
  and the timer interrupts. The verdict tells a busy guest from one that no timer interrupt reached
  (likely a hydo bug) and names the services not ready yet. `hydo inspect logs` answers a run
  without an ending. The guide documents `HVM_RUN_EXITS` and `HYDO_KVM_RUN_EXITS`. The regression
  `examples-mac/mysql-copyup` covers Milestone 459's hang (open item 283).
- Milestone 479 (tentative number): `hydo onboard --auto`'s run without faults passes on apps it
  has never seen, by general causes. The import gives a placeholder or required secret a test
  value in its documented form, and `/etc/hosts` names the guest's hostname. A failed run gets a
  tmpfs per service, or `writable: overlay` for system writes and exits without a named cause.
  It also gets a secret that the log names and more RAM after an out-of-memory error. The
  client signs in as the Compose file's administrator, reads Swagger 2.0, and prefers creates.
  The scan reads Next.js and NestJS's global prefix. Umami, Docmost, PhotoPrism, Gotify, and Metabase passed
  without a hand edit (Umami 104 s, Docmost 216 s, PhotoPrism 178 s, Gotify 43 s, Metabase 590 s). Nothing recorded moved (open item 279)
- Milestone 481 (tentative number): `guest.clock_jitter` works on the Mac engine. Every clock
  read of the guest reaches the counter `CNTPCT_EL0`, and each read first moves it by a seeded 0
  to 63 ticks. A Rust program on rustls' default provider aws-lc-rs aborted with status 134
  without the key, because recent AWS-LC uses CPU jitter also without FIPS mode. With the key the
  example `rustls-entropy` passed twice with one fingerprint on the Mac and on hvx. The diagnosis names
  AWS-LC's jitter source when an aborted service's program has its `jent_` functions. No recorded
  value moves (open item 284).
- Milestone 489 (tentative number): `hydo build --check` finds programs that gather entropy from
  the clock (AWS-LC's jitter source, Go's FIPS mode) in `root.files` and in the images' layers,
  and warns when the manifest lacks `guest.clock_jitter: true`. `hydo onboard --auto` and `hydo
  compose` set the key in a manifest that they write, so `--auto`'s first run of a Rust service on
  rustls passed on the Mac and on hvx. The diagnosis names such a program that a workload starts.
  No recorded value moves (open item 284).
- Milestone 482 (tentative number): the guest's host name (`hvm` on the Mac, `(none)` on hvx and
  KVM) resolves. `hydo compose` writes `127.0.1.1 hvm (none)` into the manifest's `/etc/hosts`,
  `guest.hosts_own_name` adds the line to hydo's own `/etc/hosts` (the default from epoch 9),
  `hydo build --check` warns of a manifest's file without it, and the diagnosis names a failed
  lookup. fetch-images.sh saves an image of `--from-docker` again when the local Docker's image
  under its name changed, and `hydo build` warns of the old file.
- Milestone 488 (tentative number): each service of a `network: bridge` system has its own host
  name in a UTS namespace of its own, at its own address. The key is `guest.service_hostnames`, the
  default from epoch 9, with `hostname:`, which `hydo compose` writes. Three Kafka brokers that advertise their
  host names form a cluster that clients reach on hvx and the Mac. fetch-images.sh builds a Compose
  `build:` image again when its file is there, and `hydo build` warns of changed sources.
- Milestone 494 (tentative number): a run on hvx records the device its engine opened and the
  module behind it (`engine.device`, `engine.module_srcversion`). The engine program gets
  `HVX_DEV` after `sudo env`, and `hydo run` stops when the engine opened another device. The
  pinned reproducers of Milestones 476 and 480 ran on the main module, not on their side
  modules. The four gave their recorded fingerprints on the side module `hvxdp`, built from
  `main`'s `hvx.c`. Nothing recorded moved.
- Milestone 491 (tentative number): a phase that runs out of hvx's time limit says what the guest
  did in its last exits. The Mac and KVM engines do so since Milestone 484. The module records
  them behind the opt-in flag `HVX_VM_EXIT_WINDOW` (bit 14, `HVX_GET_EXIT_WINDOW`). The record
  changes no fingerprint. The verdict `TIMEOUT <phase>` gets the words of a busy guest or of a guest that
  no timer interrupt reached, and names the services not ready yet (open item 287).
- Milestone 493 (tentative number): `hydo onboard --auto`'s first run drives the app's own API
  when the app needs a first user. The plan finds that user through a setup or sign-up request of
  the description or the code, or the README's default account, and `hydo-drive init` keeps the
  first sign-in that works. Request bodies come from NestJS classes and zod objects, and the
  trial write takes a collection that the API reads back, also by a `POST`. Umami passed after 106 s and Docmost after 402 s, each writing through
  its own API; PhotoPrism, Gotify, and Metabase still pass.
  Nothing recorded moved (open item 288)
- Milestone 495 (tentative number): a service that is not root owns its empty data folders
  (`owner: user` on a mount, which the import writes). `--auto`'s create bodies from an
  OpenAPI description leave out the fields that the server sets. Vikunja 2.8.0's example Compose
  file passed its run without faults after 23 s with no hand edit, writing labels through its
  own API. Umami and Gotify still pass. Nothing recorded moved (open item 288)
- Milestone 496 (tentative number): `--auto`'s first user reads a setup token from another
  request (`keep` after a `firstuser` line). The trial write takes the app's main item and makes
  the item that it names. A service that switches from root to another user in its entrypoint
  gets `owner:` on its data folders. Metabase passed after 489 s writing dashboards, and
  Docmost after 457 s writing pages. Nothing recorded moved (open item 288)
- Milestone 492 (tentative number): on hvx and on KVM, every `network: bridge` example built as
  it is and with the epoch-9 host name defaults. A service without `hostname:` now takes the name of
  its address in the manifest's own `/etc/hosts`, so an import from before Milestone 488 resolves
  its own host name. Three RabbitMQ nodes named `rabbit@<host name>` form a cluster only with the
  keys. The Mac engine was not checked but for the Redis bridge.
- Milestone 497 (tentative number): the fingerprint epoch 9. Its defaults are on: hvx's CMOS
  clock, RAM tree hash and ticks at exits, KVM's portable fingerprints, the Mac's parallel gzip,
  and the host names. 120 examples name the guest's host name. The pass re-recorded every value
  on hvx (43 images, 141 runs), the Mac (21, 76) and KVM (6, 19). One hvx verdict changed, as at
  earlier epochs, and the NATS turn lengths moved. KVM gives one list on AMD and Intel hosts.
- The 0.14.0 release (no milestone number): published from `f1c2651e` on 2026-12-22. It holds
  Milestones 448, 454, 456 to 458, and 460 to 497 at the fingerprint epoch 9, and the Linux release
  ships the kernel module source of `main`. It raises the version in the skill too and re-pins
  `hydo-world`, `hydo-world-tls` and `hydo-grpc`, which moved 9 hvx and 9 Mac images
  (docs/REBASELINE.md section 46). Release step 6a fixed three places in the quickstarts. Both
  releases were built twice to the same bytes, and the Mac one is signed and notarized. They were
  verified on hvx, the Mac and KVM, where a runner rebuilt the Linux tarball byte for byte. The
  tag's workflow published the crates, `hydo-assert` and the Go tag, and the Homebrew tap names
  0.14.0.
- Milestone 502 (tentative number): the debug VM skips the 6 tests of the PMU clock once
  `hvx_pmu_test` finds a PMU that is not exact, and `SAFETY_CPU` picks a runner's CPU model.
  `hydo run` and `hydo explore` take `--device`, and the explorer stops when a worker's engine
  opened another hvx device (open items 286 and 287).
- Milestone 506 (tentative number): `hydo run` exits with its verdict's status: 0 OK, 1 VIOLATION,
  2 ERROR or a stop before a verdict. Stops of `hydo repro` and `hydo explore` are 2, not 1.
  `--exit-zero` and `HYDO_RUN_EXIT_ZERO=1` keep status 0. Nothing recorded moved.
- Milestone 500 (tentative number): `hydo explore` on KVM uses the runner's threads and memory.
  The pool counts busy threads as the smaller of the load average and the threads busy now, and
  a KVM worker counts twice its guest RAM. More workers start when the first ones' measured
  memory allows. On GitHub runners of 4 threads, 40 seeds of Redis took 9.9 s instead of 18.9 s.
  The voting app took 369 s instead of 724 s, and 16 services 365 s instead of 637 s. The
  fingerprints stayed the same.
- Milestone 498 (tentative number): a thread that loops through system calls gets no tick on KVM,
  because a system call is no VM exit. Erlang's auxiliary thread does this, so RabbitMQ ended as
  a SPIN with or without `+sbwt none`. The KVM engine's system-call clock counts each call at a
  breakpoint on the kernel's entry. It moves the clock 8 steps per 64 calls of a stretch without
  an exit, by default from the fingerprint epoch 10. One RabbitMQ node and three nodes then pass
  twice with one fingerprint. AMD and Intel hosts give the same values. The Mac engine and RabbitMQ's
  streams (SYN cookies) stay open (item 292).
- Milestone 501 (tentative number): `--auto` makes an item under another item's path after its
  parents, and writes the item that the README names (Vikunja's tasks in projects). The route scan
  lists `GET` routes for a setup token, and `hydo build --check` finds a user switch in a script
  that the entrypoint starts. Proved on KVM with Vikunja, Dragonfly, Gitea, and a small example.
  Nothing recorded moved (open item 288).
- Milestone 499 (tentative number): `hydo onboard --auto`'s run without faults on 12 apps that it
  had never seen, on GitHub's KVM runners, passed on 7 against 1 before. The import fills in what
  a guide has a person write, such as Compose secrets from variables, `.env.docker`, required variables
  and database URLs, and env files that name other variables. `--auto` takes a rebuilt local
  image, fits the disk again, and sets `guest.cpu: v3` after a SIGILL. The plan reads Express
  bodies. Open item 293 has the five apps that still stop.
- Milestone 503 (tentative number): `--auto`'s plans sign in where an app needs no person. The
  sources are a sign-up that answers a token, a commented first administrator, a step with a
  pending token, `@swagger` comments, and NestJS's URI versions. The run without faults passed on 9 of
  Milestone 499's 12 apps against 7, and 3 plans write through the app's own API against 1. A
  held-out set of 12 new apps stayed at 4 passes and no own-API write. Open item 293 has what stays open.
- Milestone 504 (tentative number): the replays after `hydo explore` run side by side, and the
  KVM memory gate decides when the first workers hold S1. The Mac's pool counts busy threads as
  Linux does. On a GitHub runner of 4 threads, the 16-service system's command took 432 s and
  437 s instead of 503 s and 498 s, with the same fingerprints. Most of the late workers'
  "idle" time was the wait at the gate.
- Milestone 505 (tentative number): `--auto` fixes the held-out apps' general causes. They are
  missing variables listed in a log and PostgreSQL 18's data folder. The import finds env examples
  by name, binds them as files, and fills a `.env` that a guide writes. Flask's and Fastify's
  prefixes, 32,768 MiB disks on KVM and the Mac, and a letters-only first user complete them.
  The held-out set passed 7 of 12 against 4, with 1 own-API plan against 0. Milestone 499's set
  stayed at 9, and a third set of 12 new apps stayed at 2. Open item 294 has what stays open.
- Milestone 507 (tentative number): the Mac engine's system-call clock counts each `SVC` at a
  breakpoint on the kernel's vector for exceptions from user mode, by default from the
  fingerprint epoch 10. One RabbitMQ node and three nodes pass on the Mac and on hvx. The KVM
  clock's one divergent run of 62 came from a full-state look at a kick where the vCPU had RF set
  on AMD hosts. The look now gives up there. SYN cookies for RabbitMQ's streams are planned
  (item 295).
- Milestone 510 (tentative number): seven guest kernels with SYN cookies for the KVM and Mac
  engines, each built twice to the same bytes. They boot the images of the fingerprint epoch 10.
  On both engines an epoch-10 image gave a RabbitMQ stream its three replicas, which the kernels
  without SYN cookies refused. The epoch stays 9, and nothing recorded moved (open item 295).
- Milestone 508 (tentative number): `hydo explore` on hvx and on the Mac after Milestones 500
  and 504. The hvx pool keeps one more VM and 1 GiB free, so the four-service stack gets 3
  workers instead of 4, which had left 2,488 MiB free. `--workers N` prints the count the
  machine would give. hvx and the Mac gave the same fingerprints with 0.14.0 and the branch.
- Milestone 511 (tentative number): the Mac engine reads the resource account from guest RAM
  itself (`RESOURCES`) instead of writing the RAM to a file for each account. An exploration of
  the release's Redis example with one worker took 13.3 s instead of 24.3 s to 27.3 s, with the
  same fingerprints and accounts. A `hydo` built from a source tree takes the kernel's symbol
  files with the kernel, and a run without them says that it takes no account.
- Milestone 520 (tentative number): one exit-status contract for every command: 0 done, 1 the
  check failed, 2 hydo could not do it. `HYDO_STOP_STATUS=1` gives stops their old 1. `hydo
  explore --fail-on new` fails a job on a problem the project does not know yet.
- Milestone 513 (tentative number): a restart before a step (`K=`, `G=`, `L=`) starts its
  service at its step. While a service it needs (`depends_on:`, or without it the services before it) is
  paused, its readiness check waits until the pause ends. An imported app whose readiness needs its
  paused Redis no longer ends in a false `ERROR app restart failed`. No recorded run restarts a
  service during a pause, so nothing recorded moved (open item 296)
- Milestone 518 (tentative number): a restart's readiness check also waits while a service it
  needs is down. A kill keeps it down until its restart or the heal. The check also waits while that service is cut off by a
  network fault that drops packets, or inside a timed pause or link cut. A service with a `setup:` command starts whole
  when the windows end. A check that fails after the windows end is still a failed restart. No
  recorded run restarts a service inside such a window, so nothing recorded moved (open item 296)
- Milestone 512 (tentative number): Docker's per-container setup in the guest.
  `guest.container_sysctls` writes `ip_unprivileged_port_start=0` and `ping_group_range` in each
  service's network, and `guest.hostname_env` gives an image service `HOSTNAME`, both defaults of
  the epoch 10. Compose's `sysctls:` and `shm_size:` reach the guest. LinkAce's Caddy as
  `www-data` on port 80 passed on KVM with the key. Nothing recorded moved (open item 297)
- Milestone 514 (tentative number): a thread that spins in user code without a system call gets
  no tick on KVM and the Mac. The engines count arrivals at a known address instead. The
  schedule's `loop=` names loops of user code, and 64 arrivals in a stretch without an exit move
  the clock. An engine that ends a run as a SPIN in user code names the loop. The host then runs
  the schedule again with it, by default from the fingerprint epoch 10. Pulsar's boot on KVM passes after eight such runs, one per Java
  virtual machine. `ledger-loop` gave one value per schedule in 1,000 KVM runs and 60 Mac runs.
- Milestone 515 (tentative number): the KVM engine's SPIN in the guest's boot. A kick came at the
  guest's first `MOV` to a debug register, while the guest owned the hardware's debug registers.
  A full-state look's breakpoint then became the guest's own. The look gives up there, and from
  the fingerprint epoch 10 KVM's guest debugging stays on.
- Milestone 519 (tentative number): `mongo:8.0` stopped at its start on the Mac. The Mac kernels
  gave a program 39 bits of address space, and TCMalloc places memory up to 2^47. The Mac
  kernels of the fingerprint epoch 10 have 48 bits, and there `mongo:8.0` passed twice with one
  fingerprint. An arm64 build leaves the import's `guest.cpu: v3` out instead of refusing it, and
  the diagnosis names the cause. Nothing recorded moved (open item 299).
- Milestone 509 (tentative number): a coding agent with the onboarding skill and hydo 0.14.0
  onboarded 20 of the 36 apps of Milestones 499 to 505. Each of the 14 sessions that ended by
  itself passed the run without faults with writes through the app's own API. They took 110 s
  to 701 s of active time, and `--auto` had passed on 5 of these apps. `hydo guide TOPIC --outline` and `hydo
  guide TOPIC <heading words>` print one section of a long topic. Failed setup and provisioning
  commands are quoted from their own output, and the memory note counts a root in pages. Partly
  done: the disk stopped 6 apps and left 16 unrun (open item 300).
- Milestone 517 (tentative number): one run finds every loop of user code. The engine counts at
  each loop from its SPIN on and goes on to the next, and the host runs the schedule again once
  with all of them. The Mac chooses among more than two addresses at the context switch.
  Workers whose runs spin after S1 run them again from a fresh boot. From the
  epoch 10 the guest kernels boot with `norandmaps`, and Pulsar's boot on KVM needs two runs.
- Milestone 524 (tentative number): a loop search run ends at the end of the phase in which it
  found its loops. An exploration keeps the loops that its runs found, and each worker boots
  again once with them. Runs of the state search and of shrinks retry the same way. Every reported
  schedule carries its `loop=`, so a replay on any host counts at the same addresses. Pulsar's
  boot on KVM took 1,625 s instead of 2,482 s, and `ledger-loop`'s explorations took a half to a
  third of their time, with the same values.
- Milestone 516 (tentative number): the hvx pool's workers make one VM ahead between them where
  that gives more workers, instead of one each. The four-service stack gets 4 workers instead of
  3 and took 16 % less time, with the same fingerprints. The voting app and Redis keep their
  pools. `HVX_EXPLORE_PHASES=1` now shows the wait for a run's VM and its restore.
- Milestone 521 (tentative number): four false results of bug campaign T. A power cut carries
  each line of `$HYDO_ACKED` as written. `hydo-drive` carries its kept names without
  `test.first_records`. `fetch-images.sh` says how to make an image built by hand, and `hydo
  explore` warns of listed fault kinds that it does not draw. Nothing recorded moves.
- Milestone 523 (tentative number): the plan gaps of Milestone 509's sessions and campaigns S and
  T, counted by app. The gaps of 3 or more apps are fixed. `--auto` puts the API on the server,
  not a one-shot job, and the route scan reads routers mounted in another file. `hydo-drive`
  fails a `200` answer that refuses in its body and names an install page. `--check` drops three
  false warnings, and error logs read levels in color. Nothing recorded moved (open item 303).
- Milestone 526 (tentative number): a restart's readiness check that fails while a fault window
  could explain the failure is judged only after the window. Such a window is loss on the
  service's own port, or a needed service that is paused, down, or cut off. In a manifest without
  `depends_on:`, a restart waits only for the services its texts name. A restart that no check
  judged is a warning of the run. Nothing recorded moved (open item 296)
- Milestone 529 (tentative number): a restart's readiness check gets more time under a delay fault
  on a path it needs. It gets 500 round trips of the delay, at most 600 s more. A check that still fails
  names the delay in its verdict. A check that a fault window could explain gets 10 s at first and
  is judged after the window. A restart by a service's own restart policy waits for the windows
  of the services it needs. Nothing recorded moved (open item 296)
- Milestone 527 (tentative number): hvx reads a disk larger than 4 GiB from the image file as the
  guest touches it (`HVX_SET_DISK_BASE`). It does so from the epoch 10, or with
  `HYDO_HVX_DISK_BASE=1`. A VM holds host memory only for the pages the guest reads or writes. A virtio-blk kick that needs a
  page of the file ends the run loop as a host interrupt does. The four pinned reproducers gave
  their recorded values with it. `hydo build` no longer takes hours on a layer that writes every
  file again.
- Milestone 530 (tentative number): from the fingerprint epoch 10, `hydo explore` with `random`
  and `swarm` draws pauses, clock jumps and one-way network faults without `--new-faults`;
  `--no-new-faults` draws as before. Images of the epoch 9 and older keep every seed's schedule.
- Milestone 531 (tentative number): the failures that happened only with a failing disk have the
  label `Expected under a failing disk`. Such a disk returned errors, threw away confirmed writes,
  or had damaged blocks or files. The summary of `hydo explore`, `hydo report`, the web page, and
  `hydo findings list` show the problems with a working disk first, and the others after a
  heading of their own. `hydo explore --fail-on` does not fail on them without
  `--fail-on-failing-disk`. Nothing recorded moved (open item 306).
- Milestone 532 (tentative number): reliability fixes that agents reported. hydo-drive's
  `drivers` tests no longer race on `HYDO_DRIVE_STATE`, and no folded test file may set the
  process environment. The libraries behind `hydo compose`, `hydo k8s` and `hydo fake` return 2
  for a stop. The tests that ask git about the tree pass in a copy without `.git`.
- Milestone 528 (tentative number): a power cut carries the files of `/tmp/hydo` that the test
  names, such as a sign-in that a `first_` command kept for a check. The key is
  `guest.files_after_cut`, the default from the fingerprint epoch 10. `hydo build --check` names
  them and warns of state kept elsewhere in `/tmp`. Campaign T's Flagsmith folder passes its power cuts without edits.
- Milestone 525 (tentative number): hvx workers reset their VMs in place by default
  (`HYDO_HVX_REUSE`, off with `0`), keeping one VM each. Explorations of 40 seeds took 23 % less
  time on Redis, 29 % less on the four-service stack, and 24 % less on the voting app, with the
  same runs. The memory gate now works on hvx from the snapshot memory that each engine reports.
  The voting app gets 3 or 4 workers and took 39 % to 43 % less time than with its 2 before.
- Milestone 536 (tentative number): a failure's run again in the explorer repeats its first run
  on KVM with the loop clock. A worker's boot that found a loop boots again with it, a worker's
  run records the schedule with its `loop=`, and a run again runs the reported schedule as
  given. The KVM engine leaves the host's time out of a stretch without exits. Nothing recorded
  moved (open item 301).
- Milestone 533 (tentative number): `hydo ci run` decides about the findings of a failing disk as
  `hydo explore --fail-on` does. Such a finding does not fail the run, also when it is new, and
  `report.md`, `comment.md`, the page and `junit.xml` show it apart. `--fail-on-failing-disk` or
  `fail_on_failing_disk: true` in `hydo/ci.yaml` makes it fail. Error kinds get their classes,
  `report.md` lists the failing disk last, and `hydo report A B` splits its error lines. Nothing
  recorded moved (open item 306).
- Milestone 535 (tentative number): two gaps of bug campaign U and its Novu example. `hydo
  compose` expands `${VAR}` in the values of `.env` from the preceding lines, as Docker Compose does.
  `hydo build` takes the disk limit of the engine that `hydo run` takes on the machine, so a KVM
  host without the hvx module builds an image over 4 GiB without `HYDO_BACKEND=kvm`. The Novu
  example has one candidate: an acknowledged trigger is lost when the API or MongoDB restarts
  while its in-app step runs. Nothing recorded moved.
- Milestone 538 (tentative number): the voting app's KVM fingerprints differed between Intel and AMD
  hosts by one word. It was Intel's x87 pointer in what glibc's lazy binding left of an FXSAVE
  image on the .NET worker's stack. From the fingerprint epoch 10 the portable view reads such blocks alike,
  and the voting app's exploration gives one list on both vendors. Every recorded KVM value of the
  epoch 10 moves; no value of the epoch 9 moves (open items 105 and 261).
- Milestone 542 (tentative number): the page of the history store, `hydo ci page`, shows each
  finding's fault classes. It lists the findings seen only with a failing disk after the others,
  under `Expected under a failing disk`, and its title counts them apart. Shown on the stores of
  Milestone 533's Wallos and Wallabag runs. Nothing recorded moved. This closes open item 306.
- Milestone 540 (tentative number): `hydo onboard --auto` on the 36 apps of Milestones 499 to 505
  passed 19 and failed 17; the first cause, a plan that the app refuses, stopped 7. Such a
  resource now goes out of the plan as comments that quote the app's answer, and the run goes on
  without it. A plan without a resource runs without a workload and says what it did not test. The
  7 apps pass now. Nothing recorded moved (open item 309).
- Milestone 534 (tentative number): where an exploration's host time goes on KVM. The KVM engine
  reads each resource account from guest RAM itself, and the host sleeps at once while the guest
  runs. On 4-thread runners Redis explored 9 % to 12 % faster, the voting app 5 % to 6 %, and the
  four-service stack 3 % to 7 %, with the same values for every run. Nothing recorded moves.
- Milestone 537 (tentative number): where the recovery boot after a power cut spends its time,
  and the resource account read in the hvx engine. On hvx a recovery boot of the stack is 87 %
  the services' own starts. The account's dump of guest RAM was 10 % of it and 90 % of Redis's.
  hvx now reads the account itself, as the Mac engine does. Explorations of the stack took 31 %
  less time and of Redis 44 % less, with the same values. Nothing recorded moved (open item 291).
- Milestone 539 (tentative number): every engine reads the resource account itself. One branch
  joins Milestones 534 and 537, so the Mac engine, KVM and hvx all read the account from guest
  RAM. hvx also reads guests of more than 3 GiB in place: a Redis guest of 4 GiB explored 63 %
  faster. Every account and fingerprint stayed the same. Nothing recorded moved (open item 291).
- Milestone 543 (tentative number): the two causes of `--auto`'s stops that 3 or more apps showed.
  A Compose variable that nothing sets gets one test value in every use when the file shows that
  a service needs it, and `hydo onboard` lists the made-up values. From the epoch 10 a writable
  folder of an image service starts with the image's files: the own `/tmp` gets a copy, and a
  tmpfs with `copy_up` is an overlay. DocuSeal and Flagsmith pass their first run now; Formbricks
  and Joplin Server get past these causes (open item 309).
- Milestone 522 (tentative number): the fingerprint epoch 10. Its defaults are on: the KVM and
  Mac system-call clocks, the kernels with SYN cookies, `norandmaps`, the loop clock, KVM's guest
  debugging, Docker's network settings and `HOSTNAME`. The pass re-recorded hvx (43 images, 141
  runs), KVM (6, 19) and the Mac (21, 76, the voting image last). Six verdicts changed, the schedules of seven runs moved, and
  KVM gives one list on AMD and Intel hosts. A delta pass after batch 12 re-recorded the values
  that Milestones 528, 538 and 543 move, and the quickstarts' explorations with every listed
  fault kind (Milestone 530).
- The 0.15.0 release (no milestone number): published from `aa3c4692` on 2026-12-24. It holds
  Milestones 498 to 540, 542 and 543 at the fingerprint epoch 10, and both tarballs ship the seven
  guest kernels with SYN cookies. The Linux release ships the kernel module source of `main`. It
  raises the version in the skill too, pins merge batch 10's `hydo-drive`, and re-pins
  `hydo-world`, `hydo-world-tls` and `hydo-grpc`, which moved 9 hvx and 9 Mac images
  (docs/REBASELINE.md section 48). The release's check found that the Mac fingerprints depend
  on the machine that built `hydo-hvm`, so 40 Mac runs were re-recorded with the release's own
  build (open item 310). Release step 6a fixed three places in the quickstarts. Both
  releases were built twice to the same bytes, and the Mac one is signed and notarized. They were
  verified on hvx, the Mac and KVM, where a runner rebuilt the Linux tarball byte for byte. The
  tag's workflow published the crates, `hydo-assert` and the Go tag, and the Homebrew tap names
  0.15.0.
- Milestone 546 (tentative number): one loop per round of the loop clock. The loop search went on
  after its first loop at a point that the host's timing chose. So one AMD KVM host once gave a
  Pulsar schedule of the epoch 10 a second loop and another value. A run now ends at its first
  loop, and the host adds the loops one round at a time. Pulsar gave one value per host in 25
  runs on 3 runners after the fix. The AMD hosts kept the value of 30 runs before it. Nothing
  recorded moves (open item 311).
- Milestone 548 (tentative number): the KVM fingerprints of Pulsar differ between Intel and AMD
  hosts by Intel's x87 pointer in HotSpot's FXSAVE images. Runs on GitHub's runners showed that no
  CPUID bit, save form or VM exit keeps the pointer out of a guest's own image. Guest kernels that
  zero freed memory did not make Pulsar one value and made host-timed SPINs, so no engine change
  was kept and no value moves (open item 261).
- Milestone 549 (tentative number): the same guest CPU from every build of the Mac engine.
  Hypervisor.framework hid BTI and I8MM from a `hydo-hvm` built with an older macOS SDK, so a
  runner's build gave other Mac fingerprints. The engine sets both features from the host's CPU,
  and the program names SDK 26.5. The 0.15.0 values stay, and open item 310 is closed.
- The 0.15.1 release (no milestone number): published from `88ed6c0b` on 2026-12-24, a release of
  small fixes at the fingerprint epoch 10. It holds Milestones 546, 548, and 549, and the five
  examples of bug campaign W, with 0.15.0's kernels, assets, `hydo-drive` and module source. The
  re-pin of `hydo-world`, `hydo-world-tls` and `hydo-grpc` moved 9 hvx and 9 Mac images
  (docs/REBASELINE.md section 49). Both releases were built twice to the same bytes, and the Mac one
  is signed and notarized. The checks on hvx, on the Mac, and on KVM passed, and a KVM runner
  rebuilt the Linux tarball byte for byte. The tag's workflow published the crates, `hydo-assert` and the Go
  tag, and the Homebrew tap names 0.15.1.
- Milestone 551 (tentative number): three problems of bug campaign X. Every Compose volume on
  `/data` is a folder of its own, as Docker's is, so Dufs no longer serves the data disk's root.
  `--auto` takes a write that the README or the docs show as a `curl` command or an HTTP request,
  and Dufs's first run writes through its own API. A run that passed with no write through the
  app's own API says so in its last line. Nothing recorded moves.
- Milestone 545 (tentative number): three problems that bug campaign V found. Every folder that
  `--auto` writes checks that each service's port answers after the faults, and names a silent
  one. So the first run of Hi Events no longer passes while its web server is down. The import
  keeps a documented prefix of a secret (`base64:` of Laravel's key). hydo-drive judges a read
  that ends before its length and follows a redirect. A lost upload is then a lost write, not an
  error. Its pin stays until after 0.15.0 (open item 312).
- Milestone 550 (tentative number): five problems that bug campaign W found. From the epoch 11 an
  acknowledged write that the read-back cannot read keeps the run from passing, so Papra's power
  cuts no longer pass with lost documents. `--auto` signs in by basic authentication for a token
  and then sends the token (SFTPGo). It reads a default account from a code block and signs in
  where a description documents a refusal (Shiori). A Rust setup wizard is the first user, and an
  OAuth 2.0 registration never is (SilverBullet). An API key from a bound key file goes with
  every request (Etherpad). hydo-drive's header change waits for its re-pin (open item 313).
- Milestone 547 (tentative number): overlayfs on every engine for a tmpfs with `copy_up`, from
  the epoch 11. An image whose image service has such a tmpfs carries hvx's module `overlay.ko`,
  and the Mac and KVM engines boot their kernels for containers. On hvx Joplin Server's home of
  501 MiB is now writable, and the server gets past it, as on KVM. Nothing recorded moves (open
  item 309).
- Milestone 552 (tentative number): three problems that bug campaign Y found. From the fingerprint
  epoch 11 hydo's `/etc/resolv.conf` names `nameserver 127.0.0.11`, so PgBouncer's resolver starts
  in Svix's Compose setup, and a missing name still fails at once in glibc, musl, and Go. A client
  file takes the place of a busybox applet's link such as `/bin/svc`. A real conflict names its
  source. `--auto` sends the authentication that the Compose environment sets. It switches
  between a sign-in route and basic authentication when the app says that one is off. It reads a
  create's key when the answer has no id. Dagu's `--auto` run passed with a resource on KVM
  (open item 315).
- Milestone 553 (tentative number): the fingerprint epoch 11. Its defaults are on: overlayfs on
  every engine for a tmpfs with `copy_up`, an unread acknowledged write that keeps a messages
  check from passing, and a nameserver in hydo's `/etc/resolv.conf`. hydo-drive is re-pinned
  with Milestones 545 and 550. Every value of `recorded.json` moved on hvx, KVM and the Mac, and
  one verdict changed in its class. The examples that call hydo-drive ran again, and Zipline's and
  Papra's power cuts now end as lost writes.
- Milestone 554 (tentative number): the power cut keeps only states that real disks and ext4 can
  leave. Redis's append-only file ended in zero bytes after every power cut of bug campaign Y.
  The new example `append-sync` and a replay of real ext4 over dm-log-writes show that ext4 in
  `data=ordered` mode leaves the same zeros. A journal commit can store an appended file's size
  before its last block's data. No synced record was lost on hvx, on KVM, or on the real kernel. No
  engine changes, and nothing recorded moves.
- Milestone 555 (tentative number): two problems of bug campaign Y and open item 316. A messages
  check with nothing acknowledged and nothing read back holds vacuously instead of ending in an
  ERROR. `--auto` reads a failed run without faults for loops and memory before it raises guest
  RAM, and it names a service that repeats one error. Each phase of that run gets 900 s of host
  time. The diagnosis of a service that refused a file after a power cut names zero bytes at the
  file's end as real ext4's doing and points to `data.mount: "rw,data=journal"`. Nothing recorded
  moves.
- The 0.16.0 release (no milestone number): published from `9a6c5989` on 2026-12-28, at the
  fingerprint epoch 11. It holds Milestones 545, 547, and 550 to 555, and the examples of bug
  campaigns X and Y. Its kernels, assets and module source are 0.15.1's, and its `hydo-drive` is
  the epoch 11's. The re-pin of `hydo-world`, `hydo-world-tls` and `hydo-grpc` moved 9 hvx and 9
  Mac images (docs/REBASELINE.md section 51). The shop's two hvx images are recorded with the
  inputs folder that every release's check uses. Both releases were built twice to the same bytes,
  and the Mac one is signed and notarized. Both were verified on every engine, and on KVM a
  runner rebuilt the Linux tarball byte for byte. The tag's workflow published the crates,
  `hydo-assert` and the Go tag, and the Homebrew tap names 0.16.0.
- Milestone 556 (tentative number): five problems of bug campaign Z. The diagnosis of a
  readiness check names the whole wait and the service log's lines that name the cause, and it
  names `writable: overlay` for a write to the read-only root. A second `groups:` list merges with
  the first, and `hydo compose` knows KurrentDB's chunk files. From the fingerprint epoch 12 the
  client partition is sized from the file system's room, and the nodes of one cluster start
  together, 2 s apart. Nothing recorded moves at the epoch 11.
- Milestone 557 (tentative number): two problems of bug campaign AA. `hydo compose` imports a
  `build:` service with an `image:` tag as a local build without asking a registry. A stale login
  on the importing machine no longer puts a credential warning into `hydo.yaml`. From the
  fingerprint epoch 12 the KVM engine's loop clock counts at three loops of one process. Kestra's
  schedule with 4 vCPUs and turns then no longer ends as a SPIN. Nothing recorded moves at the
  epoch 11.
- Milestone 558 (tentative number): four problems of bug campaign AB. An image service whose
  start runs `service ... start` or `systemctl start` gets `pid_namespace: true` from `hydo
  compose`, `hydo build --check` or `--auto`, and the diagnosis quotes systemctl's `Running in
  chroot` line. The import lists its renamed services and names them as `api_worker (Compose:
  api-worker)`. The diagnosis of a failed check shows the check's earlier lines. From the
  fingerprint epoch 12 a failed run keeps the start and the error lines of a long service log.
  Nothing recorded moves at the epoch 11.
- Milestone 563 (tentative number): the reruns of a failure and the shrink candidates that run
  through the shrinks' snapshots take their resource account. Before, those runs had empty
  `resources` on KVM by default and on hvx with `--shrink-from-snapshots`. A run that continues
  from a snapshot starts its account from what the snapshot's run had read, and its account file
  is the same bytes as its run from S1. Nothing recorded moves at the epoch 11.
- Milestone 561 (tentative number): fork at a fault is measured and not built. A first run could
  continue from a snapshot of an earlier first run taken before their common first fault. Only 3
  to 8 of 40 first runs share such a part, on hvx a snapshot costs more than the part, and on KVM
  the seeds 1-40 gain nothing. Nothing recorded moves at the epoch 11.
- Milestone 559 (tentative number): the race finder. `hydo explore --strategy races` draws no
  fault. It starts as many commands together as the plan allows. It holds the packets to a
  front's and a store's port in lockstep slots, the new netem argument `slot,<ms>ms` of `N=` and
  `O=`. On plain workloads of Kimai, QloApps, Indico and EverShop on KVM it hit the race in 14 to
  20 of 20 runs. The default strategy hit it in 2 to 8 of 20. Every failure replayed, and nothing
  recorded moves at the epoch 11.
- Milestone 560 (tentative number): promise mining. `hydo rules propose [DIR]` reads the tables
  that a repository declares and proposes the promises that the app keeps in its code. Its eight
  rules read the shapes of the tables, such as stock that goes below zero, a limit beside the rows
  that refer to it, and overlapping bookings. `--write` and `hydo
  onboard --auto` write them as checks. It proposed 9 of 13 hand-written checks of nine bug
  campaigns' examples, and those checks caught the known bugs on KVM. Nothing recorded moves.
- Milestone 562 (tentative number): promise mining across tables, in more frameworks, and in
  SQLite. Three rules count through a second table or an array: a quota through a table of
  pairs, a room type's bookings against its rooms, and a poll's vote counts. Eleven front ends
  read CodeIgniter, Rails, Knex, Kysely, Sequelize, TypeORM, Doctrine, Prisma, Drizzle, GORM,
  xorm, and Ecto. A SQLite file is read through the app's own image, and every rule has a planted
  change. The scan proposes 13 of 14 hand-written checks. Nothing recorded moves.
- Milestone 565 (tentative number): the race finder's second part. `hydo explore --races-every N`
  makes every N-th seed of the default strategy a seed of races, and an image of the fingerprint
  epoch 12 gets every fourth seed. On four race examples it broke the rule in 61 of 160 runs
  instead of 34, and four fault examples kept 15 of their 17 kinds. A new example, `seats`, has a
  race between threads of one process. The strategy found it with `--preempt` on hvx and with
  `--turns` on 4 vCPUs of KVM. Nothing recorded moves at the epoch 11.
- Milestone 566 (tentative number): the retry tester. hydo-drive's read-back sends each write
  without a clear answer again after the faults, with the same idempotency key or event id, and
  judges the answers (`drive.<resource>.retry_answers`) and each key's effects (`effects:
  at-most-one`). `hydo onboard --auto --retries` writes the lines, and they are the default from
  the fingerprint epoch 12. On KVM it found Pretix's locked keys and Svix's failing keys without a
  hand-written client, with no false alarm on Formance Ledger and Meilisearch. Nothing recorded
  moves at the epoch 11.
- Milestone 564 (tentative number): where a KVM exploration's host time goes, and the clock page.
  On GitHub's runners the clock reads and the system-call clock's breakpoint stops were 43 % to
  78 % of the KVM engine's time. From the fingerprint epoch 12 the guest kernels count both in a
  page of guest memory, and the engine counts each read as an exit. Explorations on runners took
  27 % to 37 % (Redis), 53 % to 54 % (the voting app) and 42 % to 66 % (the stack) less time.
  Each schedule of the epoch 12 gave one value in every run. Nothing recorded moves at the epoch 11.
- Milestone 569 (tentative number): the console's strings on KVM. With the clock page, the console
  still made 73 % of a Redis exploration's exits: each byte of output and, more, each byte of the
  host's typed input was an exit. From the fingerprint epoch 12 the guest's 8250 driver moves whole
  strings through the clock page, one exit each, in the same four kernels. Explorations on runners
  took 39 % to 48 % (Redis), 18 % to 22 % (the voting app) and 5 % to 8 % (the stack) less time.
  Each schedule gave one value in every run and on AMD and Intel runners (the voting app's `fp` as
  before). Nothing recorded moves at the epoch 11.
- Milestone 572 (tentative number): where the Mac engine's time goes, and two cuts.
  `HYDO_HVM_PHASES=1` splits a run's host time by the type of exit. The system-call clock's
  stops were most of it, and most of them were page faults at the kernel's vector. From the
  fingerprint epoch 12 the breakpoint is at the kernel's call of `el0_svc`, and snapshot copies
  run on several threads at every epoch. Explorations of Redis, redis-bridge and the voting app
  took 18 % to 21 % less time. Nothing recorded moves at the epoch 11.
- Milestone 574 (tentative number): the clock page and the console's strings on the Mac engine.
  From the fingerprint epoch 12 the Mac guest kernels read the clock and count their system calls
  in a page that the engine keeps, with the values of trapped reads. They move the console's
  strings and typed input through it too. Three new Mac kernels are pinned. Explorations of Redis, redis-bridge
  and the voting app took 25 % to 48 % less time than at Milestone 572's epoch 12. Nothing recorded
  moves at the epoch 11.
- Milestone 567 (tentative number): the account of a failure in plain words. `hydo run`, `hydo
  report` and `hydo explore` show a failure first as six short parts. They say what the app
  promised, what hydo did and when, and what happened instead. Then come the likely cause, how to
  see it again, and how sure hydo is. Rules over the run's own files make each part, without a language model. Nothing
  recorded moves.
- Milestone 570 (tentative number): contrast runs. After a failure, `hydo run --contrast` and
  `hydo explore --contrast` run up to three variations of its schedule, picked by the type of
  failure. Examples are a kill in place of a power cut, a graceful stop in place of a kill, and the
  same commands one at a time. The account's likely cause then says what they show. Nothing
  recorded moves.
- Milestone 568 (tentative number): the leak finder. `--leaks` of `hydo run` and `hydo explore`
  reads each service's threads, processes, sockets, open files, and memory from guest memory
  after every command of the workload. An OK run fails when a count grows with the commands after
  the warm-up and is still there at the verdict. Planted leaks of a file, a buffer, and a socket
  after a reconnect were found and shrunk on hvx. Healthy examples kept their fingerprints and
  passed, and nothing recorded moves.
- Milestone 571 (tentative number): the API consistency check. `hydo-drive api` sends creates,
  updates, reads, lists and deletes from several clients at once. `type: api-consistency` judges
  stale reads, reads that go back in time, deleted objects that come back, lost updates of a
  versioned API, and the list after the faults. `hydo onboard --auto --consistency` writes it.
  A planted stale cache and lost update were found and shrunk. The fix, Mastodon, NocoDB, and
  Plane had no false alarm. Nothing recorded moves.
- Milestone 573 (tentative number): workloads from an app's recorded traffic. `hydo onboard
  --from-har FILE` and `--from-postman FILE` turn a recorded session into hydo-drive's plan. The
  plan has the session's sign-in, the ids that one answer gives the next request, and one
  resource per write route that a later read shows. A check reads the session's public pages. On five
  onboarded web apps, Gotify, Mealie and ntfy ran with no hand edit. Gotify found its known
  power-cut loss, and ntfy a candidate loss. Navidrome and Trilium need plan lines that
  hydo-drive cannot say yet. Nothing recorded moves.
- Milestone 575 (tentative number): hydo-drive's request steps for recorded sessions. The plan
  says a `firstuser` form that answers with a redirect, and a token after a scheme word in a
  header of its own. It also says a header with a kept name, the session's CSRF token (`csrf`,
  `{csrf}`), and multipart sign-ins. `--from-har` writes them, and a recorded `Idempotency-Key`
  becomes the retry lines. Navidrome and Trilium now run from their recordings with no hand edit
  and find their known losses. hydo-drive's bytes change; the epoch 12's re-pin carries them.
- Milestone 576 (tentative number): restores and fingerprints from the pages a run wrote. The Mac
  engine makes guest RAM read-only at stage 2 after a snapshot is taken or restored. The guest's
  first write to a page then stops the vCPU once, unseen by the guest. A restore rewrites only
  the pages written, and a fingerprint takes the other pages' hashes from the snapshot's.
  Explorations of Redis, redis-bridge and the voting app took 33 %, 17 % and 4 % less time at the
  epoch 12. With `HYDO_KVM_WRITTEN_PAGES=1` a KVM restore gives back only the written pages
  instead of mapping all of RAM again. It is off by default since merge batch 23, because it
  gave no gain on KVM. Nothing recorded moves at any epoch.
- Milestone 578 (tentative number): the fingerprint epoch 12. Its nine defaults are on. Among them
  are the KVM and Mac engines' clock pages with their seven new guest kernels, the seeds of races
  in `hydo explore`, and the start of long logs after a failure. hydo-drive is re-pinned with
  Milestones 566, 571, and 575. Every KVM and Mac value of `recorded.json` moved, and on hvx only
  the image bytes and one failed run. The Qdrant example's pause on KVM moved to 60 ms. The
  quickstart's exploration takes 53 % to 59 % less time on KVM and the Mac than with 0.16.0.
