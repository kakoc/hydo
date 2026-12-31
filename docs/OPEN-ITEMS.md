# Open items

This page lists what is left of hydo's work: each gap, unfinished proof, and decision that
waits. Other files cite an item by its number ("open item 105"), so the numbers never change.
A new item takes the next free number, after the last item of this page. An item that is
done is removed, and its number is not given again.


Items marked [user decision] need the user before anyone acts on them. Each item names the
milestone where it is described. The full text of each item as of 2026-11-08 is in
`docs/HISTORY.md` Milestone 187.

2. [user decision] The single-Kafka image and the onboarding stack example keep Kafka's default
   retention and `skip-log-bin`; fixing them moves unrelated baselines (M63).
3. [user decision] The build machine's disk fills up; cleaning other sessions' outputs needs the
   user.
4. Several vCPUs: no NMIs between CPUs, no logical-destination routing, and at most 4 vCPUs
   (M69). `hydo/explore/TURNS.md` lists the module wishes.
5. Guest AVX: no AVX-512, XSAVEOPT, XSAVEC, XSAVES or PKRU (M68). On KVM, VT-x cannot make
   XSAVEOPT, XSAVEC or XGETBV with ECX=1 fault, so a v3 guest program that uses them without
   checking CPUID sees the core's own behaviour (M189).
6. The benchmark defect d11 is found rarely; measuring its rate needs more repetitions (M67, M72,
   M139).
7. fwupd still runs on the bare-metal machine. Old single outliers were not checked against its
   times (M65).
8. etcd 3.5.5: why issue 14685's second symptom needs a later pause of another member was not
   investigated (M78). At the fingerprint epoch 4 no schedule of a 90-schedule sweep reached the
   second symptom (M302). At epoch 5 a sweep of 30 schedules reached it again with
   `K=etcd2@25+1 P=etcd1@27+1`, and the list shows the issue by both symptoms (the 0.5.0
   release). At epoch 6 that schedule still gives the second symptom, and since the 0.6.0 pass it
   also breaks the history check of `hydo-hist.yaml`. A search with timed kills and pauses inside
   a step was not run.
9. Explorer gaps. The oracle reads Kafka before its restart after a kill at the last order (M55).
   The `xt` shrinker keeps a seeded policy (M49). An OK verdict shows only the first invariant's
   details (M47).
10. etcd 3.6.8 against 3.6.9 needs timed pauses aimed at the leader.
11. Images built before M71 drop netem's queue when a delay fault ends.
12. Processor Trace limits: no guest modules, no JIT-compiled Java, and buffers of about 1 GiB can
    fail to allocate (M40, M44).
13. Loops without VM exits (M48, M53, M57, M194, M274). The KVM engine interrupts one with
    `guest.branch_tick` on an Intel host with a counter of the guest's branches (M274). The Mac
    engine resolves a loop that repeats the whole machine, TigerBeetle's since M274. It cannot
    interrupt a loop whose memory changes in every pass, such as kine's: an M2 has no counter of
    the guest. The guest PMU that macOS 15 emulates with guest EL2 (M3 and later) was not
    measured.
14. Older limits: the PMU clock is not instruction-exact (M33), host performance counters are off
    while a PMU-clock guest runs (M34), and a read-write ext4 root is not done (M29).
15. Images not rebuilt with the pinned tools: `explore-cc0/1/cc`, `explore-dx` and `richcov`
    (M50, M61, M108).
16. Linux release: the udev rule's group setup and `install.sh` without `--no-module` were never
    run on a machine (M75, M81, M149, M154).
18. Compose import: one bridge for all Compose networks, no per-service hostname or PID
    namespace (M84, M95).
19. gRPC faults: no TLS and no injected trailing metadata (M90). Test composer: `cargo hydo` was
    not run end to end through a release (M86).
20. History checkers: no G-nonadjacent snapshot-isolation cycles; multi-key `txn` only in unit
    tests (M87).
21. Fake services: the world carried across a power cut is limited to 3,000 bytes (M89).
22. Generated gRPC drivers: plaintext only; the Mac release does not ship `hydo-grpc-gen` (M91,
    M113).
23. The skill was run only with Claude Code; other tools are out of scope (user, 2026-10-30).
24. The rust-kv binary depends on the checkout path (M140, M163).
25. Safety net: syzkaller does not know the newer ioctls and module parameters (M97, M138,
    M156).
26. Error logs: no run on the Mac or from a release; no saved error-kind regressions (M94).
27. Platform differences: `hydo module` and udev only on Linux; the static Linux `hydo` refuses
    `--arch arm64` (M107).
28. Example manifests' comments still name Python-era paths; their text is inside images (M107).
29. Python left in build scripts for the build machine (M108).
30. Guest control: a schedule's own `rb=` is refused for agent images; a hang over the serial
    line stays unexplained (M136, M138, M140). Several vCPUs run on agent images since M205.
31. The Rust test SDK still writes history checks in the retired `test.checks` spelling (M114).
32. Results format: only Rust has a reader; `hydo-bench`'s own files are not in the format
    (M115).
33. hydo-world's gRPC proxy sends a trailers-only answer without trailers (M111).
34. The hvx engine: an unreadable console ends a run with `ERROR vm`; Intel PT can fail with
    ENOMEM on the shared machine (M132, M137).
36. Copy-on-write VMs (M138, M140, M335). On the Mac engine they are built since M335. The
    workers of one exploration map guest RAM from the snapshots' shared RAM bases, and each holds
    only the pages it writes (`docs/design/mac-cow.md`). [user decision] What is left:
    - copy-on-write VMs and a shared read-only root on hvx, which need shared, write-protected
      pages in the module's RAM and disk arrays;
    - the host-call port on the Mac engine.
37. The M48 Mac boot fingerprint was never taken with the Rust engine (M147).
38. NATS JetStream (M141, M235, M245). On hvx, one VM reaches Jepsen's 3.2, 3.3 and 3.5
    (`examples/nats-jetstream/storage/` and `blocks/`); the Mac runs of 3.1 and 3.4 have no
    x86_64 run. What is left:
    - Five nodes, the shape of most of Jepsen's runs, were not run.
    - The Mac engine and KVM did not run `blocks/` or the strict `L=`.
    - Under the strict `L=` the first schedule of 3.5 passes on the default image, because the
      stream stalls until the node with the messages is back. Which part of the strict form
      decides that (the writeback or the silent links) was not separated.
    - Seed 2 of the exploration on `blocks/` lost 4 acknowledged messages after 4 flipped bits in
      a middle block of the running stream leader, with the replicas in agreement. Not
      investigated.
39. [user decision] `~/hydo/build/explore-binlog-ret-xr-nq-disk.img` and old benchmark image sets
    on the bare-metal machine wait for deletion (M145, M146).
41. [user decision] Public content: freeze-sweep results without the system they were measured on
    (M73, M76, M92).
42. Image records: the benchmark images lack the record; a regression's `# expect: fp=` line has
    no epoch (M155).
43. The suite's recorded values of M121's agent boot check are older than M140 (M156).
44. [user decision] License compliance: the sources archives must stay available; three SPDX
    expressions are approximations; a lawyer's review is open (M158).
45. The KVM engine with several vCPUs (M213, M219, M227). The fixed SMP kernel `b40b2711…` gave
    one fingerprint per schedule on one Intel host, a Xeon 6975P-C, and on five AMD hosts (M227). On that Intel
    host a run from an explorer worker's S1 on 2 vCPUs ended with another fingerprint than the
    fresh boot. Its verdict and transcript were the same. In the fix, the snapshotting machine goes on
    in a fresh VM with the loaded states. The fix passed run 43535344097 on eight hosts. Five were Intel (Xeon 6975P-C and Xeon
    Platinum 8573C) and three AMD (EPYC 9V74 and 7763). Each passed smp-check 13 of 13, turns-check
    7 of 7 and kvm-check 15 of 15. The engine's read-back lines appear on Intel only. They name the
    hidden attributes of unusable null segments (DS, FS), which Intel's VMX normalises in a load.
    `hydo repro` of a run's folder
    and `hydo explain` were not run on KVM with several vCPUs. `bzImage-kvm-smp` is in no
    release. On AMD, RDRAND, RDSEED and TSX cannot be made to
    fault, so a guest program that uses them without checking CPUID sees the host (M159, M161). A loop that
    counts in memory is still never proven (M194). The full-state cycles and the fingerprint
    without KVM's stale event fields are the default since M204 (h closed). Of the epoch-2
    values, only the Redis example's two schedules ran on AMD, with the Intel verdicts (M210).
46. Homebrew: no Linux formula (M168).
47. The install cache: no pruning (M162). Its Linux side fetched from GitHub in M210.
48. [user decision] The Rust test SDK is unpublished until the user decides about code-first
    tests (M160, M163).
49. `hydo diff` and `hydo explain`: deeper levels need engine additions (M165).
51. Web apps (M166, M253, M254, M284). Since M253 `browser:` runs a team's Playwright tests as
    the workload and watches the pages; M166's hand-written driver stays an example. Since M254
    the screenshots leave the guest and `screens: compare` checks them against references. Since
    M284 the Mac engine runs it, with the root on the image's disk (open item 145 has what that
    left). KVM ran it in M254 on seven hosts of GitHub's runners (Intel and AMD), with hvx's
    verdicts and one fingerprint per schedule and vendor. Left:
    - M265 explains and fixes the KVM runs that first stopped in early boot with `SPIN`. The
      spin observer's own looks slowed the 4 GiB guest's memory setup past the 10 s limit.
      The web-shop example did not run again on KVM after the fix.
    - hvx did not run M254's code, so no hvx run has screenshots in its run directory yet.
    - An exploration's report page shows each problem's run's filmstrip since M334, but not the
      other screenshots, which the explorer writes to `consoles/<tag>.screens/` beside the
      run's transcripts.
    - One pinned Playwright version (1.65.1). A team on another version needs its pin added to
      `hydo_manifest::browser::CATALOG`. Firefox and WebKit were not tried.
    - Since M258 `browser.explore` walks through the pages without tests (open item 124). Cypress
      suites do not run.
    - The watcher hooks the instrumentation that Playwright's own runner uses for traces, an
      internal interface that a new Playwright version may change.
    - An exploration of `T=` clock steps and of `P=workload` pauses against a frontend was not
      run, and neither was a frontend with its real backend through `browser:`.
52. The skill: `hydo skill update` never ran against the real GitHub API (M170).
53. The benchmark images and the browser example are not in `recorded.json` (M164, M177).
55. [user decision] The label `full-ci` does not exist on GitHub yet (M171).
56. `hydo inspect` was not run on KVM; no MCP server (M178). The diagnosis's replay into a
    recovery boot ran on the Mac, not on hvx (M192).
57. `hvx_hugeram_test 8192` is in `deploy-metal.sh` since M192, but the suite has not run with it
    yet (M179, M192).
58. `tls:` and `writable:` were not run on hvx or arm64 (M180).
60. Ready-made SQL workloads: the MySQL dialect and arm64 ran only in unit tests (M182).
61. Storage faults (M183, M235, M245). The plain `L=` keeps what Linux wrote back without a sync,
    and its peers see the node's connections closed. `L=...:strict` (M245) drops the first and
    silences the node. What is left of the strict form:
    - The writeback setting is the whole guest's, so the other services keep their unsynced
      writes in memory too, and a whole-guest cut in the same run takes more of them.
    - Dirty data beyond `vm.dirty_background_ratio` and the journal's metadata still reach the
      disk without a sync.
    - A closed socket of the dead node sends its end again after a timeout, which can reach a
      peer after the bridge port is up again. Without `network: bridge` no link is cut.
    - It ran on hvx only, and the explorer does not draw it.
63. [user decision] Trusted publishing works since 0.3.0. The npm entry expires after two days
    unused, so add it just before a release. A crate new to `cargo install hydo` needs its first
    version published by hand (M186).
64. YugabyteDB showed that the explorer never cuts links between peers of one cluster (M193).
    The readiness deadlock, the logs outside stdout and the `cf=` recovery clock are fixed (M202);
    the empty CPUID cache leaves have `guest.cpu_cache` (M203, the default since M204).
65. [user decision] Two identity-corpus schedules keep "the last token wins": a second `N=` on
    one target and a second `T=`. Refusing them, or applying several clock steps, re-records one
    case each. Also left: `G=` and `L=` lists, `O=` partitions, several `N=` windows at once, a
    primary followed during the fault, and runs on hvx and KVM (M195).
66. Messaging checks (M196, M346). The onboardings of Redpanda (M279), ClickHouse (M311), Iggy
    (M314) and GreptimeDB (M343) ran them in VMs, and M346's claim `acked_outcome` ran on the
    Mac engine.
    Per-window measures and `Exploration.messages` are not built. The Go, Python and
    JavaScript SDKs have no messaging helper: their clients write the generic records, as the
    shared case `sdk/cases/history/messages` does.
67. The GitHub action ran on 2026-11-13 in a private trial repository with the 0.3.1 Redis
    example. Its 2-CPU runners have KVM. A push passed with 0 findings. A pull request that set
    `appendfsync everysec` failed with 2 new findings in one comment, each with its minimal
    schedule and `hydo diff`. The trial found that the action checked `/dev/kvm` before udev had
    applied its rule; fixed in `500a0b7a`. The tags `action-v1.0.0` and `v1` exist since then,
    and `release.yml` starts only on full version tags. The GitLab template never ran (M197).
    Stage 2 (M223) and M286 ran only on this Mac with the Mac engine. The action's `merge`,
    `recorded`, `history` and `pull-request` inputs, `comment.sh`, the matrix example of `hydo
    guide ci` and the two workflows of `action/examples/` passed actionlint and shellcheck but
    never ran on GitHub; `comment.sh` ran against a fake `gh`. What is left:
    - a trial of `action/examples/` on GitHub, with a pull request from a fork (the checklist is
      in `docs/HISTORY.md` Milestone 286);
    - the examples and the guide name hydo 0.4.0, the first release with these commands;
    - an older hydo that records into a store drops the order of its runs (`recorded`), and the
      page then orders the run files by name;
    - a recorded run's seconds per seed include its shrinks and its boot. Small runs give a high
      estimate: 2.5 s against 1.2 s in the proof;
    - proposed regression files, and one shrink per signature across shards (each shard shrinks
      its own).
68. Agent environments: the guest has no network and one vCPU. There is no incremental state
    hash, so the full fingerprint costs about 0.8 s per call. A snapshot cannot be dropped, and a
    session on hvx holds only 5 branches (M199).
69. The KVM engine gave two fingerprints for one Ghost schedule
    (`H=mailgun.messages@0-12:status=500,effect=yes`) with the same transcript, consoles and
    verdict; not investigated (M200).
71. The `cf=` clock carry of `guest.clock_after_cut` ran only on the scripted engine; hvx, the
    one engine that applies `cf=`, did not run it. `start_after: started` ran on the Mac only
    (M202). The restart of a service that ends during its readiness check ran only on the
    scripted engine (M204).
75. Several vCPUs and the turn sweep (M205). The sweep bisects only between the lengths it ran,
    so a narrow band between two grid points stays hidden. At epoch 2 the dense sweep of the
    nats-server image stepped over the failing `q=18140`. A test workload with services or with
    `faults:` was not run.
77. The preemption record (M208) exists on the KVM and Mac engines only. hvx's points fire
    inside the kernel module: `pp=` is a shorter tick period and `xt=` adds extra ticks. A record
    there needs a module change: a small log of the ticks the schedule forced, with RIP, CR3, and
    the FS base, read by a new ioctl. Without it, a verdict that flips between two hvx timing
    schedules cannot be traced to the tick that made the difference. The record names a thread
    by its thread pointer, not by its process or thread id; reading the guest kernel's `current`
    task needs its symbols. On the Mac the record ran only with the scripted tests and one Redis
    schedule, not on a flaky test. Once, in the full tier on this Mac, the scripted KVM test
    `the_rewind_mode_changes_nothing_without_a_counter_loop` gave two fingerprints. It then
    passed 50 times, 44 of them under CPU load. The cause was not found; if it is a rare
    nondeterminism of the rewind mode, CI's full tier can meet it again.
78. An image's bytes depend on the file modes of the tree it is built from. `hydo build` copies
    the manifest into the image as `/etc/hydo/hydo.yaml` with the checkout's mode. 0.3.1's first
    hvx re-baseline ran in a tree unpacked under umask 002, and every image got new bytes. Unpack a
    tree for `hydo-bench rebaseline` or a release build under umask 022. Normalising the mode in
    hydo-build would move the bytes of images built from such trees only, but it is a builder
    change for a release that may move image bytes. Also seen in 0.3.1's Linux full tier, once:
    `hydo-compose`'s `compose_equals_python` failed and then passed three times alone; the cause
    was not found.
79. The steered search (M209). What is left:
    - The Go, Python, and JavaScript SDKs have no steered values; their case readers skip
      `sdk/cases/steer/`. Adding them moves the bytes of the python-kv and node-kv images,
      whose SDK files are inside them, so it needs a re-record.
    - The search has one value. Values per code location as in IJON are not built, nor a
      distance that hydo computes itself (a fault's step against the step of a logged event).
    - No run showed a benefit. On Qdrant the failure sits next to passing schedules of any
      length, and on hvx the length does not move. The option stays experimental until a system
      whose value falls step by step towards its failure is found.
80. CPU-limit pauses (M211, M216, M226). `P=workload@<at>~<off>:<dur>` stops the whole
    workload's process tree, and `P=workload/<thread>@...` (M226) only named threads, on hvx.
    What is left:
    - A pause of threads runs on the Mac and KVM engines since M234 (the fingerprint epoch 3:
      guest kernels with cgroups). It fails Qdrant's test on the Mac at 11 of 81 starts. On KVM
      with one vCPU it fails it at 1 of 81 starts (239 ms) on four AMD and Intel hosts. At the
      fingerprint epoch 4 it fails it at 1 of 120 starts (208 ms, M302). At epoch 5 it fails it
      at 1 of 120 (207 ms, the 0.5.0 release). At epoch 6 it fails it at 2 of 131 starts from
      179 to 309 ms (179 and 222 ms, on AMD and Intel, the 0.6.0 pass). At epoch 7 it fails it
      at 1 of 80 starts (243 ms, on AMD and Intel, the 0.8.0 pass). With two vCPUs
      no start from 390 to 460 ms failed it on KVM: 50 passed and 21 ended in ERROR. A wider
      window was not searched, and the ERROR's cause was not read.
    - On an image built before epoch 5 the timer's freeze script ends the run with an error. This
      happens when a thread it listed exits before its move into the cgroup (11 of the 81 starts
      of Qdrant's test on the Mac). It also takes the first session leader with `HYDO_FROM` in the
      order of `/proc`'s names, which can be a watcher of busybox's `timeout` (M296). From epoch
      5 the timer uses the reaction's script, which takes the largest session and leaves an
      ended thread out (M338). A probe with short-lived processes gave the ERROR at 3 of 3
      offsets on an epoch-4 image and OK on an epoch-5 image. The watcher's session was not
      shown in a run, and Qdrant's 81 starts did not run again.
    - A pause of a service's thread, and pauses that repeat in every period of a CPU limit, are
      not built.
    - The blind exploration does not find Qdrant's 1 ms windows: 0 of 300 schedules with starts
      from 0 to 5,000 ms. The search needs `--pause-min` and `--pause-max` around the moment.
    - KVM did not run a pause of the workload yet: the one-off workflow on the branch
      `tmp-workload-pause-kvm` runs the etcd example on a GitHub runner. The etcd and Qdrant
      examples are not in `hydo/onboard/recorded.json` yet.
81. Compose builds (M214). A Docker build rarely gives the same bytes twice. Docker 28.4 writes a
    pointer into the history of an `EXPOSE` step, so each rebuild of such an image stops
    fetch-images.sh until `HYDO_ACCEPT_REBUILD=1`. The real build ran on a Mac with Docker only;
    Linux and Podman ran only with a fake command. `ssh`, `secrets`, `dockerfile_inline` and
    `additional_contexts` are not passed to the build. No VM ran a built image.
85. The state search (M212). What is left:
    - The Qdrant flaky test on KVM, the one target where only the timing varies, was not
      measured: the build machine was not reachable.
    - The KVM engine's change (timing kept in a snapshot, and `TIME`) ran only in the scripted
      tests, never on a real KVM host. The Mac engine's change ran on the Mac.
    - The shrinker does not know `br=`: a shrink candidate of a timing branch loses its branch
      point. Explorations with timing branches need `--no-shrink`.
    - hvx has no timing branches: its snapshots of `tj=`, `xt=`, `pp=`, `q=` and `cf=` schedules
      stay refused, so the search cannot branch towards d11.
    - A search runs on one worker, because the snapshots live in one engine process. M340's
      shrinks from snapshots continue on the worker that holds the snapshot for the same reason.
86. TigerBeetle's issue 3960 (M217). The directed schedule `tie/` runs one replica only. In a
    three-replica cluster TigerBeetle clamps request timestamps to the cluster's agreed time, so
    the guest-clock construction does not carry over. Whether every replica stops is not
    checked. The release binaries are stripped, so the guest shows `panic: reached unreachable
    code` without the assert; no build with symbols ran. The Mac engine boots TigerBeetle's
    single replica since M274; the `tie/` schedule did not run there. Since M222 a replica that stops in a run without faults
    gets its own verdict, and the checks run; the `tie/` schedule did not run again with it.
90. One shrink per cause (M218, M225). `hydo explore --shrink-causes N` shrinks up to N failures
    of one signature, each with other fault kinds. Two causes with the same fault kinds, such as
    Lago's two kinds of clock step back, still share one shrink. The default stays 1. Open items
    87, 88, 89, 91 and 92 were closed in M225: `after: commands`, `test.first_records`, a failing
    check's output in `result.json`, `services[].job`, and `T=<at>:@<point>` with
    `clock_points:`. They ran on the Mac engine and in the scripted tests only. No run used hvx
    or KVM.
94. The web page of `hydo report --html` (M220). Its section "Versions" reads the
    `versions.json` of `hydo versions` by its types since M221. The CI page ran only on the
    recorded example `mac-shop-ci-run`, which has no replay directories, so a CI finding's
    timeline was never shown from a real `hydo ci run`. On hvx the page ran only on the recorded
    runs of `tests/fixtures/inspect/`, and it never ran on a run with forced preemption points.
95. `hydo versions` (M221). A timing-sensitive finding depends on its image's exact bytes. etcd
    14685's schedule of M206 passed on 3.5.5 images built with `--param` outside the
    re-baseline's staging, so no hvx finding reproduced in the proof; `--found-on` warns of this.
    `--git` ran only in the scripted test, and `--all` and contradictions only there and in unit
    tests. Replays run one at a time. `hydo ci run` does not call it yet (stage 2 of
    `docs/design/ci.md` could, for its `new` findings).
96. A failing `.sql` check's rows (M224). On hvx with 0.3.1 and on the Mac with this tree, every
    violation of a SQL check read `<store>: N rows where none may be`, without the rows that
    Milestone 192 appends. Each explanation of the Blnk example needed a `hydo inspect` session
    with `psql`. Since M225 a failing check's lines before its last one, the rows among them, are
    in `result.json` (`details.output`) and `hydo report`; the verdict line still lacks them.
97. Network links from `depends_on` only (M224). A service that talks to another without naming it
    in `depends_on` has no link to it in the fault space. Blnk's worker reaches PostgreSQL and
    Redis, and Blnk's Compose file names neither for it; the example names them by hand. Since
    M374 a group with `links: all` makes its members linked, and `hydo compose` writes such a
    group for the services of one image and one command (the nodes of one cluster). Services of
    other images, such as Blnk's worker and its database, still need `depends_on`.
99. Error kinds and an operation's name (M224). A line that names a reference such as `d5_q` gets
    the template `d#_q`, so every type of operation makes its own kind. The Blnk example's
    `known-errors.yaml` groups them with regular expressions.
100. Lago's invoice twice (M225). A subscription whose cancellation is not committed yet at the
    hourly billing run gets a periodic and a termination invoice for one period. The Lago
    example's RESULTS.md, finding 8, has the cause and a tested fix. It is a Lago bug, and no
    upstream issue describes it. It reproduces with Docker when the database's answers to the
    termination are held for 16 minutes across the billing run: 3 of 3 subscriptions got two
    invoices. Without such a delay it cannot happen, because the run comes 10 minutes after the
    period ends. It is reported as lago-api issue 7164 (2026-11-14). The saved
    regression `cancel-before-billing-tick` depends on the image's bytes: on the image before it,
    the original schedule gave OK. A change to the example's files can turn it into OK, and then
    it needs a new schedule. The billing rule `final_one_invoice_per_period` still counts only
    periodic invoices.
101. `hydo repro`, run by a user on the run directory of a run that root made (`sudo hydo run`),
    ends with an error that the engine cannot start (a missing file); as root it reproduces. Found
    in 0.3.2's verification on hvx. The message should name the directory's owner (the 0.3.2
    release).
102. KVM fingerprints across CPU models (M252). On Intel the one differing part was DR6, whose
    bits 11 and 16 KVM reads back from the host's hardware. They leave the fingerprint of an
    image built at epoch 3 or later; an older image keeps its values. What is left:
    - The proof run of the fix covered a Xeon Platinum 8370C, a Xeon 6975P-C and a Xeon
      6973P-C. No run measured the i7-13700HX; its DR6 of `0xffff07f0` is inferred.
    - AMD and Intel keep separate fingerprints: the guest's FXSAVE writes MXCSR_MASK and the x87
      last-instruction pointer into its RAM differently. The guest sees both.
    - The guest still reads the host's DR6 bits if it reads DR6 itself.
    - The explorer's result cache still keys KVM runs by the CPU's vendor and model.
103. The plain report page (M228). A fresh reader's review is fixed. Every error verdict but a
    failed restart gets the title `The run stopped early`. A service's own log is not in an
    exploration's files, so the page can only name the command that shows it.
104. `hydo onboard` and the plugin `hydo` (M229). `hydo onboard` ran only on the Mac, and the
    messages tutorial did not run on Linux. 0.3.3 is the first published hydo with it. Since
    M332 the skill has hydo's version and ships in hydo's release; the old skill releases
    `skill-v1.0.0` to `skill-v2.4.0` wait for deletion after 0.5.0 is published.
105. Recorded values waiting for the next re-recording pass (the batch rule in "Safety and
    coordination rules"). Each change that moves recorded values adds a line here with its
    milestone and the values it moves; the pass removes the lines. Milestone 578's pass
    (docs/REBASELINE.md section 52) recorded every value of `recorded.json` at the fingerprint
    epoch 12. They include the values that Milestones 556 to 558, 564 to 566, 569, 572 and 574
    moved. It also re-ran the schedules of the examples' RESULTS.md files that cite values of the
    re-pinned `hydo-drive` (Milestones 566, 571 and 575). Milestone 553's pass (section 50)
    recorded the epoch 11's values, and Milestone 522's pass (section 47) the epoch 10's. The
    lines below stay open for the values of the examples' RESULTS.md files:
    - M578 (tentative number): the other values keep their epochs. An image of that epoch still
      gives them. Built at the epoch 12, every image gets other bytes, and every KVM and Mac run
      moves with the kernels of the clock page. On hvx a run moves only where a default of the
      epoch acts. The services of a run of `start_after: started` start 2 s apart (38 example
      folders). A failed run with a service log over 16 KiB reads its start (`log_head`). An
      image with `client.partition: true` can get another size (44 folders). The explorations of
      the strategy `random` draw a schedule of races at every fourth seed, so their counts move.
      Not run again: the exploration counts of Hi Events, Kanboard, Kutt, and Etherpad, and of
      Milestone 571's consistency folders (Mastodon, NocoDB, Plane, and Karakeep, seeds 1 to 20).
      Nor were the explorations of Milestones 566, 573, and 575 in docs/HISTORY.md, which ran with
      builds of `hydo-drive` before its pin.
    - M553 (tentative number): the values of the epoch 11 keep their epoch. The exploration
      counts of Hi Events, Kanboard, Kutt and Etherpad, which ran with the older `hydo-drive`,
      were not run again.
    - M413 (tentative number): no value of `hydo/onboard/recorded.json` moves, because no
      recorded image has a restart policy. Values that the examples' RESULTS.md files give can
      move where a service with `restart: always`, `unless-stopped` or `on-failure` exits during
      its restart's readiness check after a fault. Such runs ended `ERROR <service> restart
      failed`, with or without `(after its power loss)` or `(its files were corrupted)`, or
      `ERROR restart after the faults (<service>)`. Among them are GreptimeDB's
      `G=datanode0@11+1` row and the restart failures of the Directus, Ghost, NATS JetStream,
      Pulsar, RabbitMQ, Restate, Redpanda, and ClickHouse explorations.
    - M420 (tentative number): no value of `hydo/onboard/recorded.json` moves; no recorded image
      has a group whose member's restart fails. Values that the examples' RESULTS.md files give
      can move where a run ended `ERROR <member> restart failed` or `ERROR restart after the
      faults (<member>)` while other members of its group (without `restart: together`) were
      down. Kafka's first round (seeds 5 and 6) is such a run. A run that ended `ERROR harness
      recovery vm` or `ERROR harness boot vm` after an engine line with `(os error 12)` now has
      the verdict `ERROR host out of memory (...)`.
    - M424 (tentative number): no value of `hydo/onboard/recorded.json` moves; none has a
      graceful stop. A run with `K=...:term` or `term-<svc>` sends other commands. It stops the
      main process, a busybox script gives that process the stop signal, and after its end a
      script kills the rest of its session. Its fingerprint and `ctl=` can move. Such values are in
      the RESULTS.md files of Directus, Kafka, Mattermost, NSQ, Paperless-ngx and rqlite;
      rqlite's regression `queued-writes-lost-at-a-graceful-stop` expects a verdict only. A run
      whose `first_` command fails now reads that command's output, so its `ctl=` and
      fingerprint can move; such runs end with an error.
    - M427 (tentative number): the re-pin of `hydo-drive` (x86_64 `3ae771fd…`, arm64
      `5caafbb8…`; docs/BUILD-PINS.md). No value of `hydo/onboard/recorded.json` moves, because
      no example's commands call `hydo-drive`. The fingerprints of the proofs of Milestone 402
      (Dragonfly, Valkey, Meilisearch and ntfy, in its section of docs/HISTORY.md) move. Those
      folders are not kept in the repository, so nothing is re-recorded. An image whose imported
      service runs as a user other than root gets the mount `dst: "~"` only when it is imported
      again, so no recorded image moves for that.
    - M428 (tentative number): no value of `hydo/onboard/recorded.json` moves. `ulimits:` changes
      the commands of a service that has the key, and no recorded example has it. The image
      service's own parent (`own_parent:`) and the logs of a failed run (`guest.violation_logs`)
      are defaults of the fingerprint epoch 8 only. When the epoch is raised, every image with an
      image service gets a new launcher and one more process per such service. So all its
      fingerprints move, and every run that fails moves too.
    - M429 (tentative number): the re-pin of `hydo-drive` (x86_64 `b3be2efb…`, arm64
      `e31373ee…`; docs/BUILD-PINS.md). No value of `hydo/onboard/recorded.json` moves, because
      no example's commands call `hydo-drive`. The images that `hydo onboard --auto` generates
      get other bytes from the new plans and the new program, and none is recorded.
    - M431 (tentative number): nothing recorded moves at the epoch 7. The default build of
      Plane gave the bytes of campaign G's image (`2fe6d7d2…`). The epoch 8 changes more.
      `guest.resolv_conf` then puts `/etc/resolv.conf` into the root of every image (unless the
      project gives one) and of every image service. `guest.ready_as_user` puts `HYDO_PROBE`
      into every readiness check's command. It also puts the user into the `hydo-oci` helper of
      each image service that does not run as root. So every image's fingerprints and
      control transcripts move. A run with a name that `/etc/hosts` lacks also moves in time.
    - M443 (tentative number): nothing recorded moves. `pid_namespace:` is opt-in, and the
      Mac's check of three recorded images gave their bytes and their 19 values. The kernel
      choice now gives the kernels for containers to an image with `writable: overlay` on the
      Mac and KVM, which no recorded image has. The Zulip example's image records that kernel
      now.
    - M441 (tentative number): no value of `hydo/onboard/recorded.json` moves. The clients of the
      examples `zulip` and `rocketchat` write other history records, and `rocketchat` has the new
      command `threadrace`. So every fingerprint in the two examples' RESULTS.md moves. The
      milestone recorded the new values of the runs without faults and of the saved
      regressions. The values of the explorations and of the other single runs there are the
      older client's.

106. The terminal in plain words (M230, M247). `hydo report <run dir>` and the line `hydo
    explore` prints before its runs are in plain words since M247. The real runs of both
    milestones used the Mac engine only.
107. The onboarding fixes of M239 ran on the Mac engine only. `hydo run --memory` counts only the
    processes alive at the end, so a run with kills gives low peaks. `tcp:` probes ran with one
    service, not with `network: bridge`.
108. What the 0.3.3 docs review left is done in M247. The replay at the end of `hydo explore`
    ran on the Mac engine only, on one disk-error schedule of the Redis example. It did not run
    on hvx or KVM, or on a problem whose service writes its own log files (`logs:`).
109. Upgrades (M238, M392). Since M392 a version of an image service has an image of its own
    (open item 199 has what that left). The explorer draws one
    `U=` per schedule and only the selector `all` for a group, and the state search does not move
    `U=`. The Mac and KVM engines ran `U=` only on the scripted agent. The grace period after
    SIGTERM is fixed at 10 s. The example is not in `hydo/onboard/recorded.json`.
110. Rule suggestion (M236). What is left:
    - Lago's `api` service exits during start on hvx (the x86_64 image: a `require` error in
      `bin/rails`, with and without `guest.cpu: v3`), so Lago's rules ran on the Mac engine only.
    - Formance Ledger's six rules were proposed but not run: the ledger's Go link hung twice
      on the shared bare-metal machine.
    - The candidates file has no JSON schema, and `rules-check.json` is not in the results
      format. `messages` and `history` candidates are not run by `hydo rules check`.
    - A planted change is a change of the stored state; a change of the workload is not built.
    - `hydo rules scan` matches words, not syntax; Lago's scan gives 4,217 lines. Since M344
      `--kind writes` lists the routes that write; open item 175 has what it leaves.
    - The listmonk inconsistency (a blocklisting by bounces keeps the subscriptions) is not
      reported upstream, and no exploration ran with the Blnk or Lago rules.
111. What the River onboarding lacked (M233). `hydo onboard` built and saved one image per
    Compose service that shares one `build:`, four identical images here. A service that waits
    for a one-shot job does not get the job's own `depends_on`, so the workers had no link to
    PostgreSQL (as open item 97). A group's `primary:` that asks the database names no primary
    while a kill of the database at the same step holds. Since M407 the run then goes on to its
    checks without the fault. A failing `hydo run` on hvx prints no `hydo:
    VERDICT` line. Since M413 the restart of a `K=` fault follows the service's restart policy: a
    worker that exits during its readiness check is started again by the policy. The import copies
    a Compose healthcheck `pg_isready` without `-h`, which passes during the PostgreSQL image's
    temporary init server. The River example ran on hvx only: the Mac engine was not tried.
112. The Temporal example (M231). Runs whose `eventually_` checks wait their whole deadline
    while the server logs thousands of errors end `ERROR ... exit budget exhausted` on the Mac
    engine (`HVM_RUN_EXITS` is a developer variable). Since M328 such a run names what ran, and
    an `eventually_` check that failed 3 tries or more gives its violation instead. Since M339
    the explorer shrinks such an `exit budget exhausted` error by its signature; a check cut
    short after fewer tries stays an ERROR. The
    importer's `/etc/hosts` has no line for the guest's own hostname, which Docker always gives
    a container; Temporal's entrypoint needed `TEMPORAL_BROADCAST_ADDRESS`. A check cannot tell
    whether its run had a clock step; the example's client records the clock it saw. The
    history, matching and frontend services ran in one process, not apart.
113. Function contracts (M241, M255). What is left:
    - KVM: the proof ran only in the one-off workflow `tmp-contracts-kvm`, whose branch is
      deleted. Its fourth run (43708821939) passed every check on two Intel and two AMD models
      (docs/HISTORY.md Milestone 255). No test of CI runs contracts on a real KVM host.
    - hvx has no breakpoints for contracts: the side module is designed in
      docs/design/contracts.md, not built.
    - On KVM two functions with contracts fit in one program when they read their results
      (three otherwise), one less in a position-independent program. The engine stops in the
      process of the latest system call and in processes with recorded calls.
    - A run judges at most 100,000 calls; the report says how many it did not judge.
    - From Blnk (M260): a clause reads no map or interface value. Since M285 a clause compares
      floats, and `record` lines show maps and interfaces. A report shows only the values a
      clause compares. A string is shown to the literal's
      length, past its own end, and a value read inside `old()` lacks `old()` in its name.
      The Blnk comparison ran 24 blind schedules on the buggy build and none on the fixed build;
      30 and 20 more were planned and stopped for disk space.
114. `hydo k8s` (M243). Its own call of `helm template` and `kubectl kustomize` ran in no test:
    the proof rendered the chart on the Mac and imported the output on the bare-metal machine.
    The imports ran on hvx only, not on the Mac engine, and not on KVM. These are not mapped:
    - A Deployment gives one pod, whatever its replicas, and no load balancing.
    - There is no proxy between a Service's port and its target port.
    - The containers of a pod do not share `localhost`.
    - There is no Kubernetes API (leases, operators, custom resources).
    - The link-style `<NAME>_PORT` variables are not set.

    `docs/design/k8s-import.md` has the whole list.
116. Emulators (M242). They ran on hvx only, with loopback networking: not on the Mac or KVM
    engines, not with `network: bridge`. stripe-mock keeps no state and sends no webhooks, and the
    SMTP proxy records connections, not messages. An emulator's state is lost at a power cut.
    vercel-labs/emulate (Stripe and Resend with state, and many other providers) needs an image
    with Node.js 24 that hydo would build and pin. The changed `hydo-world` reaches a release at
    its next re-pin. M329's (the proxy's `Content-Length` and whole bodies, `if_header:`, and
    `errors:` on an `http` proxy's route) reached 0.5.0. Since M341 the s3 proxy's request shapes
    and conditional routes ran in a VM on hvx and on the Mac engine (`checkout/hydo-s3.yaml`).
    So the s3 emulator ran on the Mac too. KVM ran them too, on Xeon 6975P-C hosts. Since M354
    `durable: true` keeps the s3 emulator's acknowledged writes across a power cut on the Mac
    engine. Since M358 it does on hvx too, also at `cf=` cuts after 20 to 800 flushes, and on
    KVM (an Intel and an AMD host). A multipart upload that is not completed and the user
    metadata that rclone keeps in memory are still lost, and `durable` is opt-in.
117. The clock audit (M248, M350). It reads text, so a reading that passes through an interface
    with several implementations, a channel or a queue is not followed. Its schedules place the
    steps at fixed workload steps. Only the Valkey schedules ran; the Temporal and River
    schedules, and the audit inside a new onboarding, did not. What M350's places of an order or
    a version leave:
    - No schedule of the kind ran in a VM. For Garage `back-long` steps the clock back by an
      hour before step 20; M349's regression of its finding 1 is the same step before step 17.
      Temporal's 4 places were not judged.
    - A place is found where the reading is stored under a name about an order, in the function
      that reads the clock. A version that a SQL statement sets (`SET version = now()`), or that
      a function of another file gets as a parameter, is not found.
    - The comparison that makes a place `high` is found by the field's name in any file, so two
      structures with a field `timestamp` share it.
    - Every service of a guest shares one clock, so no schedule gives one node a clock behind
      the others' (the idea "Clocks per service" of `docs/USE-CASES.md`).
    - Since M382 a wrapper of the clock in any language is followed by data flow. So are
      cached clocks, Go's ticks, functions that return now plus a duration, and Erlang's map
      keys. A reading through a closure, a callback, a channel, or a function of more than 30
      lines is not followed. Examples are GreptimeDB's `build_active_filter` and Restate's
      `gardal` clock.
      A field is still followed by its name in every file, but for one set from a converted Go
      `time.Time`, which only its own file reads.
118. Fakes from OpenAPI descriptions (M249). Response headers (`Location`), nested echoed fields
    and OpenAPI 3.1 `webhooks:` are not generated, and the business reference is not inferred
    (`--ref` names it). A `DELETE` does not remove the saved object, and a `PATCH` saves nothing.
    The example ran on the Mac engine only. It did not run on hvx or on KVM. The changed
    `hydo-world` (`errors:`, `{uuid}`) reaches a release at its next re-pin.
119. Kubernetes in the guest (M246, M256, M274). k3s runs on hvx, and on KVM with
    `guest.branch_tick` and 2 vCPUs on a Xeon 6975P-C runner (M274). What is left:
    - On the Mac engine k3s does not start. kine's watch goroutine loops on a closed channel
      without VM exits, and `select`'s random order changes memory in every pass. The Mac has no
      counter of the guest's branches (open item 13). With embedded etcd the Mac boot stops in
      another such loop.
    - On KVM the forward clock steps `T=2:30` and `T=3:30` gave a second leader span but not
      hvx's two leaders at once; other steps and the explorer were not run there. The
      `containers/` example binds a `/proc/cpuinfo` with a `cpu MHz` line for the kubelet,
      which the KVM guest kernel does not print.
    - On KVM with one vCPU k3s refuses to start without the cpuset controller, which needs an
      SMP kernel. The engine boots the SMP kernel only with `--vcpus 2` or more.
    - On the Mac engine runc needs `--no-pivot`, because the root is the initramfs; containerd
      would need its `no_pivot` option.
    - hydo has no `guest.modules:`: the example stages the modules with `root.files:` from the
      nixpkgs store path, and the Linux release ships 14 of the 57.
    - hydo's faults name services, and k3s is the only service. A kill of one pod is the
      example's knob `Z=`, not a hydo fault. One node only; operators from images were not tried.
    - The explorations of the example ran 48 schedules; the one with `--new-faults` was stopped
      after 8 runs, before it shrank its failure, on a loaded machine. Each cluster is one minute
      old, so every step back of more than an hour meets k3s's certificates.
120. The hvx engine's host-call port (M245). In `hydo explore` on the NATS example's `blocks/`
    image each of the two workers logged `HVX_HC_PUT: No space left on device` 46 times, and the
    runs still finished. `hydo run` of the same image logged none. Not investigated. In M292 a
    recovery boot of `hydo fuzz --vm` with about 90 KiB of carried ids logged it in a loop and
    did not start; its first boot had finished the workload.

121. What the Hatchet onboarding lacked (M250). A service without `image:` cannot have its own
    `env:`. YAML anchors in `hydo.yaml` are read since M316. The import
    took a gRPC server's port and readiness check from the image's `EXPOSE`. It ran one-shot jobs
    in the `setup:` of several services that start together. Links through one-shot jobs are lost
    (as items 97 and 111). `fetch-images.sh` stops on a machine without Docker for `build:`
    services. `hydo onboard` writes `AGENTS.md` and `.gitignore` into the project. A run's verdict
    names one broken rule. The example ran on hvx only: the Mac engine and KVM were not tried.
    In the exploration's seed 1, a worker did not start in the recovery boot after a backward
    clock step; its log was not read. The faults of seed 2 were not separated.
122. What the Saleor onboarding lacked (M251). None of it is fixed:
    - `hydo rules scan` reads a model file only in a folder named `models`, so it reads no
      Django or SQLAlchemy `models.py`. On Saleor it read 1,109 lines of old migrations and none
      of the 25 model files.
    - The scan reads instruction files for coding agents (`AGENTS.md`, `CLAUDE.md`,
      `.claude/skills/`) as documentation, and a GraphQL schema's names but not its
      descriptions.
    - `hydo compose` gives a worker that runs an image with another command the image's
      `EXPOSE` port and a TCP readiness check that never passes.
    - An image service's root is read-only in the guest and writable in Docker. A program that
      writes into its working directory fails quietly. Celery's beat stopped at start, and the
      service counted as ready. Neither the import nor `hydo build --check` warns.
    - A failing `first_` command's own output is not in the diagnosis.
    - An engine that the host's out-of-memory killer ends is reported with the words "the
      engine exited." `hydo rules check` then reports every rule `unevaluated` without saying
      why.
    - `hydo rules check` gives no result for a command rule that is a `hydo-world check` line,
      although the check runs and holds; the cause was not found.
    - Saleor's example ran on hvx only. It did not run on the Mac engine or on KVM.
123. What 0.3.4's docs review left (the 0.3.4 release). A `hydo ci accept` key names the failing
    check, not the cause, so two problems that fail one check share a key. The report says so.
    A key per cause would change the key format of `hydo ci` and of every
    `hydo/known-findings.yaml`. A problem whose runs failed in two ways can show one run's
    schedule in its summary and the other's in its web page. The run page's "Why it failed" shows
    the process table and the kernel log for a failed check too. The web page's property table can
    list one check twice. Without the udev rule, each hvx run leaves root-owned agent logs in
    `hydo-out/`.
124. Walks through the pages (M258, M264). What is left:
    - The Mac engine runs the walks since M284; Vikunja's walks did not run there.
    - Only one step's video is recorded: the step that a finding names (M267), else the last
      that takes an action. Since M334 every run keeps a small screenshot of every action, and a
      failing run the trace of every step, up to 5 MiB per boot. The videos of every step of a
      Memos walk would pass 2 MB.
    - A fault still changes the page itself (open item 129). A clock step changes a memo list's
      order and what a calendar shows, so a shrink candidate without it can take other actions.
    - `repro.spec.ts` maps `H=` faults to `page.route`, but applies a fault with `p=` to every
      request, and gives a backend fault only as a comment. Its native run was tried on the
      web-shop example only.
    - `hydo rules check` runs walks (`I=1`, `I=2` and on) for a walking image; it did not run on
      one. Since M334 `browser.read_back` checks that the pages show the acknowledged objects;
      it does not check their content (open item 168).
    - Only the page invariants' signatures blank generated ids (M264); a project's own rule
      whose message names a random id still gives each shrink candidate its own signature.
    - After a power cut the page checks run in the recovery boot, where no page ran; the pages of
      the first boot up to the cut are not judged. Since M334 their filmstrip and the last
      step's trace leave the guest before the cut, and the read-back check opens the pages in
      the recovery boot.
    - The walk follows no links into other origins and no file uploads, and it sees no canvas,
      no iframe, and no shadow DOM that the accessibility tree does not show.
125. What devices need from hydo (M259; the section "What hydo lacked" of
    `hydo/onboard/examples/rauc/RESULTS.md` has the details). M263 built a reboot of the guest
    (`guest.reboot`) and added disks with caches of their own (`guest.disks`); open item 128 has
    what they left. What is left of the rest:
    - The device's kernel command line, where RAUC reads the booted slot.
    - A power cut inside a step on the Mac. `cf=` runs on hvx only, so the examples cut with
      their own console records and reactions (`A=...:cut`).
    - squashfs and the device mapper in the Mac's guest kernel. RAUC needs a patch there, and
      no engine ran `verity` bundles.
    - A way to keep `G=` off a file of a service's storage, rules for system software in
      `hydo rules scan`, and disk faults and the strict `L=` in the explorer's draws.
126. The device examples (M259). What is left:
    - SWUpdate's candidate is not reported upstream.
    - The Mac engine ran SWUpdate and RAUC with M263's client (real reboots) in directed runs and
      one short exploration only, not in M259's explorations.
    - libubootenv 0.3.8, which both tools use, ignores its `fsync` result. It is fixed on its
      `master` (`ed3fce96`) and in no release; no run showed it.

    Its two hydo errors are fixed in M261: the agent's refused line and the hang after a `cf=`
    cut. What is left of the second is open item 127.
127. A `cf=` cut inside the agent's own disk operation (M261, M271). Since M271 a `cf=` run
    makes the storage faults' mounts and byte reads with busybox in a child process, so a flush
    under an `L=`'s mount leaves only the child waiting. Seed 37 of RAUC's exploration, `cf=83 |
    run T=12:-300 L=device@6+2`, reaches its recovery boot on hvx. What is left:
    - A run without `cf=` keeps the agent's own `mount` and `read`, so a `cf=` run and the same
      run without it send other commands.
    - A `G=` flip's read in a child process ran only in the scripted tests, not on hvx.
    - Any other agent command that waits on the dark disk still ends the run in the ERROR of
      M261 after 200,000 stops. A module flag that fails the dark disk's requests with an I/O
      error would end every such wait. It is a module change, and the reload is the user's.

    Also left: the agent reads its last 1 to 3 staged bytes with a 4-byte `IN`, and the hvx
    engine pads around it (M261). An agent that read them with 1-byte `IN`s needs no padding, but
    a new agent moves the agent pin.

128. Reboots and added disks (M263). What is left:
    - The hvx engine has no added disks, because its one block device is in the kernel module.
      A second device needs its own PCI function, queue, and cache. It also needs its part of
      the snapshot and of the fingerprint, and a disk window. That is a change on a side module
      first, and a reload of the main module after the suite.
    - Some runs refuse a reboot, because their state is not carried into the new boot yet:
      - before any VM: `cf=`, `U=`, test compositions, `perf:`, `fakes:`, `proxies:`,
        `emulators:`, and `walk:`;
      - at the reboot on hvx: tick jitter, extra ticks, `pp=`, and `q=`;
      - at the reboot on the Mac and KVM: tick jitter, `pct=`, several vCPUs, and `spin=rewind`.
    - hydo does not watch `reboot(2)`: a program prints `HYDO-REBOOT` instead, because a change of
      the agent changes every image's bytes.
    - A request is taken in a step, the retry, a failed start after a reboot or a cut, and a
      recovery boot before its checks. Elsewhere it is logged and ignored.
    - `G=` and `L=` do not reach the added disks, the disks start empty (no `image:`), and the
      schedule's `disk=` faults apply to the main disk only.
    - `hydo repro --transcript` types the run's transcript again but runs the boots after a
      reboot by the schedule's policy.
    - RAUC's example kept its loop devices, and RAUC did not run on KVM. Its build makes new
      signing keys and signed bundles, so a fresh build gives another image; `make-bundles.sh`
      keeps them once made. Milestone 266 found that SWUpdate's bundles carried the build's time,
      which split its KVM values between runners.
129. Walks after Milestone 264 (M267). What is left:
    - A fault changes the page itself, and so the walk. Since M390 a control whose role and name
      repeat is chosen by its row's text. Without a clock step, five Memos walks take 5.4 of 72
      actions otherwise, against 13.6 for M334's walker on the same images. M267 counted 7.4 on
      other images. Seed 22's walk still takes 18 otherwise with both walkers; why was not
      traced.
    - M267 measured why M264's walker reached neither Memos finding in seeds 21-60. The share
      link is four controls deep, behind a menu and a dialog, and M258 reached it in 1 walk of
      40. Open item 131 has what is left.
    - The shrink kept 31 of 72 actions. Halves of a step and single actions in the middle lose
      the failure when they change the page that a later action of the failing step needs.
      A delta debugging that also tries the failing step's own actions one by one is not built.
    - The KVM run used the code before the final walker (the kinds by rendezvous, the recording
      of the last step with an action, the shrink budget in runs). web-shop's seed 8 walk passes
      on KVM and fails on hvx: its double order needs a moment of the exit clock.
    - An image built before M264 ignores the range `x<step>.<first>-<last>` and walks the
      actions it was meant to leave out.
131. Walks after Milestone 267. What is left:
    - A recording shows the failing run since M270. Open item 134 has what is left of it.
    - The final walker of M267 reaches neither Memos finding in seeds 21-60. Over those 40 walks
      it clicked Share in 7 and opened Manage share links in 1; M258's walker clicked Share in
      24 walks. A dropped clock step moves 7.4 of 72 actions on M267's walker, 19.8 on M264's.
    - Breadth against a stable shrink. A version of M267 carried the family counts across
      steps, as M258 did. It clicked Share in 21 walks and a copy button in 2. But a dropped
      clock step moved 37.4 of 72 actions on it. A breadth that depends on the page alone is
      not built.
    - Faults inside a step. Since M390 a reaction to the walk's records acts inside a step
      (`A=walk.action#<k>@<step>`, `A=walk.write_acked`), and `hydo explore` draws one for 40 %
      of a walking image's schedules: a kill, a pause, or a power cut. A network fault inside a
      step has no reaction action. Eight blind schedules of Vikunja drew such a reaction in 6
      and found nothing new; no exploration of Memos ran with it, so finding 2 is still not
      found blind.
    - A walk that a power cut ends is not judged by the five page checks. Two walks of that
      version clicked a share link's copy button and passed, because `C=5` cut the power (open
      item 124). Since M334 the filmstrip of the first boot shows what such a walk did.
    - M267's walker did not run on KVM.
132. What Milestone 268 left. The saved regressions are out of the image since M269 (the
    fingerprint epoch 4): `hydo build` writes them beside it, and an edited or new regression
    leaves the image's bytes alone. What is left:
    - d11 of the bug benchmark is not found since M261. It needs a service that acknowledges
      after the disk stopped completing flushes, and a `cf=` run now stops at the flush. None of
      the 61 points `cf=245..305` fails. A trigger with another fault was not searched, for
      example a power loss of MySQL alone (`L=mysql@<step>+<down>`).
134. What Milestone 270 left (the recording that repeats the failing run):
    - Memos's share-link finding has no recording yet. A walker that prints its actions changes
      the image, and with it the walks. On the first walker with M270's change, r31's and seed
      42's walks no longer open the share link's dialog, and they pass with and without `rec`.
      Since M334 a failing run keeps its own frames and traces, so no second run is needed. In
      M390 the walks of seeds 42 and 31 and five more walks with the new walker opened no Share
      menu; no exploration of Memos ran with it.
    - `hydo run` and `hydo repro` of a schedule with `rec` run the schedule twice: once without
      `rec` for the actions, once recorded. A run directory's `walk-script.txt` is written but
      not read back by `hydo repro`.
    - A replayed action waits up to 10 s for its control, and an action that the run did not
      finish is tried again the same way. A recording whose pages answer more than 10 s later
      leaves actions out and says so; none of the seven recordings did.
    - The recordings ran on hvx only, not on KVM.
136. The Mender example (M272). What is left:
    - Its two Mender candidates and the mender-artifact one are not reported upstream.
    - The explorer's `--reactive` draws a reaction's delay from six fixed values. Since M345
      `hydo explore --reactive-at mender.commit_started@3` tries every delay of a range; it did
      not run on this example.
    - Reactions act only during workload steps, and `kill-<svc>` keeps the service down until
      the heal. So no reaction cuts the rollback that a device runs while it boots, and the
      operator's retry after a kill comes only at the workload's end.
    - A service's own output stays in the guest for an OK run; the example writes its log lines
      to the console as well.
    - The Mac engine's guest kernel has no `/dev/loop4`.
    - hvx ran `hydo.yaml` and the four regressions since M276, each with one fingerprint over
      two runs. The two commit regressions keep the Mac's delay of 7 ms. On hvx that cut comes
      before U-Boot's environment is written, so they show the commit that exits 0 after
      U-Boot's own rollback. The rollback of a permanent update needs `+69` to `+87` on hvx
      with the first build's tools. Why `+64` gives it too and `+65` to `+68` do not was not
      investigated. No exploration ran on hvx, and KVM did not run the example.
    - The x86_64 tools build on a Mac under QEMU, whose compilers crash at random. A retry of
      each compile command makes the build finish, but a crash inside one of CMake's checks
      turns a libarchive feature off. So two builds gave two `mender-update` programs, and with
      them other fingerprints and a window of finding 2 that is 5 ms earlier. A build on an
      x86_64 host with Docker, or CMake's checks done once and pinned, is left.
    - Managed mode (`mender-update daemon`) shares the Artifact parser of the first candidate
      and did not run.
137. Walks on Vikunja (M273, M390). What is left:
    - Since M390 a step that meets the login page signs in again (`browser.explore.sign_in`),
      and so does the read-back check. Under disk errors seed 9's walk was on the login page from
      step 4 on; why that session ended was not traced, and the schedule did not run again.
    - A recording replay of a walk that a power cut ends records no video: the video stays in the
      first boot's guest. Since M334 the run's filmstrip and its last step's trace leave the guest
      before the cut; `disk=none | run C=5 I=1` kept 66 frames and the trace of step 4.
    - Under `disk=ioerr` a rule that copies the database through the same disk cannot read it,
      and the run ends in ERROR (seeds 1 and 8). Which read failed was not traced.
    - The words name ids of a JSON answer only. A write whose answer has no id, such as
      `DELETE`, gives `<METHOD>:<path>`, and a rule reads the id from the path.
    - Since M390 the walk clicks a checkbox through its label, so walks mark tasks done, and
      `browser.explore.drag` drags Kanban cards between buckets. A walk reaches the Kanban view
      rarely: none of 4 walks of `hydo.yaml` on hvx and 13 in Docker dragged a card. So
      `hydo-kanban.yaml` starts the walk on the Kanban view; its walk of `I=1` dragged 5 times.
      The Kanban rule says how many places of tasks it judged, not how many of them were done.
    - The power cut's lost tasks are reported as go-vikunja/vikunja#4502 (2026-11-29); the quick
      actions dialog's lost task is not posted.
138. The branch tick (M274, `docs/design/exit-free-loops.md`). What is left:
    - It ran on the Xeon 6975P-C only. The other Intel event (`0x01c4`, Skylake to Comet Lake)
      and hybrid CPUs were not measured. AMD is refused, because its exact count needs root.
    - k3s with the tick ran on one host in one run; the explorer did not run with the tick.
    - While the counter counts, every exit costs 3.8 µs more on the runners, and a read 1.7 µs.
      A landing takes about 1,500 trap-flag steps (90 ms there).
    - A fault of a stepped instruction other than #DE, #UD, #GP and #PF leaves the trap flag in
      its frame. Only user mode is counted, so a loop in the guest kernel stays the observer's.
    - The k3s example is not in `hydo/onboard/recorded.json`.
139. Function fuzzing (M275, M280, M282, M289, M292, M296, M307, M308, M318, M326, M327, M333). What
    is left:
    - The run inside the VM (`hydo fuzz --vm`, M292, M296) is a prototype that ran on hvx and
      on the Mac engine, not on KVM. What is left of it:
      - A fault inside a call comes 1 to 13 ms after its drawn delay, at the controller's next
        stop, so a window of one millisecond is reached only by chance.
      - One call per run gets a fault inside it, and the draw spreads those over all calls of
        all functions. A function of time or threads needs `--fn` and `--faults` to get enough.
      - Several vCPUs were not tried, and the thread pause names only the first thread that the
        function starts (`hydo-call#2`).
      - A `cf=` failure, or one whose input passes alone under every schedule tried, is not
        shrunk.
      - On hvx a VM's console keeps 64 KiB, so long answers past 32 KiB per boot are not read.
        A recovery boot with about 90 KiB of carried ids hung with `HVX_HC_PUT: No space left
        on device` (as open item 120).
      - The rs-snowflake candidate (an id smaller than the one before after a backward clock
        step) is not posted.
      - The timer's freeze of `P=workload/<thread>` can take a session of busybox's `timeout`
        watcher instead of the workload's, and fails on a thread that ended (open item 80). The
        reaction's freeze of M296 fixes both for itself only.
    - Rust only, natively. Go, `char`, maps and generic structures (httparse's `Header`) are not
      fuzzed; enumerations are since M307. Floating-point values are since M289, but a clause cannot name a NaN or an infinity, and the shrink of a
      floating-point value only halves it.
    - A `build` line's constructor must return the value: one that returns an `Option`
      (chrono's `NaiveDate::from_ymd_opt`) is not used, so its panicking twin and `input` lines
      stand in. A built value is read only through its `read` line, and `requires` reads only
      the constructor's arguments.
    - A `with Self` line names one type per line. Since M318 an associated type (`Self::Owned`,
      `Self::Output`) resolves when the crate's `impl` names it, or through `ToOwned`.
    - The language has one quantifier, `sorted(v)` (M307). "Every element is unique" or "every
      element keeps a rule" cannot be stated.
    - The reading is textual. Since M318 a name of two modules resolves by the function's
      module, its file's `use` lines, or a path, and since M326 through glob imports and
      re-exports. `--list` cannot tell a build failure in advance; since M326 the build's
      report names the contract line that caused it.
    - A list's shrink keeps a length that the bug needs: memchr's input kept 80 bytes. A panic
      inside code that a macro generates is still placed at the harness's line.
    - A third evaluation by a fresh user (M308, `docs/design/function-fuzzing-evaluation-3.md`)
      on six other crates reproduced 9 known upstream bugs and found none new. M318 fixed the
      first six items of its list and M326 the other two and the smaller frictions; open item
      163 has what is left of it.
    - A fourth evaluation by a fresh user (M327, `docs/design/function-fuzzing-evaluation-4.md`)
      on six other crates found no new candidate. It reproduced textwrap's `wrap_columns` panic
      (pull request 647), textwrap's `dedent` (pull request 654), and ordered-float's issue 143.
      Nothing was posted. M333 made the fixes it calls for; open item 163 has what is left.
    - Qdrant's `decompress_sequence` accepts a header of more than 64 bits per value. What
      `decode_untrusted_bytes` returns for such a blob in a release build was not checked, and
      nothing was posted.
    - The two candidates of M280 were not posted: num-integer's `i64::MIN.nth_root(1)` panics
      in a debug build, and byteorder's `ReadBytesExt::read_uint` panics for `nbytes` of 0 or
      more than 8 without a documented panic.
    - A second evaluation on six other crates (M288,
      `docs/design/function-fuzzing-evaluation-2.md`) found three candidates and two gaps in
      documentation, none posted. M289 fixed its first two problems and the smaller ones of
      `like` and of the inputs that a run shows. What is left of it:
      - A workspace member without a lock file cannot be built apart, so a failing copy's
        message cannot name the cause there.
      - A panic inside a macro-generated implementation is placed at the macro's call.
140. The SurrealDB example (M277). What is left:
    - The SurrealKV candidate is reported as surrealdb/surrealkv#536 (2026-11-17).
    - Since M400 `hydo explore --without clock` leaves clock steps out, `faults:` may name a
      build parameter, and `--known-findings` keeps a known finding from being re-run or shrunk.
      The example did not run again with them, and it still turns the changefeeds off for clock
      steps (`feeds=no`).
    - The explorer shrank every error of detected corruption. On hvx seed 3's shrink then wrote
      nothing for 25 minutes, and the exploration was stopped before its report. Since M339 such
      an error and its error kinds are shrunk only with `--shrink-detected-damage`; no hvx
      exploration of the example ran with it.
    - A failed check gives no service log when no service exited.
    - One node only: a cluster needs TiKV, which 4.0 moved to its own repository. `upgrade/` ran
      on hvx only. Of its power cuts inside the 4.0.1 open, which ones hit the conversion itself
      and which the data migrations after it was not separated.
141. The Dragonfly example (M278). What is left:
    - The snapshot candidate is reported as dragonflydb/dragonfly#8826 (2026-11-17). It was not
      reproduced with a real clock step outside hydo; `native/` shows the choice by modification
      time with `touch`.
    - A restarted service's earlier log (`<svc>.log.old`) is not copied into the run directory.
    - `guest.cpu` cannot be a parameter: `{{cpu}}` passes `hydo build --check`, and the
      explorer's corpus test refuses it. The example is for x86_64 only.
    - The takeover search used a copy of the manifest with `faults: [kill, pause, network,
      oneway]`. Since M400 `hydo explore --without cut,clock,disk` draws the same schedules; it
      did not run on the example.
    - The experimental AOF (`--aof`), cluster mode, and `REPLTAKEOVER` together with clock
      steps or power cuts did not run. The Mac engine and KVM did not run the example.
    - The example is not in `hydo/onboard/recorded.json`.
142. The Redpanda example (M279). What is left:
    - Findings 3 and 4 are reported upstream as redpanda-data/community#395 and #396
      (2026-11-17; the redpanda-data/redpanda repository is archived, and its issues moved
      there). A Redpanda engineer confirmed both on 2026-11-18: #395 is fixed for v26.3.1, and
      a fix of #396 is in progress. Findings 1 and 2 are not reported.
    - Finding 4 (a produce answer with an earlier transaction's offset) ran on KVM only, from
      the one-off workflow of the branch `tmp-redpanda-kvm`. hvx did not run its schedule, and it
      is no saved regression. The example's client writes one record per partition in a
      transaction, so it shows the wrong offset but not the lost record of `native/stale-offset.sh`.
    - Finding 3's cause is found and reproduces under Docker. Why the hvx runs without faults
      pass was not traced; the kill moves the partitions' leaders apart.
    - The hanging transaction came from two blind schedules, each reproducing only on the image
      it was found on (`hydo explore --schedule`, `repro --transcript`). A directed schedule that
      fails the coordinator between `begin_tx` and `add_partitions` is not built, so it has no
      saved regression.
    - Since M339 the explorer shrinks a node that does not start again and a workload that does
      not end (`TIMEOUT workload`) by the error's signature. No Redpanda exploration ran with it.
      hvx's `TIMEOUT workload` is the engine's wall limit (`HVX_EXPLORE_WALL_SECS`, 900 s), not
      `workload.timeout`, so each candidate that keeps the error runs the whole limit (M341).
      `--no-shrink` turns it off. Other errors, such as a drain's own error line, are not shrunk.
      The error shrinks ran on the scripted engine, the Mac engine, hvx and KVM (M341). KVM's
      `exit budget exhausted` has zero fingerprints too, and its shrinks gave hvx's schedules.
    - A run of `hydo run` from a fresh boot and the explorer's run of the same schedule differ, so
      an explorer failure is replayed with `hydo explore --schedule` or `hydo repro --transcript`.
    - `G=` chooses the damaged file and its place from the seed and the run's files; a byte or a
      batch cannot be named.
    - The `final:` read-back's output stays in the guest; the client writes its reason to the
      console.
    - `hydo rules scan --kind clock` found no place in Redpanda's C++, although the transaction
      coordinator times expiries with Seastar's `lowres_system_clock` (the wall clock).
    - Throughput: one 4,608 MiB worker, 4 to 20 schedules an hour. The blind explorations ran
      37 schedules, fewer than the 60 to 100 planned.
    - The example's topic keeps the default `retention.ms` of 7 days, so a forward clock step
      of a year deletes records before the drain and breaks `fan-out` (seed 25). Creating the
      topic with `retention.ms=-1` would keep the check strict.
    - The Mac engine did not run the example; the Mac had too little free disk. KVM ran it only
      in the one-off workflow of finding 4.
133. What Milestone 269 left.
    - A `test.regressions` entry written in hydo.yaml is part of the manifest, which the image
      carries as `/etc/hydo/hydo.yaml`, so it still changes the image's bytes. Only the folder
      `regressions/` is out of the image. Moving inline entries out needs a manifest that the
      image carries without them.
    - `hydo ci`'s image input key still covers the folder `regressions/`, because the cached
      image's folder holds `<image>.regressions.json`. An edited regression therefore builds the
      image again, with the same bytes.
    - An image copied without its `<image>.regressions.json` has no saved regressions, and
      `hydo repro --regressions` says so. The Saleor gift card regression can take an `# expect:
      fp=` line after the re-recording pass.
144. The cgroup2 mount at boot (M283). What is left:
    - KVM ran the probe once (run 44066203730, four Intel hosts). Every check passed except two
      that expected the Mac's exact sleep length. The fixed workflow
      `.github/workflows/tmp-cgroup2-kvm.yml` (branch `tmp-cgroup2-kvm`) also runs the epoch-3
      pause under 0.3.4. Its run is still to come, and no AMD host ran the probe yet.
    - An image service's root of an image built before epoch 5 gets `/sys` by a bind that is not
      recursive, so its programs read the `0::/` line but find no files under `/sys/fs/cgroup`.
      From epoch 5 the bind is recursive (M338). It ran on the Mac engine and, since M341, on hvx
      and KVM (`redis-oci/hydo-sys.yaml`; KVM on Xeon 6975P-C hosts only).
    - hydo sets no limits. Every process is in the root cgroup, so a program that sizes itself
      from `memory.max` or `cpu.max` uses the whole guest. Limits per service, as Compose's
      `mem_limit` and `cpus` give a container, are not built.
    - The Mac engine and KVM did not run the example; the Mac had too little free disk.
145. Web apps on the Mac engine (M284). What is left:
    - While the helper VM runs, a build needs free disk of about three times the root: 7 GB
      for Memos. Each image of `browser:` takes about 3.4 GB. Each example fetches its own copy
      of the 1 GB Playwright archive into its `browser/`.
    - Since M290 and M294 an epoch-4 image's fingerprint hashes the disk and RAM by trees of
      4 KiB hashes. web-shop's run takes 5.7 to 5.9 s in the engine instead of 42 to 55 s.
      The RAM part takes about 43 ms of the 4 GiB, on half of the cores. The Mac engine hashes
      every page at each fingerprint, because `Hypervisor.framework` has no dirty-page log (M294).
      An image built before epoch 4 keeps the byte-wise hash of its disk. That takes 12 to 13 s
      per fingerprint for a disk of 3.4 GB, and about 1 s for the RAM.
    - A Linux host cannot build such an arm64 image, because the helper VM needs the Mac
      engine. No path with `mke2fs -d` was built.
    - A disk fault can now hit a read of the root, as on the x86_64 engines. No exploration
      with disk faults ran against a frontend on the Mac, and Vikunja did not run there.
    - A seed's walk differs between engines. Seeds 8 and 12 of web-shop's walk failed on hvx and
      passed on the Mac, whose pages answer at other moments of the guest's clock.
    - The Mac engine ran no `screens: compare` run, and its screenshots were not compared with
      those of hvx or KVM.
    - The Mac engine did not run M334's filmstrip, its copy at a power cut, or the read-back
      check.
146. Value history (M285, M291, `docs/design/value-history.md`). What is left:
    - KVM: the engine makes the reads, but no KVM run was made. Blnk's plan needs 3 entry
      breakpoints and 1 for returns, and KVM has 3 debug registers.
    - hvx has no breakpoints; the side module of `docs/design/contracts.md` is designed only.
    - A function the compiler inlined everywhere has no address to stop at. Blnk's
      `restoreTransactionFlagsFromMetadata` was recorded through its callee instead.
    - A Go map of more than 8 entries is shown as unreadable; a map lookup by hash needs the
      runtime's seed. A struct as a map's value, and an interface's value of a type outside the
      11 read types, are not shown.
    - A call through a function value or an interface method names its return address only.
    - Since M291 a `// hydo: keep` line judges a value along each key's history, and a broken
      one is a `values` finding. A property compares one value with an earlier value of the
      same value's name. A property over two names (the limit with its metadata entry), a
      comparison with a constant, and an order of calls are not built. The property table
      of `result.json` does not list the `keep` lines, and `hydo rules check` does not run
      them. No run with a power cut judged `across boots`, which is tested on synthetic
      records only. An exploration's plain problem text (`hydo report <explore dir>`) does not
      quote the broken key's history; its `report.md` does.
    - The view's step comes from the transcript's `workload steps a..z` notes, so a run
      without faults reads `workload steps 0..29` for every stop.
    - A run with a power cut was not recorded; the boot number of the records is tested on
      synthetic records only.
147. The TiKV example (M287). What is left:
    - Finding 1 (crashed transactions' locks after a backward clock step) is the known and accepted
      pingcap/tidb#44822, so it is not reported. Since M375 a move of PD's leadership away from a
      member whose own clock runs 5 minutes ahead reaches it too (`skew/`). Pessimistic locks and
      async commit's locks under the step were not tried.
    - Seed 4 of the first exploration also timed out the readers of the locked accounts. The
      directed runs blocked writers only, and why that run's reads could not pass the lock was
      not traced.
    - One explorer worker of a 7,680 MiB guest uses about 19 GB of the host. So the explorations
      ran on one worker. A `hydo run` beside the explorer ends with `the engine exited` and no
      reason.
    - After a kill of a group, hydo restarts its members one at a time, each after the one
      before is ready. So a member whose readiness needs a quorum never becomes ready. Since M374
      `restart: together` on the group starts them all first; the example did not run with it.
      In the example, PD's members count as ready at once. So a PD member that dies in the recovery
      boot is not named, and the verdict names the store that cannot reach PD (finding 2).
    - Finding 2 (tikv/pd#11596) is known and fixed on PD's master only. A power cut shortly
      after any start of PD reaches it, so explorations with power cuts meet it often until a
      release has the fix.
    - TiKV's address lock in `/tmp` was found by the other stores. M331 traced it: every image
      service had the guest's own `/tmp`, with `root.share_images` and without it. From the
      fingerprint epoch 5 each image service has its own, and `hydo compose` writes
      `share_images: true` again. The example was not run again at epoch 5: its stores still
      listen on their own addresses, which needs no change.
    - TiKV's gRPC client did not reach PD by service name in the guest; the cause was not
      traced. The example names PD and the stores by address.
    - `hydo rules scan --kind clock` does not see a timestamp compared with a time to live
      (`lock.ts.physical() + lock.ttl`). Since M324 the test it ranked fifth is left out; the
      cloud-credential code stays first, because `tikv-server` links it.
    - TiKV logged `monotonic time jumped back, 52.048 -> 45.589` once on tikv1 in seed 4's run
      (the receive delay of a Raft message); whether the guest's clocks or TiKV's comparison
      caused it was not traced.
    - hydo kills services, not the workload at a point of its code, so the client crashes inside
      its commit by itself (`anytime_crash`, with client-go's test helpers).
    - The Mac engine and KVM did not run the example. The TiKV image is 806 MiB compressed, and
      each store holds about 2 GB at its start.
148. The Meilisearch example (M295). What is left:
    - Its three candidates are not reported upstream.
    - A kill reaction (`A=<event>+<ms>:kill-<svc>`) reaches the service through the guest
      agent, and kills at 18 delays never stopped Meilisearch between the swap's two commits.
      Since M305 `kill-now-meilisearch` does, at 13 and 14 ms after a swap's `202`.
    - A run's verdict line names its first broken check only. Every power cut within 30 s of a
      dump breaks `final_dumps`, and finding 1's schedule shows the swap only in `hydo report
      --details`. The example's build parameter `dumps=no` keeps finding 3 out of explorations.
    - The moment of a cut after an event moves with the image's bytes. A change of the client
      moved finding 1 from 2 ms to 40 ms after its event, and on M345's image built at epoch 5
      the saved `+14` passed. Since M345 `hydo explore --reactive-at meili.swap_acked@20` finds
      the window without its delay (`kill-meilisearch` at 9 and 10 ms, `kill-now-meilisearch` at
      11 and 12 ms there). On M346's image `+14` fails again, twice with one fingerprint, and
      `+12` passes (M348), so the saved regression stays.
    - Released 0.3.4 (epoch 3) cuts at other moments and misses finding 1 with `+2` and `+40`.
    - The shared Mac VM lock: the onboarding waited about 1 hour 40 minutes for it.
    - The example ran on the Mac engine and, since M305, on hvx with reactions; no `cf=` run, and
      KVM did not run it.
149. Differential testing (M298, `docs/design/differential.md`). What is left:
    - It ran on the Mac engine only. hvx and KVM did not run it.
    - The outcomes come from the controller's reads of `$HYDO_OUTCOMES`. A run that ends in an
      error before the read has none, so its side shows no outcome lines.
    - A reboot's conversations (`guest.reboot`) are not read; only the run and the recovery boot.
    - A workload that chooses its next operation from the order of earlier answers chooses
      otherwise on another version (Formance's reverts). No rule can blank that; the workload
      needs to choose by a seed alone.
    - A timing change differs under network faults (Redis `hz`). There is no option that draws
      schedules without the fault kinds that only move timing.
    - The SDK assertion records of the workload (`HYDO-ASSERT` without a check's output) are not
      compared. Formance's `ledgerc.retry_acked`, only in v2.4.0, showed only in the console.
    - `hydo/compare.yaml` has no JSON schema, and `hydo ci` does not call the command.
    - A shrink keeps the first difference's stream, not its record, and runs each candidate on
      both versions one at a time.
150. Settings explored with `hydo explore --configs` (M299). What is left:
    - It ran on the Mac engine only, with two settings of one value list each. hvx and KVM, a
      manifest with several settings, and the `pairs` mode on a real project did not run; the
      pairwise set is tested on value counts only.
    - The explorer names a failure's class by its `knobs:` tokens and disk faults. So a loss
      under a relaxed build setting has the class `durable-defaults` after a power cut. Since
      M328 such a loss without a power cut has a class of its fault families (`process`,
      `network+clock`). The table's label says whether a `tradeoff:` note explains it.
    - The label is by values, not by cause: any failure found only with values that have a
      note is labeled the documented trade-off, also a crash with another cause.
    - The combinations run one after another, each with its own worker pool, and each image
      stays in the image cache, which nothing prunes (as open item 47). The NATS images are
      1.1 GB each.
    - A setting that the system changes at run time stays a `knobs:` entry (`R=`); such an
      entry and a build setting of one parameter are not merged.
    - `hydo ci run` does not run the combinations, and `hydo versions` cannot replay a finding
      on a configuration.
151. What the fixes of the 0.4.0 trial left (M301, `docs/design/0.4.0-user-trial.md`). What is
    left:
    - A recording replay has timing of its own. A failure that depends on the walk's timing can
      pass in it, and then no video shows the failure. The page says so. Since M334 the failing
      run's own filmstrip and traces show it; a video with the run's own timing is not built.
    - The images of `browser:` built after M301 have new bytes (`hook.cjs` and `check.mjs`). The
      fingerprints in the RESULTS.md pages of web-shop, Memos, and Vikunja hold only for the
      images built before. None of them is in `hydo/onboard/recorded.json`.
    - `ci-run.json`'s `started` ran in one `hydo ci run` on this Mac; nothing ran on GitHub
      (open item 67).
    - `HYDO_RELEASE_DIR` ran on the Mac with a release tree made by hand from 0.3.4's tree and
      this tree's programs, not with one that `build-release.sh` made.
    - The help of `hydo diff`, `hydo explain` and `hydo inspect` still names files under
      `docs/design/`, which a release does not ship.
    - These frictions of the trial stay:
      - `hydo ci --help` names no `hvm` engine, and the CI report's replay command has no
        `--image`.
      - The Blnk example's `RESULTS.md` fingerprints differ from a tree build's, and `hydo
        inspect values` prints `1 keys`.
      - `hydo fuzz` has no property of a function alone, and it prints an empty `fuzz.checks:`.
      - `hydo guide strategies` does not say which engine each technique needs, or how to
        choose a step for a new system.
152. The example `restate` (M303). What is left:
    - Its candidate is not reported upstream.
    - An invocation that waits in an inbox at a step back without a restart was not tested. An
      example is one queued behind a virtual object's lock. The runs without a restart passed.
    - A check's output is kept up to a size, and the verdict line is then the last line kept. A
      long output gave the verdict `VIOLATION [jobs] j25: sys_`. The violations were left out of
      `result.json`, so the example prints its long lines first.
    - One `K=` per schedule: a kill of the deployment and a kill of the server at other steps
      cannot be one schedule.
    - Since M382 the clock audit follows `restate_clock::WallClock` and its cached
      `RECENT_UNIX_TIMESTAMP_US`, and it names the scheduler's `run_at` check
      (`vqueue_state.rs:357`) at rank 10 of 17 functions. Its first places are other timers, so a
      user reaches the finding's only past them.
    - A kill or a stop reaction did not hold a plain send in flight across a restart, because a
      round's commands run in milliseconds; the explorer's pause of the deployment did.
    - Exploration B (swarm) was stopped before its shrink, and the KVM engine did not run the
      example.

153. Explorations on many KVM runners (M304, tentative number). What is left:
    - `ci/remote-explore.sh` ran once from `main` (2026-11-18): the Redis example's seeds 1-40
      in 8 parts gave 8 failures in 3 problems, as one runner does. Since M310 the script
      writes the report's commands again where the folder is downloaded, with the `hydo` on
      `PATH`; without one they keep the runner's paths.
    - Each part shrinks its own failures, so a key that several parts find is shrunk in each of
      them and only the earliest shrink is kept. The same holds for the shrinks of new error
      kinds. In Redpanda's part of seeds 27 and 28 such shrinks took most of its 9,469 s. Since
      M405 parts explored with `--shrink-later` leave each problem to one shrink after the merge,
      and `explore.yml` does so by default (open item 208).
    - Each part makes `hydo explore`'s diagnosis replays of its own first four problems, so a
      problem of the merged list can lack its replay.
    - The parts must be one engine: an hvx part and a Mac part do not merge. A failure found on
      an Intel runner replays with its fingerprint only on Intel, and the same for AMD.
    - The build job compiles hydo without a cache (about 6 minutes), and each shard downloads
      the image (Redpanda's is 3 GB). It uses the guest files of the newest release in
      `hydo/dist/releases.txt`, so a commit that needs newer guest kernels stops at their check.
    - A part's property table keeps at most 256 properties (`MAX_PROPS`); the merge applies no
      such limit.
    - On Dragonfly the first runs' fingerprints of the Xeon Platinum 8573C differed from the Xeon
      6975P-C's, at the fingerprint epoch 4 (0 of 6 seeds equal). Open item 102's proof did not
      cover that model. The cause was not looked for.
    - The workflow passes the example's `known-errors.yaml` to the parts since M310; no run on
      GitHub used it yet.
154. The kill at the moment of a console event (M305 and M309, tentative numbers). What is left:
    - The relay sees only the records of a process that opens the console after the reaction
      is armed. A record written through a file descriptor opened before reaches the host but
      not the relay, and the reaction does not fire. An SDK in a service started at boot writes
      so. A service in a mount namespace of its own does not see the bind mount either.
    - With several vCPUs the service's threads on other CPUs run until the kill's interrupt
      reaches them. No run used several vCPUs.
    - One `kill-now-` reaction per schedule, because one relay sits over the console.
    - The delay is in whole milliseconds. Meilisearch's swap window on the Mac engine is 2 ms
      wide on that grid; a window narrower than 1 ms can fall between two delays.
    - Since M309 `--kill-now` takes half of the fault reactions for a kill of any service and
      leaves out that service's `K=` and `P=`. So such a schedule never also kills or pauses
      that service by a step. A take is not tried with `cf=`. The blind exploration ran on the
      Mac engine only, with the process strategy.
    - KVM did not run it. The mechanism is the same controller code as on the Mac and hvx, with
      no engine change.
    - Since M355 a reaction that never fired is named in its run's warnings with how many
      records of its event the host saw after it was armed. So a `kill-now-` reaction whose
      record went past the relay (a descriptor opened before it) shows a count of one or more.
155. Error paths (M306, tentative number; `docs/design/error-paths.md`). What is left:
    - Only the Mac engine watches them. KVM's root is on a disk, so a program's pages reach guest
      RAM only when the guest reads them; the engine would search at system calls and write
      `INT3`. hvx needs the contracts' side module. hvx and KVM runs say that nothing was watched.
    - The search finds a program by the pages of its file in the guest's page cache. A program
      that reads its own file while it runs reads the breakpoint instructions; no example does.
    - In an optimized build, a Rust `?` whose error needs no conversion has no instruction of its
      own, and is no place. A `return Err` that shares its code with another return counts among
      the places without code. Rust ran only in the compiler's test, not in a VM.
    - A function named for a recovery that runs at every start (Blnk's `recoverPanic` and
      `logrusRecovery`) runs in every run that restarts the program, without an error.
    - The runs record from the workload's start, so the services' start-up is not watched.
    - `hydo explore --merge` adds up the parts' error paths since M310. It was tested on records
      only, because no sharded run watches them: only the Mac engine does. The CI page does not
      show them. A declaration that a place must run in an exploration, which fails it, is not
      built.
157. The ClickHouse example (M311, tentative number). What is left:
    - Finding 1 is known (#53143, open). A comment with its power-cut trigger was not posted.
    - The hvx engine takes at most 4 GiB of root and data disk together (`HVX_DISK_MAX`).
      ClickHouse's two programs are 1.4 GB. So the services of each image share one tree, and the
      data disk has 1,024 MiB; a third replica or a larger data set does not fit.
    - After a kill of a group, hydo restarts its members one at a time, each after the one before
      is ready (as open item 147). A Keeper opens its client port only with a quorum, so the
      Keepers count as ready at once, and a Keeper that does not start is not named. Since M374
      `restart: together` on the group starts them all first; the example did not run with it.
    - `hydo compose` kept the images' `entrypoint.sh`, which changes owners in the read-only root. The
      import does not propose `guest.cpu: v3`, without which the programs stop with SIGILL.
    - The four schedules that ended `TIMEOUT workload` after 900 s were the guest's clock, not
      the agent (M319). With `guest.exact_tick` seed 20 ends with a verdict and seed 33 passes.
      Seeds 27 and 40 did not run again (open item 164).
    - The busy `KeeperHandler` threads of those runs are a ClickHouse candidate (M325): a handler
      polls the socket of a closed session until the session timeout. It is not reported
      upstream, and nothing was posted. It was not reproduced outside hydo, because the cause is
      plain in the code. Seeds 27, 33 and 40 were not checked for the same loop.
    - `hydo explore --configs` with `--no-shrink` or `--schedule` lists no class of failure and
      says that no combination failed, although 6 of 24 and 2 of 3 runs failed. An exploration's
      failures are recorded only when they are shrunk.
    - A workload command's output stays in the guest (`/tmp/hydo/compose/log.<n>`). Since M348 a
      command that fails leaves its last 20 lines in `one.log`, and the diagnosis replay writes
      its output to `logs/command.<id>.log`. The example's client still copies its errors to the
      console.
    - Two of the onboarding's VMs of 4 GiB beside other sessions made the host's out-of-memory
      killer end one of its runs; its scripts then held one lock for every VM.
    - Only hvx ran it: not the Mac engine (the images have arm64 builds) and not KVM. No `cf=`
      run, no third replica, and no Distributed table, materialized view, or lightweight update.
    - The variant `single/` (M357) runs one server. It shows a new candidate after a power cut.
      A modification of a column that a later change dropped fails for good there. Every later
      mutation of the part then waits. It ran on hvx only, with hydo 0.5.0.

158. The example `victoriametrics` (M312, tentative number). What is left:
    - The three candidates are not reported upstream. Each cause is plain in the code, so no
      native run was made.
    - hvx's console holds 64 KiB, so the client names a sample by its write and number and
      writes 6 samples per write. Nothing warns while a run's history records are cut off.
    - The explorer shrank every error of detected corruption; the second exploration left `G=`
      out through `explore-nocorrupt.yaml`. Since M339 it shrinks them only with
      `--shrink-detected-damage`. The swarm exploration ran without shrinks. Since M400
      `--without corrupt` on `hydo.yaml` gives the copy's exploration file for file on the
      scripted engine, so the copy can go when the corpus golden is recorded again.
    - The last `T=` of a schedule wins (open item 65), so no schedule steps the clock back and
      forward again. That the deleted month stays deleted is read from the code and the files.
    - Since M382 the clock audit names all three places among 73 functions. The flush
      deadline is at rank 2, the cached clock's deadline check at rank 24, and the retention
      watcher at rank 32. The watcher ranks low because its limit, a retention of months, has
      no value in the code.
    - Only hvx ran the example; the Mac engine and KVM did not. vmagent, several vminsert or
      vmselect nodes, three vmstorage nodes (the documentation's `2*N-1`), and the rollup cache
      of `query_range` were not tested.
159. The Iggy example (M314, tentative number). What is left:
    - The example runs one server. Iggy also replicates partitions over a cluster with its own
      consensus, and no cluster of three nodes ran under the cluster faults of `groups:`.
    - The example ran on hvx only. The Mac engine and KVM did not run it.
    - The expiry check needs the wall clock at the moment of each deletion, which no check can
      read. The client records the clock's offset from the uptime at every send and probe, and
      the check takes the latest clock that a command saw. A step forward that no command saw
      before a deletion would make a deletion on time look early; the check allows 2 s for it.
    - The expiry probe cannot tell a lost message of the expiring topic from one deleted early.
      With `replicated` it reports the loss as an early deletion.
    - Timestamp polls after a backward clock step were not tested: a partition's message
      timestamps then go down.
    - The client is on the Go SDK: the Rust SDK needs Rust 1.95, and the bare-metal machine has
      an older Rust.
    - The swarm exploration ran 24 of its 40 schedules: the host's out-of-memory killer ended one
      of its engines on the shared machine. Seeds 105-120 did not run.
160. Faults of the disk's blocks (M313, tentative number; `docs/design/block-faults.md`). What is
    left:
    - KVM ran the example's 14 schedules twice in a one-off workflow (run 44380177675). Each gave
      the Mac's verdict and one fingerprint on an AMD EPYC 7763 and two Xeon 6975P-C hosts, and
      the two Intel hosts agree. No test of CI runs the faults on a real KVM host.
    - hvx refuses them: its disk is in the kernel module. The design page lists what the module
      would need, first on a side module.
    - The added disks (`guest.disks`) have none of them, and `G=...:bad|rot` maps only ext4 files
      with extents on the data disk `/dev/vda`.
    - `mis=` and `hang=` count every request of the disk, the journal's and other services' too,
      so a project finds its `<k>` in a run's `one.block-faults.txt`. The explorer draws `<k>`
      from 1 to 200, and the example's workload makes about 24 requests, so most drawn `hang=`
      and `mis=` tokens of a short workload do nothing.
    - The explorer draws no raw `lse=`, and draws `G=...:bad|rot` only when `--storage-faults`
      drew no `G=`. A torn write needs a schedule that already has `disk=cut` and a power cut.
    - On Redis, `hang=30+1000` made Redis stop after a failed flush, and its restart stopped at
      `FATAL AOF MANIFEST FILE ERROR`; the file system's state after the failed flush was not
      traced.
    - The engine's notes of what a fault did are in a file of the run directory only; `hydo
      report` and its page do not show them.
161. `hydo update` (M315, tentative number). What is left:
    - It ships with 0.4.1. Versions 0.4.0 and older lack it, so their
      users upgrade once by hand, as the section "Upgrading" of `docs/INSTALL.md` and the skill's
      `references/install.md` say.
    - The install kinds ran only against the fake release, brew, cargo and claude programs of
      `tests/update.rs`. No real `brew upgrade`, `cargo install`, `install.sh` or `claude plugin
      update` ran through it, and nothing ran on Linux. The real `--check` ran on this Mac
      against GitHub's release list and Claude Code's real configuration folders.
    - On Linux it reinstalls the module when `hvx` is loaded, and passes `--udev` with the
      rule's group but not a side module's `--udev-name`. A module that is installed but not
      loaded counts as no module.
    - A copy made before the registry is found only in the known folders until `hydo skill
      update` runs in its project. A project install of the plugin whose project folder is gone
      is reported and skipped.
    - Homebrew installs the formula's version only, so `--version V` with Homebrew is refused
      unless V is the formula's version.
    - GitHub's rate limit (M322). The line at the limit, the exit status 4, the token, and the
      kept answer ran against the fake release server only. GitHub's limit was not reached in
      the real check. GitHub's secondary limit (a 403 with `retry-after` and requests left) is
      reported as a plain HTTP 403. A command does not fall back to an older kept answer at the
      limit. The skill's `references/install.md` does not name the exit status 4.
    - The skill in hydo's release (M332). No published release carries the skill's archive yet;
      0.5.0 is the first. Until the `skill-v` releases are deleted, hydo 0.4.1 compares the
      plugin's 0.4.1 on `main` with `skill-v2.4.0` and offers a Claude Code plugin update that
      changes nothing. That `claude plugin update` installs 0.5.0 over 2.4.0, a lower version,
      rests on Claude Code's documentation only; no run tried it.
162. The fixes of a user's onboarding with 0.4.0 (M316, M317, tentative numbers). What is left:
    - The missing `/dev/shm` of the user's recovery boot has its cause since M317. An image
      service's launcher and its `hydo-oci` helpers bound the system folders outside the lock of
      its `mounts:`. So a readiness check could bind `/dev` again over the tmpfs, and the user's
      `/proc/self/mountinfo` shows that order. On hvx a project of seven PostgreSQL image
      services gave second binds of `/tmp` and `/data` in first and recovery boots before the
      fix, and none after it. No run here gave the user's exact case, a second `/dev` over the
      tmpfs; a test forces that order. The fix is in images built at the fingerprint epoch 5
      (0.5.0), so an image built by 0.4.x keeps the race until it is built again. The user's own
      project did not run with the fix.
    - The diagnosis's environment rule reads the last log lines only. A service whose log names
      both a permission error and a damaged file keeps the claim of lost data, and a service
      that logs nothing gets no sentence.
    - The s3 proxy's empty objects had their cause in M329: the proxy dropped the service's
      `Content-Length`, so rclone read a size of 0 after each upload and deleted the object. The
      fix reaches the guest with the next re-pin of `hydo-world` (open item 116). An image
      service sees the emulators' names only when it mounts the manifest's `/etc/hosts`, as
      `hydo compose`'s services do.
    - No x86_64 image with a FIFO was built; the debugfs commands ran in a Linux container only.
    - `hydo compose`'s `guest.ram_mib: 1024` was too small for the PostgreSQL image on the Mac:
      the initramfs did not fit (`Initramfs unpacking failed: write error`), and the run failed
      later with an unrelated message. Since M328 the boot ends at that line with its own ERROR,
      which names the sizes and `guest.ram_mib`. Since M338 `hydo build` and `--check` warn and
      name 1,280 MiB, and an image's hard links stay links in an epoch-5 root. PostgreSQL's root
      still needs more than 1,024 MiB: 467 MiB beside a 142 MiB archive.
163. What the fixes of the third `hydo fuzz` evaluation left (M318 and M326, tentative numbers;
    `docs/design/function-fuzzing-evaluation-3.md`, "After Milestone 326"). What is left:
    - The cause of a test module's compile error is found by the text around the error's
      place. A `with` line is named only for an error at the call. An error that no contract
      line explains is named as hydo's own, with the output to report. The test module's text
      is formatted only when `rustfmt` is beside cargo or on PATH.
    - The language has no named predicates, so half's NaN test is still written out in each
      clause, now shorter with the bit operators. On an integer whose type hydo does not know
      (`!5`), `!` stays the negation.
    - Two lists of one length are generated only for a `len(a) == len(b)` conjunct of
      `requires`, and only for lists, not for strings.
    - A pattern names a tuple variant's fields by position only, not as `Name { 0: _ }`.
    - A name of a module selects its functions only when no function has that name; else
      `--fn <name>::` does.
    - A `&'static mut` parameter is read after the call through its raw pointer while a result
      may still hold the reference; no run showed a wrong value. In a crate that forbids
      `unsafe_code` such a function is refused.
    - The resolution follows `use` lines a few steps as text, without checking that a
      re-export is `pub`; the `use` lines of an inline module count as its file's.
    - A generated closure of a generic `impl` block's type parameter, one with a reference
      result, and a `FnMut` with state are not generated. A closure whose result hydo cannot
      generate is refused.
    - An associated type that neither the crate's `impl` blocks nor `ToOwned` names, such as an
      `Iterator`'s `Item` from the standard library, stays unread; the report names it.
    - percent-encoding still needs a helper of its own to build an `AsciiSet` from bytes; the
      refusal now names the helper, and with none it says to add one.
    - The proofs used contracts written again from the evaluation page by the one who fixed the
      tool, on the crates.io archives. The fourth evaluation (M327) was that fresh run.
    - What M333 left of the fourth evaluation (M327, the evaluation page, "After Milestone
      333"):
      - A constructor without arguments and builder methods (base64's
        `GeneralPurposeConfig::new().with_encode_padding(pad)`) is no line that hydo generates,
        so a contract that reads such an option needs a helper in the test module.
      - An `input` line holds for its own contract only. A constructor that refuses random
        arguments (base64's `Alphabet::new`) needs the line in each contract, else 1,000 of
        1,000 inputs are thrown away.
      - A `build` or `read` line holds for the type's last name, so two types of one name in two
        modules share one line.
      - An associated type resolves through the crate's `impl` blocks, or as the `Item` of a
        list or an array; others, such as `Iterator::Item` of a type of the standard library,
        stay unread.
      - A structure with a lifetime parameter or a reference field is read, not generated; a
        generic structure with a private field needs a `build` line.
      - A variant behind `#[cfg(...)]` is left out whatever the features are.
      - The two special floats come from the parameters and their fields, not from a list's
        elements. An index is put inside its list only for `<`, `<=`, `>` and `>=` with `len()`
        in `requires`.
      - `--features` does not reach `hydo fuzz --vm`.

164. The guest's clock on hvx (M319 and M323, tentative numbers; `docs/design/guest-clock.md`).
    Since M323 an x86_64 image built at epoch 5 keeps time with its TSC. What is left:
    - An image built before epoch 5 keeps the gap of 152 ns a tick. A busy guest there still
      runs its clock slowly after some minutes of uptime. Rebuilding the image at epoch 5 fixes
      it; the 0.5.0 release's pass rebuilt the examples.
    - The KVM engine's guest kernel was checked by its source only: its clocksource and its timer
      read one exit clock in nanoseconds. No KVM run measured a long busy run. The Mac engine's
      probe showed no gap.
    - The TSC clock ran on the probe, the stack of the pinned reproducers, ClickHouse seed 20,
      and an epoch-5 Redis image with `T=`, `tj=`, `xt=`, `pp=` and two vCPUs. It ran on every hvx
      example of the list in the 0.5.0 release's pass, where 7 verdicts changed, each decided.
      Only the quickstart's exploration ran with it.
    - A clock read still costs the guest 2 µs, and every counted exit 1 µs. A program that reads
      the clock in a tight loop sees its time run 2 µs per read.
    - Seeds 27 and 40 of the ClickHouse explorations did not run with either clock. Seed 33 ran
      once with `clocksource=jiffies` and passed, but not without it on the same image.
    - A run whose guest clock falls far behind the virtual TSC still ends only at the engine's
      wall limit, as `TIMEOUT workload`. Neither the verdict nor the diagnosis says that the
      guest's clock fell behind.
    - The controller's `run` commands of `tc` and the agent's own `qlen` (which runs `tc` and
      waits for it) carry no deadline of their own. No run showed one of them blocking: in M319
      the agent answered every command.

165. Images in private registries (M320, tentative number). What is left:
    - No real private registry ran. The proof used a registry in the test process (the token
      flow and basic authentication) and Docker's `registry:2` with htpasswd (basic only). The
      user's registry, behind a credential helper, is still to try.
    - `registry:2` with a token service was not run; the token flow and the identity token's
      refresh ran against the test's own token service only.
    - Plain HTTP goes only to a registry on the loopback. A registry that Docker's
      `insecure-registries` names, or one with a private certificate authority, is refused.
    - A credential helper's own messages are not shown, as they may hold a secret. A helper that
      fails is named with its exit status only.
    - `--from-docker` applies to every image whose registry fails, not to chosen registries.
      `hydo k8s` and `hydo onboard` do not take it; the user runs `hydo compose` with it.
    - A pin made on a Mac has arm64 only. fetch-images.sh on Linux saves amd64 from that
      machine's Docker, which needs the image pulled there for linux/amd64.
    - `docker save` without `--platform` (Docker before 28) is tried after an `unknown flag`
      error, but no run used such a Docker.
    - `hydo build` compares no image file with the lock file, for any image. A changed file is
      caught by `hydo compose` and fetch-images.sh only.
166. The three gaps of a user's onboarding with 0.4.0 (M324, tentative number). What is left:
    - Since M338 the estimate on the Mac counts the whole root and its compressed archive, and
      the build measures the staged root. The estimate takes 8 % for the files' whole pages and
      fixed sizes for hydo's own files (12 MiB, 5 MiB compressed), measured on two images. The
      x86_64 disk check still counts the image layers only.
    - `hydo compose` keys an image by its manifest digest, so two manifests of one config (one
      image pushed twice) are not proposed for sharing; hydo-build would share them.
    - `hydo compose` writes `root.share_images: true` on since M331. A manifest that it wrote
      from M324 to M331 keeps the line commented out until the user turns it on.
    - `hydo inspect diagnose <explore dir> --run` ran only through the scripted engine, and the
      exploration's own transcripts in the test were the Redis run's, copied in. No real
      exploration of an agent image was diagnosed. `--evidence` needs the run directory.
    - The web page of an exploration does not show the run directory's command.
    - The clock audit maps Cargo binaries and Go main packages only. Valkey's C, and Java,
      Python and JavaScript projects, are ranked by their words alone. A Go program is named
      after its folder, so Temporal's `temporal-server` (built from `cmd/server`) was found by
      the image's name `server` only. Cargo features, optional and target-only dependencies
      count as dependencies.
    - A place that several services run (TiKV's three stores) keeps `<service>`, with a line
      that names them. `<replica>` and `<database>` keep their roles' rules.
    - The test code of JavaScript is found by `describe(`, `it(` and `test(` at a line's start,
      so a product function named `test` called there is left out too.
167. Shared beginnings of runs (M337, research, tentative number;
    `hydo/explore/RESEARCH-shared-prefix.md`). Since M339 a repeated schedule takes the earlier
    result, and the explorer writes `dseed=0` where the seed decides nothing. What is left:
    - The answers ran on the scripted engine and on the Mac engine's Redis quickstart, where a
      run takes 0.1 s to 0.3 s. Since M341 they ran on hvx and KVM too. On hvx they answered 9 of
      82 runs of the Redis example and 12 runs of a TIMEOUT exploration, 64.5 s of the engine. On
      KVM they answered 11 runs of an exploration of exit-budget errors, 82.6 s to 115.5 s.
      `hydo-bench` and the state search do not use the answers.
    - The counts `repeats` and `repeats_saved_s` depend on which runs were in flight together,
      and a merge adds up its parts', which answer only their own repeats.
    - Explorations made before M339 have drawn schedules with another `dseed=`, and so other
      texts and fingerprints than a new exploration of the same seeds. Their verdicts are the
      same.
    - Shrink candidates continue from snapshots of earlier runs since M340, opt-in; open item
      172 has what is left of it.
    - No engine command changes the disk's policy or seed at a stop, so a run with `disk=cut`
      and one with `disk=none` share nothing, although the guest sees no difference before the
      cut.
    - The measurements read 15 hvx explorations. The planned Mac explorations and the Mac's cost
      of `SNAP` and `RESUME` did not run: the shared VM lock was taken and the disk was low.
      KVM explorations were not measured. The wall seconds are estimates from the guest clock,
      which predicts a run's seconds badly on ClickHouse and Dragonfly.
168. The frames of a failing run and the read-back check (M334, tentative number). Left:
    - hvx ran them on Vikunja and web-shop. KVM ran them on both in M341: web-shop on one Intel
      host and one AMD host, Vikunja on two Intel hosts. That covered the filmstrip, the copy
      before a power cut, the read-back after it, and an exploration whose page shows the frames.
      On KVM Vikunja's `disk=none | run C=5 I=1` lost no task, where hvx's lost three, so no KVM
      run showed the read-back finding a loss. The Mac engine did not
      run them: the build of a `browser:` image needs about 7 GB of free disk, which this Mac did
      not have. The Mac engine's larger console (32 MiB) ran only in the scripted tests.
    - The frames and the trace of every step cost the walk guest time, so a walk's timing
      differs from M273's walker. Vikunja's `disk=cut | run C=6 I=1` lost two tasks then and
      holds now; `disk=none | run C=5 I=1` loses three now, two then.
    - Only the video of `,rec` is a video; a failing run keeps frames, not a video of itself.
    - The copy at a power cut takes the last step's trace only. A `cf=` cut at the workload's
      end, which the engine makes after the workload, copies nothing before the cut.
    - The read-back check judges only objects whose write returned an id, on the pages it
      names. It does not see a second page of a list, a hidden or archived object, or a cascade
      of a delete without `unless`. It judges an object's presence, not its content.
      `read_back: true` guesses the page and the link, and a guess that does not fit an app
      gives a false finding, so the check is not on by default.
    - In a recovery boot the check signs in with `read_back.setup`. A walk whose account the
      power cut lost cannot sign in, and the check then fails without naming the lost account.
    - Memos was not run with the new walker, and its share-link finding still has no recording
      (open item 134).
169. Statistics of an exploration (M336, tentative number). What is left:
    - Guest time is not in the cost: the explorer has no guest clock for a run on every engine.
      The engine's clock is VM exits on the Mac and KVM and hvx's own units on hvx.
    - The host CPU and the memory are the whole explorer's and its engine processes', not one
      run's. An engine in the explorer's process, as hvx's, counts with the explorer.
    - The estimate assumes that each shard runs on a machine like this one and that shrinking
      takes the same share of a longer exploration. It leaves out a shard's build and download.
    - The Mac engine and, since M341, hvx and KVM ran it on a VM, with images without `errors:`
      and without watched error paths; the scripted engine covers the error kinds. On hvx and KVM
      the merge of two shards gave the curve, the runs and the faults drawn of one exploration.
    - An exploration made before M336 has no `stats.json`, and `hydo stats` says so instead of
      reading `events.jsonl`.
    - The waits for the Mac's shared VM lock are outside hydo, so the workers' time does not show
      them.
170. The Prometheus example (M342, tentative number). What is left:
    - Its three candidates are not posted. Finding 1 is new; findings 2 and 3 are details for the
      known prometheus#8312 and #11496.
    - Since M375 the agent and the server can have clocks of their own (`skew/`). A server more
      than its out-of-order window ahead of its senders refuses their samples, and a sender more
      than 10 minutes ahead loses its samples, both by design. The explorer's steps of at most 5
      minutes stay below both limits.
    - A check cannot tell which faults its run had. A power loss of the server alone (`L=`) may
      lose what the WAL had not synced, a kill may not. So the rules take the build parameter
      `powerloss`, and the explorations with `--storage-faults` use an image of their own. Since
      M400 `faults:` may name a build parameter too, so one manifest can give that image its
      kinds; the example did not change.
    - On hvx one explorer worker with a guest of 2,048 MiB held about 5 GB of the host, and the
      explorer's warning estimated 10 GB. Beside another onboarding the host's out-of-memory
      killer ended an engine of the first exploration, so the rest ran with one worker.
    - A workload command's output stays in the guest (as open item 157); the client copies the
      lines that explain a failure to the console. A program that a command starts found
      `hydo-oci` only by its path `/bin/hydo-oci`: Go's `exec.Command("hydo-oci", ...)` failed
      with `executable file not found in $PATH`. Since M348 a failing command's last lines reach
      `one.log`, and `guest.path: true` gives the commands a `PATH`. The example keeps
      `/bin/hydo-oci` and its own copies; it was not built with the key.
    - Production's blocks of 2 hours were scaled to 1 minute, and the stale-series compaction ran
      in one exploration only. The agent's out-of-order window, which would let the agent forward
      finding 2's duplicates, was not tried.
    - Two explorations ran on at the hand-off: seeds 80 to 100 of the reactive one (e4b), and
      seeds 101 to 120 of the stale-series compaction (e5). Their results are not recorded.
      No swarm exploration ran. `hydo repro --regressions` did not run on the final image.
    - The goldens of the explorer's and the controller's corpora (`corpus-quick.txt`,
      `corpus-full.txt`, `identity-quick.txt`, `identity-full.txt`) are not re-recorded with the
      new example; `HYDO_BLESS=1` runs of those tests are needed.
171. What the example `greptimedb` left (M343, tentative number):
    - The candidate is not reported upstream. In the runs only hydo's damage of a cached
      manifest made it, and no power loss left a short copy.
    - The S3 emulator writes objects without an fsync (rclone's local backend). So a power cut
      of the whole guest loses objects that it acknowledged. The example leaves `cut` out, and
      no run of `C=` or `cf=` judged the database. Since M354 `durable: true` on the `s3` entry
      keeps every acknowledged write across a cut. The example did not run again with it and
      `cut`.
    - The error-log scan reads every service's whole log through the agent. On hvx a run of
      Kafka and five GreptimeDB services passed the 16 MiB of lines that hvx keeps per boot. The
      run then waited for its wall limit, so the example turns `errors:` off. Since M348 such a
      boot ends at once with `ERROR agent lines full <phase>`, which names the scan. The scan
      itself is not bounded, so the example keeps `errors:` off.
    - Since M382 the clock audit follows `current_time_millis()` and names the region
      migration's lease third and the failure detector's `phi` fourth of 9 functions. The
      discovery filter is a closure, which it does not follow. It still maps no image service to
      the Cargo binaries of its sources.
    - The frontend's write retries after a transport error (`[write_retry]`, new in v1.3.0) can
      apply a write twice in an append-mode table. So can rskafka's retry of a produce after its
      timeout. 19 directed runs and the explorations showed no duplicate. Whether a duplicated
      WAL record is replayed before a flush was not shown.
    - One Kafka broker that syncs each record stands for production's three. etcd runs one
      member. GreptimeDB's experimental object-store WAL, which makes conditional writes, did
      not run.
    - An exploration worker took about 8.5 GB of the host for its RAM and disks. With the
      other onboardings the explorations ran one worker. The Mac engine and KVM did not run the
      example.
172. Shrinks from snapshots (M340, tentative number; `docs/design/shrink-snapshots.md`). What is
    left:
    - KVM ran the Redis example only (run 45181990563, four runners), and no test of CI continues
      a candidate on a real KVM host. A KVM snapshot holds the pages written since S1 in the
      engine's memory, and the explorer's count of memory per worker leaves its 8 snapshots
      out. The shrinks of a large guest were not measured.
    - It saves no time on the Mac with the examples that ran. A snapshot of a 1 GiB guest costs
      about 0.12 s, which is more than a Redis candidate's shared part. Making a snapshot reads
      the whole guest RAM, because Hypervisor.framework has no log of the pages written. An
      example whose runs take many seconds was not measured: the Meilisearch image of M335 was
      removed before its run.
    - Composed workloads: most candidates change the composition. The snapshots at the rounds
      ran in the scripted tests only, not on the Mac: the shared VM lock stayed taken. A tree over every point where two runs part would skip 21 % of
      the composed example's candidate clock, by the control transcripts. The snapshots skipped
      2.8 %.
    - A snapshot lives in its engine process, so a candidate continues only on the worker that
      took its parent. Snapshots that every worker loads need the vCPU, the devices, and the
      engine's book of sends in a file besides the RAM base.
    - hvx refuses snapshots of `cf=` and timing schedules, and keeps 8 names with S0 and S1; on
      TiKV's `explore-ex4` 13 of 18 candidates had `cf=`. Not worth it without a module change.
    - No engine changes the disk's policy at a stop, so a candidate that leaves out `disk=` faults
      shares nothing with its parent.
173. Aimed reactions, refused options and the merged list (M345, tentative number). What is
    left:
    - The Mac engine and KVM (M352, three Intel runners, no AMD host) ran aimed explorations,
      and hvx since M358. On KVM `--reactive-at meili.swap_acked@20` found the swap that runs
      twice at 6 of 153 cells, and every failure ran again with its fingerprint. The refusals of
      M345 and M348 stopped with status 5 before any run there, and on hvx. On hvx
      `--reactive-at meili.delete_index_acked` found nothing in the default 0 to 50 ms; the
      windows sit at 112 to 116 ms (`kill`) and from 192 ms (`kill-now`). So a grid with the
      default delays can miss an engine's window, and nothing says so. On KVM (M358, two AMD
      hosts) the epoch-6 image ran the creation twice at 4 to 8 ms and 10 to 11 ms.
    - A window after an event sits at other delays on each engine. On KVM the saved
      regressions `swap-runs-twice-after-a-kill` (`+14`) and
      `index-deletion-runs-twice-after-a-kill` (`+13`) pass, and the failing cells of the grids
      lie between 0 and 9 ms and between 1 and 8 ms. A regression's `# expect: violation` line holds for the Mac engine only.
    - A grid has one reaction per schedule, and its first round no other fault. An event's
      arming step and its record are fixed per item of `--reactive-at`; a range of steps or
      records is written as several items.
    - A reaction to a service's own log line is not built. busybox's `tail -f` reads a file once
      a second, and a service's output goes to its log file, not to the console that the relay
      watches. The client's record of the moment a write is applied is the way (the section
      "Reactions" of MANIFEST.md).
    - The saved regression `swap-runs-twice-after-a-kill.schedule` (`+14`) passed on the Mac
      with M345's image. On M346's image it fails again: `VIOLATION [swap]`, twice with
      `wfp=ff2e49cab7d84f41`, and `+12` passes (M348). The window moves with the image's bytes.
    - Since M348 an option whose first 64 rendered schedules are the same without it is refused.
      `--new-faults` with `--strategy process` or `swarm-pos` only warns, because about 100
      command lines of the examples' pages and RESULTS.md files give that pair. Those lines were
      not changed; the guide's and the playbook's were.
    - Since M355 the words say what M345 built: a seed is one cell of the grid, and seeds that
      are not whole rounds of it are named. `powerloss` in `--react-actions` names one power loss
      per service with `storage:`; the default actions stay `kill-now,kill,cut`.
    - The merged list shows each problem as its first round shows it. It merges no property
      table, no list of what held, and no statistics. The error lines of new kinds are the first
      round's, with the rounds that wrote any. The accept keys are each round's.
174. The claim `acked_outcome` (M346, tentative number). What is left:
    - It ran on the Mac engine, on KVM (M352 on three Intel runners, M358 on two AMD runners),
      and on hvx (M358). On KVM and hvx it held over 173 tasks without faults. It broke on the
      deletion's effect at `A=meili.delete_index_acked+6:kill-now-meilisearch` on KVM (an image
      of epoch 5) and at `+112:kill-meilisearch` on hvx. The aimed grids found both, and each
      schedule gave one fingerprint in two runs. On KVM's epoch-6 image the grid found only the
      creation that runs twice. The Garage example (M349) declares it too.
    - The read-back must wait for the system's pending work itself. A task still pending at the
      read is `s=info` and breaks the claim, so a read-back that stops too early reports a
      false loss.
    - The effect is what the client can read. Meilisearch's read-back reads it for an addition
      (every document stored with its body) and for an index deletion whose creation succeeded.
      Updates, deletions of documents, settings, swaps, edits, dumps and snapshots are judged by
      their final state alone.
    - A send with an unknown outcome is judged only by its effect, and Meilisearch's read-back
      reads none: it has no task uid for such a request.
    - `hydo explore` draws nothing aimed at the window between an effect's commit and its
      status's commit; the kill reactions of `--kill-now` reach it by chance.
    - Since M350 a claim with nothing to judge beside a claim of its check that judged
      operations is no vacuous pass. No exploration of Garage ran again to show its count of
      vacuous passes fall from 48. In M358 the aimed Meilisearch grids had none in 388
      passing first runs on hvx and in 95 on each of two KVM hosts. Before the fix KVM counted
      94 of 102.
175. The write routes (M344, tentative number; `docs/design/rule-suggestion.md`, "The write
    routes"). What is left:
    - It reads text. A route that a program builds at run time, or registers through a function of
      its own, is not found. Warp's filters and GraphQL mutations are not read. Neither is a
      protocol of a project's own, such as Iggy's binary protocol over TCP.
    - A prefix added in another way is missing. Prometheus's `/api/v1` comes from
      `http.StripPrefix`, and GreptimeDB's `/v1` from a router built in another function. An
      express router that another file mounts with `app.use("/p", router)`, and a FastAPI router
      that another file includes with a prefix, keep their own paths.
    - A POST route is a read by the words of its path and its handler. Prometheus's `POST
      /labels` and `POST /series` are listed as writes, and Iggy's `poll_messages_committing` is
      left out as a read.
    - A gRPC method is found by its name, so it can point at another type's method of that name
      (Hatchet's `SendStepActionEvent`). A handler that answers `unimplemented` is listed.
    - `hydo rules check` does not read the list yet; the skill reads it when it writes the
      workload. The Garage onboarding (M349) ran it and got no route, because Garage's S3 router
      is an enumeration of its own (`Endpoint`), not a web framework's route table.
    - Since M350 an enumeration of endpoints in Rust is read: a match on the request's method
      that names its variants, or a macro's table that lists them after their methods. Its
      route's path is `<Enum>::<Variant>`, not the URL, because the URL comes from the query and
      the headers; the scan does not read them. A variant that a function of another file
      chooses, or a router of this shape in another language, is not found. An operation that
      no arm and no type named for it handles is left out, also when a handler of another shape
      exists. No onboarding used the list of an enumeration yet.
    - Since M355 the command tables of Redis-compatible servers in C and C++ are read
      (`CMD <NAME>`). Three forms are not read: an entry over several lines, a table that
      registers each command with a call without a flag argument, and subcommands under their
      parent's name. `hydo rules check` and the skill did not use such a list yet.
176. Five gaps of recent onboardings (M348, tentative number). What is left:
    - `guest.path` is on for an image built at the fingerprint epoch 6 (M353). In M358 a Go
      program in a check of the redis-oci example ran `exec.Command("hydo-oci", ...)`. It found
      `/bin/hydo-oci` on hvx and KVM. The Prometheus client of open item 170 did not run again.
    - A failed composed command's `HYDO-CMD-OUT` note is in `one.log` only: `result.json` keeps
      the lines of a violation (exit 100), not of another exit status. A plain `workload.run`'s
      output reaches the run directory only through the diagnosis replay, which `hydo run`
      makes for an ERROR and for a violation that names a service.
    - On hvx (M358) a service's log of 400,000 error lines with `errors: true` filled the agent
      lines' buffer. The run ended `ERROR agent lines full check` after 35 s, where the 0.5.0
      engine waited 900 s. The error-log scan is not bounded, so a verbose system on hvx still needs
      `errors: false`.
    - The refusal of an option that draws nothing checks the first 64 seeds of the given
      strategy. `--freeze-call`, `--protocol-cover`, `--concurrency` and `--reactive` are not
      checked.
177. What the example `garage` left (M349, tentative number):
    - The three candidates are not reported upstream. Garage's tracker is a Forgejo instance
      that needs an account, not GitHub. Finding 1 is fixed on `main-v2` and waits for a
      release.
    - M350 fixed the three gaps of hydo that the onboarding named. `hydo rules scan --kind
      writes` lists Garage's 42 write routes with their handlers (open item 175). The clock
      audit names the copy's `now_msec()` among Garage's 4 places that keep a wall-clock
      reading as a version. It no longer explains a place with a constant of another file
      (open item 117). An `acked_outcome` check whose `no-phantom` judges nothing no longer
      makes each passing run a vacuous pass (open item 174).
    - One node's `storage:` takes one directory, so a node's metadata and data share one file
      system; production puts the metadata on an SSD and the data on disks.
    - The uploads check judges only the uploads that Garage acknowledged as aborted. An upload
      that a stale node lists after its completion, the other case of finding 2's cause, was
      not checked.
    - Pauses on one node fit within the 40-step workload only as timed pauses (`P=<svc>@<at>~0:
      80000`), and a paused node applied the writes queued in its sockets when it went on. A
      partition longer than Garage's failure detector, with deletions on the other side, was
      not run.
    - No native run: the causes are plain in the code. hvx and KVM did not run the example; the
      image has an amd64 build. A cluster of several zones, a gateway node, a layout change
      under faults, and the experimental Fjall engine were not tried.
179. What the example `kvrocks` left (M351, tentative number):
    - The two candidates are not reported upstream.
    - `hydo rules scan --kind writes` found no route in Kvrocks: its commands are a C++ table of
      `MakeCmdAttr` entries with a `write` flag (open item 175). Since M355 the clock audit
      follows `util::GetTimeStamp` and names finding 2's place fourth of 22, also after M382.
    - A reaction whose event never came passes without a word: three aimed cuts after a failover
      passed in runs without a failover.
    - `hydo explore --reactive-at` with `--seeds A-B` runs one point of the grid per seed, not
      the grid once per seed, and `hydo guide faults` reads the other way.
    - The diagnosis of `ERROR <svc> restart failed (after its power loss)` quotes no log line,
      while the one after a whole-guest cut does; `logs/<svc>.log` has the reason.
    - A saved regression cannot carry a build parameter, so finding 2 runs through the token `M`.
      No reaction takes one service's power, so finding 1 with one node's power loss came only
      from blind `L=` schedules.
    - `hydo explore --configs` did not reach `use-rsid-psync no`: the Mac's disk and memory
      were low, and the exploration was stopped after its second combination. The epoch-6
      image ran only the clean runs, the regressions and one check of the client's fix; no
      exploration ran at epoch 6.
    - Since M360 a hydo built with `CARGO_TARGET_DIR` outside its checkout is the checkout's
      build. It reads cargo's `CACHEDIR.TAG` and the build's source path. So `HYDO_RELEASE_DIR`
      works, and the two tests of `-p hydo --test it` that failed with such a folder pass.
    - Each workload has about 70 writes. These were not tried: the write commands of Kvrocks's
      table beyond the families of RESULTS.md, the cluster mode with kvrocks-controller, Redis
      Sentinel itself, `replication-group-sync`, hvx, and KVM.
180. Seven gaps of the Kvrocks onboarding (M355, tentative number). What is left:
    - The proofs ran on the Mac engine and in the scripted tests. Since M358 hvx ran four of the
      seven, on a copy of the Redis quickstart and on Meilisearch. They are the note of a reaction
      that never fired, `powerloss-<svc>`, `# params:` with `hydo repro --regressions`, and the
      diagnosis after one service's power loss. KVM ran the same four (run 45612798752, an Intel
      and an AMD host).
    - Kvrocks itself did not run again: its branch is not on `main`. Its finding 1 with one node's
      power loss (`A=kvrocks.failover_done+<ms>:powerloss-kv2`) and its regressions with
      `# params:` are still to write there.
    - `powerloss-<svc>` has no strict form (`L=...:strict` stops the writeback from the run's
      start). Since M360 `hydo explore --reactive` draws it in a quarter of its fault reactions
      for a service with `storage:`; no exploration with it ran in a VM.
    - A regression's `# params:` is checked against the image's `/etc/hydo/params`. Since M360
      `hydo ci run` reports a regression of other parameters as left out (counts, `report.md`,
      a skipped case of `junit.xml`), and builds no second image for it. `hydo explore` replays
      no saved regression, and `hydo-bench` reads no `# params:` line.
181. What the example `pulsar` left (M356, tentative number):
    - No finding is posted. Finding 1 is pulsar-client-go#1498, with the approved pull request
      1499 open. The example builds its client from that pull request's head, a fork 14 commits
      behind v0.21.0. Findings 2 and 3 (the coordinator's timeouts) are new as far as the search
      found.
    - hvx keeps 64 KiB of the guest's console per boot. Since M368 a run that fills it warns,
      and a messages claim that the missing records break is an ERROR that names the cut. The
      limit itself is the kernel module's and stays; the Pulsar example did not run again.
    - Since M400 `hydo explore` reads a check's claims with the image's parameter values, and an
      empty value leaves the claim out; the example still writes `after_ack: allowed`.
      `kill-workload/<name>` finds no process of a composed workload's commands.
    - A process had one operation in flight. Since M368 a token `<process>#<op>` gives each
      operation its own completion; the claims still judge the acknowledgement inside a
      transaction as a plain acknowledgement. The idea
      "Transactions across messages" of `docs/USE-CASES.md` would judge a transaction whole.
    - `hydo rules scan --kind writes` lists the 256 routes of the administrator's API. It lists
      none of the binary protocol's operations: produce, acknowledge, and transactions.
    - Every step back near an open transaction fails with finding 2, and the shrinker spent 27
      runs on the first such failure. Since M400 `--without clock` leaves the steps out and
      `--known-findings` leaves the finding unshrunk; no exploration of the example ran with
      them. For the same reason the configs exploration was stopped after its
      first combination. `journalSyncData=false` ran in directed runs only, and the ack quorums
      1 and 3 did not run.
    - `journalSyncData=false` lost nothing in three power cuts, also 5 ms after an acknowledged
      send, and why the entry survived was not traced. The journal's sync interval with that
      setting is measured on the wall clock, and no run stepped the clock with it.
    - At `disk=cut | run C=34` bookie2's AutoRecovery stops in the recovery boot on a
      `BadVersionException` of an under-replication znode, and BookKeeper ends the whole bookie
      with exit status 0. The example's `restart: on-failure` does not restart it, and with two
      bookies no ledger of ensemble 3 can be created. Why the znode had another version was not
      traced, and whether a bookie should exit 0 there was not judged.
    - The recovery boot runs only the drain and the checks, so it runs no transactional client.
      Finding 3 needs just that; a project whose clients come back after a crash would meet it
      only when they all stay away.
    - Not run: KVM and the Mac engine (the image has an arm64 build), several vCPUs, a proxy, geo
      replication, Key_Shared subscriptions, and the newer load manager. Also not run: the new
      transaction coordinator of scalable topics, tiered storage, and the Java client. The
      redelivery after a broker crash is by design and is not checked (`after_ack: allowed`).
182. The features of `main` since 0.5.0 on hvx and KVM (M358, tentative number). What is left:
    - KVM ran each part on two hosts (run 45612798752). No Intel host ran the Meilisearch part,
      and the two `durable: true` jobs had runners with other Go versions, so other `s3probe`
      bytes. The branch `tmp-m358-kvm` can be deleted.
    - Since M358 a hydo built in a checkout starts the `hydo-hvx` next to it. A checkout where
      only `hydo` was built still starts the release's or the install cache's engine, without a
      word. `hydo doctor` checks the release's `bin/hydo-hvx`, and the default that
      `hydo-config/INVENTORY.md` gives for `HYDO_HVX_EXPLORE` does not name the folder of `hydo`.
    - The first hvx round of M358 had the 0.5.0 engine with this tree's controller. An earlier
      run of a tree's hydo over a release without sudo had the same pair. Under `sudo` hydo opens
      `/dev/hvx` and runs the engine in its own process, as M305's runs did. `hydo-bench
      rebaseline` stages its own `bin/hydo-hvx`, so the re-recording passes are not affected.
    - On hvx the s3 emulator without `durable: true` made no disk flush during the workload, so
      a `cf=` cut there comes after the last step. A cut between two of its writes needs `C=` or
      `A=s3.acked`.
183. The frictions of the 0.6.0 trial (M360 and M363, tentative numbers). What is left:
    - A group still starts at the first `sub` or `recv` that it completed, and a delivery of a
      message also makes the group judge that message. A message sent before that receive and
      received by none is not judged. The summary counts it, and a `sub ... from=start` record
      makes `no-loss` judge it. In the trial's aimed run `m1` to `m3` are such messages.
    - `no-loss` judges a received message that never came back only with a `lease`. The trial's
      client records its `FIN` to a killed `nsqd` as `info`, so its in-flight loss is undecided
      in `no-loss` and stays a finding of `acked_outcome` only. No VM run showed `no-loss`
      break this way; the tests do.
    - `hydo save`'s `# params:` line was shown on a real image with an `exploration.json` given
      that image's sha256. No VM exploration of the `--set` image ran, because the Mac had 10 GB
      of free disk. Since M363 a regression found on the default build names the defaults when
      the manifest has `params:`; that ran in a unit test only. `hydo save` run again on an
      exploration it saved before writes such findings again, as `<name>-2`, because their
      `# params:` line is new.
    - `hydo explore --reactive` with power losses ran in the generator's tests on the Meilisearch
      example's space, not in a VM.
    - Since M363 the trial's smaller frictions are fixed, in the tests only; no VM ran. The
      placeholder's rule moved the target of 35 of 185 recorded imports, whose new targets were
      read, not run. The project's own spelling comes from its README, so a CI run's page, which
      finds no project folder, still capitalises the name. The Go SDK's `Drained` is in the
      public module only, not in the frozen copy in `hydo/stack`.
    - Since M363 a problem names the faults written after a long `W=` word; the command itself
      still puts them after the word. The unexplained 20 of 24 judged sends of the trial's
      smaller frictions was M360's fix 1.
184. What the example `nsq` left (M362, tentative number):
    - Finding 1 (a new queue without its metadata file starts empty after a kill) is not posted;
      its draft waits for the lead. It belongs to go-diskqueue, which nsqio/nsq requires.
    - A shrink of a reaction's delay moves it towards `+0`. The trial's aimed grid shrank its
      in-flight losses to `+0`, where finding 1 hides the in-flight loss, and the report named the
      wrong cause. Only directed delays on both sides of NSQ's 2 s sync told them apart. Since
      M368 the shrinker keeps a shorter delay only when its run gives the same finding key and
      the same first line of the failing check's output, numbers left out. It ran on the
      scripted engine; NSQ's aimed grid did not run again with it. A cause whose check prints
      the same first line in both windows still shrinks across.
    - The messages check's `no-loss` judged none of the messages that finding 1 lost until the
      drain recorded `sub jobs work from=start`: they were sent before any receive (open item
      183). Since M367 `hydo guide messages` says that such a record from a `first_` command has
      no effect.
    - Since M367 a failed check's run keeps every service's log, and its log before the last
      restart, in `logs/`, by the diagnosis replay; `hydo run --no-diagnose` leaves them out.
      Since M367 `hydo inspect exec --service` of an image service runs inside its root. Neither
      ran in a VM.
    - `nsqlookupd` announces the guest's host name `hvm`, so `nsqd`'s query for a topic's channels
      fails with a warning; nothing in the workload needs it.
    - Of e1's 6 failures with a power cut, only seed 1's shrink was traced to the missing
      metadata file. The power-cut form rests on ext4's order of a rename and a file's sync in
      the guest; a file system that keeps the rename was not tried.
    - The client once recorded a `FIN` without an answer as no final state, and a pause of
      `nsqd` failed `acked-outcome` falsely. A `type: messages` client has no recorder call for
      an acknowledgement whose effect is unknown; the example leaves such a message out of the
      read-back by hand.
    - One `nsqd`: several `nsqd` nodes behind one `nsqlookupd`, deferred publishes (`DPUB`),
      requeues (`REQ`), ephemeral channels, `/channel/empty`, TLS, and hvx did not run. The
      explorer's shrink spent most of an exploration on the losses of finding 1.
    - KVM ran the clean run and the five regressions (M373), the example's first runs on
      x86_64. Four AMD EPYC hosts (9V45, 9V74, and two 7763) and two Xeon 6975P-C hosts gave the
      Mac engine's verdicts. No exploration ran on KVM.
186. What the example `seaweedfs` left (M364, tentative number):
    - The example runs one filer on its default store, and several filers did not run.
      `weed mount`, versioned buckets, and erasure coding did not run either. Nor did the Mac
      engine and the Rust volume server; the image has an arm64 build. KVM ran the clean run and
      the `fsync=false` regression on four AMD EPYC hosts and two Xeon 6975P-C hosts (M373). It
      gave hvx's verdicts, and the default image had hvx's bytes; no exploration ran there.
    - A Go program with `GODEBUG=fips140=on` cannot start in the guest, whose clock has no
      jitter for the FIPS entropy source (item 1 of "What hydo lacked" in RESULTS.md). The image
      turns the mode on, so the example replaces its entrypoint. Since M367 `hydo guide hazards`
      names the limit; the Mac and KVM engines were not tried.
    - A violation in a run with damaged files (class `corrupted-files`) is shrunk, at a minute or
      more a candidate; only the errors of detected damage wait for `--shrink-detected-damage`.
    - Each `hydo save` file names a `W=@<hash>` form in a note and keeps the seed form on its
      schedule line. Since M367 a save keeps one regression per class and finding; the
      configurations exploration's five files were not saved again.
    - The process strategy placed its blind `C=` cuts only at the end of the workload.
    - Since M367 the write scan lists the S3 router's routes and the filer's writes. Routes of
      one method and path in several servers stay one route, the others under `elsewhere`: the
      filer's `POST /` is under the IAM API's.
    - Since M367 a stop of `hydo explore` by SIGINT or SIGTERM stops its engines, also a root
      engine stuck in a call, and `engines.txt` names them. A stop by SIGKILL cannot: then
      `engines.txt` names them. Only hvx ran it; the Mac engine's and KVM's own runs did not.
    - SeaweedFS issue #4557 (a large write left empty by a master failover, 3.52) did not
      reproduce with writes of 4 to 10 MiB. A write of hundreds of MB did not run.
    - The rule over both copies of each chunk fails after any damaged volume file, by the
      documented absence of repair; its failures cover the other checks' verdicts in those runs.
187. One findings store for every run (M365, tentative number). What is left:
    - A key names the check, not the cause. A passing replay of one schedule proves the key fixed
      while another schedule can still fail it; the next sighting marks it `back again`.
    - `hydo findings record` replays nothing. A command that replays every open finding of a
      store on an image is not built.
    - A laptop's record goes to the branch that git names, also `main`, which `hydo ci run
      --history` reads. `--branch` keeps it apart; nothing refuses it.
    - `hydo ci run --history` did not read a store with such records, and nothing ran with a
      history branch on GitHub (open item 67).
    - A store has no lock, so two records into one store at once can lose a ledger update.
188. What the example `typesense` left (M366, tentative number):
    - The three candidates are not reported upstream. h2o/h2o#2321, the event loop's clock, is
      open in h2o, and Typesense's issue #3181 (per-node drift under deletes by a filter and
      restarts, with `async_reference` fields) names no cause.
    - hvx keeps 64 KiB of the guest's console per boot. Since M368 a run that fills it warns,
      and a messages claim that the missing records break is an ERROR that names the cut. The
      warning was shown on hvx with a copy of the example. The client still writes short ids and one
      record per import (as open item 181).
    - Since M368 `hydo rules scan --kind writes` reads Typesense's C++ registrations
      (`server->post(...)` and its kin): 54 routes that write, and 3 that read by their names.
      A registration over several lines, or through a table, is not read.
    - Since M382 the clock audit reads the repositories that Bazel fetched into
      `bazel-typesense/external/`. Its section of bundled code has 45 places. There braft's
      election timer is at rank 2, h2o's timer at now plus its delay at rank 4, and brpc's
      timer thread at rank 23. Typesense's own 14 functions stay first; nothing tells the audit
      that the findings are in the bundled code.
    - Since M368 a group's `primary:` command is asked 30 times a second apart, and the ERROR
      names the likely cause; the example's command still waits 15 s itself. A system whose
      election takes longer than 30 s still needs its own wait.
    - Since M368 the shrinker tries to leave out each storage fault after its rounds; the
      example's explorations did not run again with it.
    - The second exploration was stopped after its 60 first runs, during its
      shrinks: no `exploration.json` or report. A node whose `raft_meta` `G=` zeroed stayed up
      and unhealthy; its log was not read.
    - On KVM (M373) every node of an image built at epoch 6 stops with SIGSEGV at its start.
      The KVM guest kernels of that epoch have no `/proc/self/io`, which Typesense's bundled
      brpc reads in a static initializer. Since M376 an image built at the fingerprint
      epoch 7 boots kernels with the file. On KVM the example's clean run then passes, and
      its three regressions fail as on hvx (six runners, Intel and AMD). The Mac engine's new
      kernels ran in the 0.8.0 pass; the example did not run on the Mac.
    - Not run: five nodes. A live race of a delete by a filter with another client's writes of
      its documents did not run. Aliases, synonyms, curations, API keys, and the embedding models
      have no command.
189. What the example `rqlite` left (M369, tentative number):
    - Nothing is posted. Finding 1 is the open pull request rqlite#3027. Findings 2 and 3 are new
      as far as the search found. In finding 2 a graceful stop loses the queued writes that the
      node answered. In finding 3 a node removed while it was down never joins again.
    - No fault stopped a service gracefully: `K=` sends SIGKILL, and the client sent SIGTERM
      itself. Since M401 `K=...:term` and `term-<svc>` are faults that the explorer draws, and
      the variant `rqlite/faults/` found finding 2 with them blind (open item 204).
    - A pause by steps lasts as long as a serial driver holds the round: `P=rq3@10+1` lasted 90
      s behind a driver that waited, and `hydo guide faults` does not say so.
    - A file system of `storage:` belongs to root, so an image that runs as another user cannot
      write to it. Since M374 `hydo build` and `--check` warn and name the `chown` fix; `hydo
      compose` writes no `storage:` and says nothing.
    - `hydo rules scan --kind writes` found none of rqlite's routes, a `switch` on `r.URL.Path`
      with `strings.HasPrefix`. The clock audit listed no wall-clock reading kept as an order:
      the staged WAL files of an incremental snapshot are named by `time.Now().UnixNano()`.
    - Two images in one folder stop `hydo run` without `--image` (as open item 188).
    - No fault removed or added a member of a cluster; finding 3's removal was the client's
      serial driver. Since M401 `J=` with the group's `remove:` is a fault that `--cluster-faults`
      draws, and `rqlite/faults/` reached finding 3 with it blind (open item 204).
    - Not run: KVM and the Mac engine, five nodes, read replicas, `/db/load` and `/boot` (a
      restore), automatic backups, CDC, and a clock step between two staged WAL files of one
      snapshot. A damaged Raft log of one node (`G=` on `raft.db`) left that node without an
      acknowledged delete for good, without an error. rqlite checks no checksum of its Raft log,
      and its page "Data Integrity" says that it checks "every on-disk data file" at a start.
190. One service's own wall clock (M372, M375, tentative numbers;
    `docs/design/service-clocks.md`). Since M375 `hydo explore --service-clocks` draws it, the
    clock audit proposes it, and it ran on TiKV, Typesense, and Prometheus. What is left:
    - The explorer's steps are at most 5 minutes, so a limit of 10 minutes (Prometheus's
      `maxAheadTime` and its out-of-order window) needs a directed schedule. The option is not a
      default for a manifest with `clock: own`, because that would change its draws.
    - The Typesense candidate (finding 4) is not reported upstream. The explorations with the
      option found no failure of a node's own clock. Their drawn steps did not put one node 30 s
      or more behind, which finding 4 needs. TiKV's effect needs a kill of PD's leader after the
      step, which the explorer draws apart from it.
    - hvx runs it, and KVM since M379 for an image of `guest.kernel: containers` (the service-clocks
      example and Prometheus's `skew/`). No exploration with `--service-clocks` ran on KVM.
      Typesense's finding 4 did not run there: it needs the KVM kernels with `/proc/<pid>/io`
      (M376), which M379's runs did not use. TiKV did not either, because its guest does not fit
      a runner. The Mac
      needs an arm64 port of hydo-clock (the design page lists its parts); `clock: own` is
      refused for `--arch arm64`.
    - A read of the wall clock costs 40.5 µs of guest time under hydo-clock against 4.4 µs on
      hvx, and 21.2 µs against 5.2 µs on KVM. A guest kernel variant with a realtime offset per
      time namespace would cost nothing per read.
    - Not covered: programs that read the TSC for the wall clock or find the vDSO in
      `/proc/self/maps`, 32-bit programs, and a debugger inside the service. `timerfd` and POSIX
      timers with an absolute realtime deadline are not moved, and the kernel's own times (file
      times, socket time stamps) stay the guest's. A wait keeps its deadline when the offset
      changes during it.
    - A recovery boot and a reboot start every own clock at the guest's clock, and a drift
      restarts from 0 after a kill.
    - The example is not in `hydo/onboard/recorded.json`, and the release does not ship
      hydo-clock.
191. What the example `rabbitmq` left (M370, tentative number):
    - Both candidates are reported upstream. Finding 1 is rabbitmq/rabbitmq-server#18515 (the
      election without the member that held the chunk), and finding 3 is #18516. Finding 1's
      window is narrow. On the final image each run without one of its five faults passes, and why it needs the kill of
      `rabbit2` before step 1 was not traced. Its quorum and its deletion are traced (the
      replay with hydo 0.7.0 in RESULTS.md). Finding 3's cause is traced too: a retry time
      from a system time that `multi_time_warp` keeps a day ahead until its next check. Which
      moments of the kill fall in that window was not measured step by step.
    - A RabbitMQ node that restarts with data opens AMQP only after its peers answer. Since M374
      `restart: together` on a group starts its killed members at once and checks each one's
      readiness after all are started. The example keeps the Erlang distribution port as its
      readiness, and its `hydo.yaml` was not changed.
    - Since M374 the order of a run's end is in `hydo guide messages` and MANIFEST.md, and a
      messages check without `final:` takes another check's drain; the example keeps its
      placeholders `final: "true"`.
    - Two images of one folder need `--image` on every run (as open item 188). Since M400
      `--without <kind>` leaves a fault kind out; the example did not run with it.
    - Since M382 the clock audit reads Erlang and Ra in `deps/ra`. It names finding 3's
      `retry_reconcile_delay` second of 32 functions and `park_action` sixth, through Ra's
      command timestamp.
    - `hydo compose` dropped Compose's `hostname:` without a warning. The 0.6.0 release's import
      also took epmd's port from the image's `EXPOSE`, which M367 now warns of.
    - Not run: the Mac engine and KVM, five nodes, AMQP 1.0, super streams, a stream's single
      active consumer, Khepri's own promises, and a native run of either candidate.
192. What the example `garnet` left (M371, tentative number):
    - Findings 1 and 2 are reported as microsoft/garnet#2441 and #2440 (2026-11-27). Findings A,
      B and C are not reported. None of the three was reproduced without hydo; the causes are
      read from the code, the logs, the thread counts and, for C, the bytes of both AOF files.
    - Finding A's last step is the thread pool that every blocked gossip reply drains. It rests
      on the thread counts, the code and Milestone 383's stacks. The stacks show the waiting
      workers but not the method where they wait (open item 194). Which recovery held the lock that
      `EnsureReplication` found taken at 12:03:17 was not traced.
    - Finding C needs the failover's re-attach at a tail inside a sector and a power cut. Why the
      kill of the replica before the failover is needed was not separated.
    - A run took 200 to 350 s on GitHub's KVM runners and 50 to 60 s on hvx. A shrink of a
      power cut on the default device took 81 runs, so the first exploration was stopped.
    - Since M400 `--without <kind>` leaves a fault kind out and `--known-findings` keeps a
      known finding from its shrinks; no exploration of the example ran with them.
    - The example names every earlier node in each node's `depends_on`, because the explorer
      seemed to draw no link fault between the imported nodes. M374 found that an import whose
      services name no `depends_on` gets every pair already; a node pair loses its link once any
      service names a dependency. Since M374 `hydo compose` writes a group with `links: all` for
      the six nodes, and the example's `hydo.yaml` was not imported again.
    - The import called each fixed address of the Compose file ignored, as open item 188 says.
    - The grid of aimed reactions multiplies by the six services. The explorations used the
      client's events with drawn reactions instead.
    - The client's Redis library printed a line for each failed dial into hvx's console of
      64 KiB. The client turns that logger off.
    - On KVM finding 2 ended as an exhausted exit budget while the checks waited for the
      unserved slot. Its class was the one of relaxed durability settings, on the durable
      device. Each shrink candidate ran to the budget, so those parts ran for hours.
    - The shrinker kept the faults of another node in seed 120's minimal schedule, as in open
      item 188. Seed 90's group without a primary did not run again since M407, which runs the
      checks of such a run.
    - The last parts of the second and the third exploration ran past this round and were
      cancelled. Their seeds are not in the results page. KVM ended seed 103's recovery boot in
      `SPIN`, a loop without VM exits, and it was not looked at.
    - Not run: the Mac engine, and the settings exploration over the five parameters. Neither
      ran the parallel replication, diskless replication, a log on disk, or several replicas
      per shard. No slot moved back to its first shard after a failure.
193. What the sync audit left (M381, M384, tentative numbers):
    - Since M384 its schedules ran in VMs on hvx, at four places that no finding had named. They
      are the SQLite adapter of Garage, the metadata exchange of ClickHouse, the `VERSION` file of
      Meilisearch, and the backup of Kvrocks. Each place that a workload reached broke under the
      audit's own cut.
      None ran on the Mac engine or KVM, and no exploration drew them.
    - The audit reads a workload's events only in the folder of `hydo.yaml`. The examples'
      clients live in `client/` beside it, so for Garage and Meilisearch it proposed `L=` and
      `C=` at a step, and the schedules were aimed at `garage.put_acked` by hand. It keeps
      `<service>` for a place that several services run (Garage's three nodes).
    - A place at a database's first start is out of reach of every schedule, because hydo syncs
      the disks after provisioning. Meilisearch's needed a workload that makes a new database
      (`meilisearch/fresh/`).
    - Three places did not run. The walk of the Vikunja example uploads no attachment, and its
      SQLite loses the row too. No example has a local object storage disk of ClickHouse. The
      SWUpdate example is built for U-Boot with Docker, so its GRUB environment did not run;
      SWUpdate fixed that write on `master` (`d294ee7113`), in no release. Nothing was posted.
    - SWUpdate's delta handler is a false place: it writes to `/dev/null`.
    - The ranking by the code that the services run was tested on Garage and Meilisearch only.
    - It reads text. A write through an interface, a sync in another thread, and a library that
      the project only links (RocksDB, rclone, a driver's build flags such as go-sqlite3's
      `SQLITE_DEFAULT_WAL_SYNCHRONOUS`) are not followed. A default computed in code or set in a
      configuration file is not read.
    - The answer is found by words, so a condition that names `commit` counts as one.
    - 5 of 30 sampled places were wrong: a sync behind a documented option, a diagnostic log, an
      analytics id, a dump's temporary folder, and an offline tool's copy.
    - The scan without `--kind` does not list the sync audit's places.
194. Every guest thread's stack (M383 and M398, tentative numbers;
    `docs/design/inspect-stacks.md`). What is left:
    - hvx, KVM (M398) and the Mac engine (M418) write the dump. What the Mac left is item 219.
    - Since M419 the releases ship the symbol files and the layouts files beside the kernels (open
      item 220). The KVM and Mac files exist for the kernels of the fingerprint epoch 7 only. For `bzImage-kvm-containers-io` one line of the debug build's map
      differs from the pinned build's. Which symbol was not traced; the kept map is the pinned
      build's own.
    - On KVM no thread of the services ran on a vCPU at the readings, so the running task of a
      kernel without SMP was read in a unit test only.
    - A likely holder is a guess. It is a function that refers to the lock's global variable, or
      a stack slot with its address. A lock in a heap structure, taken through a pointer, is found
      only by the slot, and named by its address.
    - A shared library's frames are not named (the process's mappings are not read), and the
      goroutines need the Go program's DWARF. A JIT's frames (.NET, the JVM) are not named: the
      Garnet case showed its threads and waits, not its methods.
    - Where the Garnet replica's 78 thread-pool workers wait (M371's candidate A) is not traced.
      Its frames are .NET's runtime and JIT code, and the image's root tree was not kept beside
      the image.
    - No stop comes at a fault or a signal of the guest. A stop of the lock-step protocol comes
      at the engine's cadence. So a crash, such as the benchmark's Typesense crash on KVM (case
      C9), is not read before its process ends.
    - A frame's line is the innermost inlined function's (a `Lock` that the compiler inlined
      names the mutex's file); Go's inline tree and DWARF's inlined calls are not read.
    - A live session's stacks call costs one stop. A dump writes the guest's whole RAM, so a
      reading of a guest of several GiB writes that much to the session's folder.
    - Several vCPUs on hvx were not run.
195. The report before the shrinks (M387, tentative number). What is left:
    - The ten explorations of the ledger that record their later runs were not run again with
      and without shrinks, as `docs/design/time-to-first-bug.md` proposes. Two hvx explorations
      of the Redis example, whose runs take half a second, measured the minutes; no onboarding
      used it yet, and neither the Mac engine nor KVM ran it.
    - The error kinds of the services' logs have no shrink state: the report shows each one's
      first new run and says nothing about a shrink that has not ended. `hydo shrink --all` and the
      error-lines problem's number shrink the kinds that wait.
    - `hydo shrink` writes the minimal schedules into exploration.json, report.md and
      events.jsonl, but not into stats.json: its cost of shrinks counts only those that the
      exploration made. Since M405 shrinks made in several calls put their runs into
      events.jsonl in the order one exploration writes them.
    - `hydo shrink` runs with the exploration's command line, so a relative `--image` path or
      `--manifest` path needs the folder where the exploration ran. Since M405 it shrinks a
      merged exploration whose parts explored with `--shrink-later`, once per problem (open item
      153).
    - The steered search, the state search and the freeze points write their first report after
      their own rounds, which run before the first runs end.
    - An exploration that a `--time-limit` cut writes its first report after the cut, and its
      shrinks then run past the limit, as before.
    - Checks left before the merge (Milestone 383, "Tests"): hydo-control's identity corpus
      failed on the bare-metal machine, and the tests of hydo-explore did not run with the new
      example `deadlock`. On the Mac the workspace's clippy and the `docs::`, `equivalence::` and
      `agents_equivalence::` tests did not run, for lack of disk.
196. What the example `rocketmq` left (M378, tentative number):
    - No finding is posted. Finding 3, the transaction check after a backward clock step, is new.
      A report would name `batchSendOpMessage`'s wall-clock interval. It would also name the
      check's stop at a half message stored "after" the check began. Finding 1 would be a comment
      on #11460: a power cut makes the empty header, and without a `.bak` file the pull request's
      fallback reads no epochs.
    - On GitHub's AMD EPYC 7763 runners the image does not boot on KVM: the boot ends in `SPIN`
      after 12,695 to 18,135 stops, before S1. The EPYC 9V45 and 9V74 and the Intel hosts boot
      it. The part's job passes, and its exploration counts both seeds as failures with the
      signature `ERROR worker: ''`; only its `explore.txt` names the cause. Why the boot loops
      there was not looked at.
    - `L=` takes no group selector, so one broker's power loss names a broker, not the master.
    - `after_ack` lives in a second manifest with an inline regression. Since M400 a claim may
      be a build parameter (`after_ack: "{{afterack}}"`). Such a manifest built with
      `afterack=no-redelivery` reads with the claims of `hydo-offsets.yaml`. The example kept
      the copy, because the corpus golden pins its inputs.
    - The import moved every address of the Compose file by one (as open item 188).
    - `ci/remote-explore.sh --ref` with a short commit fails at the runner's checkout.
    - The send record of a delayed message carries the offset that RocketMQ answers, which is
      the offset in `SCHEDULE_TOPIC_XXXX`, not in `j`. The example's `duplicates` claim did not
      misjudge it, but its `o=` names no copy of `j`.
    - A failover also gives the new master the delay offsets and the transaction check's progress
      of its last copy. Five schedules of e2 stored a delayed message or a committed transaction
      twice after a kill or a pause of a broker, and on hvx seed 70's schedule stored `u14` twice.
      Which offset the copy lacked in each was not traced.
    - Not run: the Mac engine, three controllers, two replica groups, and the proxy with its gRPC
      clients. Nor POP consumption, the timer wheel's delays of any length, the consume queues in
      RocksDB, or `hydo explore --configs` over `flush` and `allack`.
197. What the example `cockroachdb` left (M377, tentative number):
    - Finding 1 is not reported upstream. The code of v26.4.1 is not public, so a report would
      cite `master` at `d30c905f`. A native run with a clock offset (for example libfaketime on
      one node) was not made.
    - hydo's gaps: a run's diagnosis replay was killed by the host's out-of-memory killer, which
      counted the mapped disk images against `hydo run`, and the run kept no `logs/`. A node
      that stops itself and is started again by its restart policy leaves no trace in the
      verdict or the report; only `one.log` names its exits. The diagnosis of a glibc that needs
      x86-64-v3 said that a program it runs was not found, and of a full disk (exit status 10) it
      said nothing. `hydo compose` kept a one-shot `cockroach init` as a service and took the
      port 8080 from the image's `EXPOSE`.
    - The services' own log files reach `logs/` only with `services[].logs`, which the
      onboarding guide does not name; CockroachDB's `cockroach.log` is a link to the newest
      process's file.
    - Candidate 3 (a store that kept nine unflushed WAL files) has no traced cause, and its
      schedule's faults were not separated. The comment of `hydo.yaml` names the ballast file
      as the cause of the first full disk; it stays, because it is in the image's bytes.
    - With roach3's clock 1 s behind, the final skew image stopped no node, roach3 included.
      An earlier build stopped all three. Why the offset check did not fire was not traced.
    - Steps back of a day and of 30 days with a kill of one node left no node serving within
      180 s, in three blind seeds. They were not separated from their other faults.
    - The explorations were short: one worker on a loaded machine, without shrinks. They ran
      seeds 1-4 of the skew image with `--service-clocks` and seeds 1-6 of the default image.
      These were not run: shrinks, power cuts at disk flushes (`cf=`), and the reactive grid.
      Neither KVM nor the Mac engine ran it (the image has an arm64 build). More than three
      nodes, several regions, epoch leases, and a `--max-offset` other than 500 ms were not
      tried.
198. What the example `gitea` left (M389, tentative number):
    - Both candidates are reported upstream (2026-11-29). The power cut after a repository is
      created is go-gitea/gitea#40575, and the stopwatch's negative time is #40576. Finding 2's
      symptom is #31834, closed as a power outage's damage.
    - The runs used the walker before M390, which wrote no console record at an acknowledged
      write. Since M401 the walker writes `walk.setup_acked` after the setup's writes. `hydo
      explore --setup-faults` found finding 2 blind in 4 of 20 schedules on hvx, and one of
      M390's reactions at a walk's action found it too (open item 204).
    - The walk took ids only from a JSON field named `id`. Since M401 a `redirect` field and a
      form's `Location` give the id, and the rules read words with an id. `browser.read_back`
      was not set up for Gitea and did not run, and the rule still counts issues per repository.
    - A word of the walk's acknowledged writes names the method and the path, not the request's
      body. So a post of Gitea's comment form is a comment, a close or a reopen, and the rule
      counts them together.
    - Without `within`, the walk spent its actions on the API's pages, the settings and the code
      view. With it, `avoid` needs 13 patterns, and one action in seven still fills a field
      without sending it (489 of 3,408 in 60 KVM walks). A code walk with `within: /hydo/demo/`
      committed no file in 48 actions: the web editor's text area is no textbox in the
      accessibility tree.
    - A failing setup step's error names no step: `locator.click: Timeout 10000ms exceeded`.
    - The process strategy put all 47 of its power cuts after the walk's last step (as open item
      186), so finding 2 came from directed runs only, until M401's `--setup-faults`. Without `guest.clock_after_cut` a power cut
      set the clock back to `clock_start`, and a running timer stopped with a negative time; the
      import does not write the key.
    - The sync audit lists Gitea's Go writes, not the writes of the `git` that Gitea runs.
    - Not run: the Mac engine, PostgreSQL, pull requests, the web editor's commits, wikis,
      releases, a second user, and organizations.
199. What the upgrades of image services left (M392, tentative number):
    - Only hvx ran them, with two releases of Vikunja; the Mac engine and KVM did not.
    - No exploration with `--upgrades` ran on the example.
    - `writable: true` with versions is refused. Each version's image is unpacked beside the
      service's own and takes its room in the root. So the example's data disk is 256 MiB, to fit
      hvx's 4 GiB beside the Playwright image.
    - The switch is a SIGTERM and a start, so a deploy always has downtime. There is no second
      instance behind a balancer, and no frontend served apart from its backend (a CDN keeps the
      old files).
    - A walk opens its first page some seconds into a step, so `~<off>` has to come after it. The
      explorer's offsets of 3 to 12 s fit Vikunja's steps of 12 actions; a step of another length
      needs others.
    - After a rollback, 2.7.1 does not know the column `deleted_at` of 2.8.0, so a task kept as
      deleted would come back. No walk deleted a task, so no run showed it.
    - The small Vikunja candidate (an unhandled rejection of the user's refresh while the server
      is down) is not posted.
    - The image record lists a version as a service `<service>@<version>`, and the build's
      warnings of a readiness check, the CPU caches and a `storage:` owner judge the service's own
      image only.
200. Answers in another order, double submits, and offline pages (M393, tentative number). What
    is left:
    - A walk's fill sets a field at once, so a search box asks once per fill. Two searches in one
      `order=` window need two fills within `wait=`; a walk action that types key by key is the
      idea "Fast typing and a refused write in a walk" of `docs/USE-CASES.md`.
    - A page answers a request once over HTTP, so "an answer given twice" is no rule; `twice`
      sends the request twice instead. `order=` and `twice` act on HTTP fakes and proxies, not on
      a `tcp` proxy, and no test ran them on a gRPC one.
    - The page check compares text. It fails a page that shows an older answer's values
      elsewhere on purpose, such as a list of recent searches. It leaves a page undecided that
      formats every value, such as a price in cents shown as dollars. Only JSON answers count.
    - A link cut cuts the browser's whole network: its fakes too, and every service it talks to.
      A cut of one pair of services inside a step is not built; `N=a-b@...` cuts a link for whole
      steps.
    - The walk's `repro.spec.ts` maps no `order=`, `twice` or link cut to `page.route`; a native
      replay of such a finding misses its fault.
    - Only hvx ran it. KVM and the Mac engine did not, and no Playwright test suite (`browser.tests`)
      ran with `watch.answers`.
    - No check of the examples judges a duplicate. On Vikunja `twice` sent 4 bulk creations of
      tasks twice, and every check held; whether Vikunja stored them twice was not read.
    - On Vikunja the reordered answers of the task and project lists gave one comparison, which
      stayed undecided: the page showed neither answer's own values.
    - `hydo explore` ended with SIGPIPE (exit status 141) after 1 h 18 min, during the shrinks of
      the web-shop exploration, with its first report written; `hydo shrink --all` finished
      them. The cause was not traced.
201. The live map of the code an exploration reaches (M394, tentative number;
    `docs/design/live-map.md`). What is left:
    - Only the Mac engine watches the functions. hvx and KVM say that nothing was watched, as
      for error paths (open item 155).
    - On macOS 27 the execute-only pages are off by default (`HVM_BRK_PROTECT`). The kernel's
      panic of Milestone 395 names a change of a page's permissions. With them off, a
      program that reads its own file can read a breakpoint. Blnk's protobuf hashes eight samples
      of its own binary at every start. So a run whose Blnk starts again during the run gives
      another fingerprint with the watch than without it. Whether `hv_vm_protect` is safe on
      macOS 27 was not tried, because a try risks a panic of the whole Mac. On macOS 26 the
      pages gave the fingerprint of the run without the watch.
    - With the pages on, a read of a page puts its instructions back for the rest of the boot,
      so the functions of that page are not watched after it. The engine maps guest memory in
      16 KiB pages, so a read of another 4 KiB page of the same 16 KiB drops them too.
    - A function that ran only during the services' start, before the snapshot that every run
      starts from, is reached only by a run that starts the service again. Blnk's `metrics.Init`
      shows as reached only under faults for that reason.
    - A function that the compiler copied into every caller has no tile. Go's inline tree and
      DWARF's inlined calls are not read for it.
    - The first run of each engine reads all of guest RAM to find the program's pages, about
      0.4 s for 1.5 GiB. A restore of a snapshot in the middle of a run (the shrinks from
      snapshots, the state search) maps guest RAM again and leaves the pages readable.
    - `stats.json` has no measure of the functions reached, `exploration.json` has no list of
      them, and `hydo report --html` has no section. The page draws its own curve.
    - The page was checked with a headless browser's screenshots and by hand, not by a test that
      clicks it. It reads `events.jsonl` again from the last whole line, so a stream that a
      merge (`hydo explore --merge`) wrote is read as one.
    - The flow of M397 is the tree of first callers. Without a static call graph, calls that no
      run made are not drawn. A one-shot stop names one caller per run. An inlined function has
      no node, and a tail call names the caller's caller. The call graph's direct edges are arm64
      `bl` and `b` only: a call through an interface, a closure or a function value has none, and
      an x86_64 program has none. Its partition gives a column at most its height, so on Blnk 542
      boxes are at least 3 pixels in both directions, against 1,029 tiles of the code map. Only HTTP routes that write (and POST
      routes that read) name roots, so a GET handler hangs under the middleware that first called
      it. Queue consumers are named only by the library that called them.
202. What the walk's reload check, second account, and time zones left (M396, tentative number):
    - The reload check opens a second page and compares texts. It does not compare a page with
      the server's own answers. It does not reload the walk's own page, so a state that only that
      page's memory holds after a reload is not judged. A page that changes by itself, such as a
      feed that polls, can differ from a fresh load for longer than its wait. Vikunja's manifest
      leaves out a task that was just marked done with `ignore`.
    - The second account runs in the same walker process, and its actions are interleaved one by
      one. Two tabs of one account, live updates without a reload, and a replay of one account's
      write requests with the other's session are not built.
    - The checks of two accounts know an object's account and what is shared from the paths and
      the answers. A share that no path names, such as a team or a public link, counts as no
      share. So does an object inside a shared one that its answer does not name. `second.shares`
      must name such writes, and only the first account shares.
    - `no_lost_update` judges writes within one step, and needs the other account's read of the
      object before the change. A write that sends only the changed fields is never a finding.
    - `zones_agree` compares the local times in each browser's zone. A server that keeps a
      floating date in UTC and shows it in UTC everywhere fails it, although its users see one
      date. A way to leave such a field out is not built. A choice relative to now
      in two zones with other dates is left out, and so are the twin's actions that it could not
      repeat. No daylight-saving change was aimed by a clock step.
    - The twin finds the first account's controls by role, name, and row. A control named after the
      account, such as its user menu, is not on the twin's page, and the twin leaves it out.
    - The Vikunja candidate (a save of one field sends every field, so it overwrites another
      account's concurrent change of another field) is not reported upstream. Its closest issue is
      the feature request go-vikunja/vikunja#3392 (If-Match on task writes).
    - Only hvx ran the features; the Mac engine and KVM did not. Memos did not run with them.

203. Guided videos of web-app findings (M399, tentative number). What is left:
    - Only hvx ran the walks with full-size frames; the Mac engine and KVM did not. The videos
      were made on this Mac with Google Chrome 158; no Linux host made one.
    - The default choice of lines shows the walk's last lines before a power cut. Gitea's walk
      creates the repository in its setup, 12 actions before the cut, so its video needs the
      captions file's `shots:`. A choice by the writes that the failing check names is not built.
    - A boot copies at most 5 MiB of files. Vikunja's five steps left 2 full-size frames and the
      trace of the failing step in the guest. A larger budget for `film: full` needs a measure of
      the agent's channel on each engine.
    - The frames cost guest time, so a walk with `film: full` takes other moments than without it.
      web-shop's schedule of Milestone 258 passed under it, and the proof used another step.
    - The pass after a power cut runs only in a recovery boot. A failure without a cut shows the
      walk's own frames, and a page that only a later visit shows is not opened.
    - A box is drawn for an element the run measured, an error element, or a named text. A
      failure that a page shows without such an element, such as web-shop's order taken 5 times,
      is said in the caption only. The video draws no box around a part of the page that the
      check names in other words.
    - The walk records no keystrokes, so a fill shows the field before and after, not the typing.
    - The copy of full-size frames has no test in hydo-control's tests; only the hvx runs ran it.
    - Gitea's two candidates are reported as go-gitea/gitea#40575 and #40576 (open item 198).
204. Faults that the explorer draws by itself (M401, tentative number). What is left:
    - Only hvx ran them; the Mac engine and KVM did not.
    - The graceful stop sends SIGTERM to every process of the service. Docker sends it to the
      first process of a container. A child process that handles SIGTERM itself can then stop
      in another way than in Docker.
    - The grace period is always 10 s, and hydo reads no `stop_signal` of the service.
    - The reaction `term-<svc>` acts when the host has seen the event's record, 1 to 13 ms of
      guest time after it on hvx. rqlite's window was 50 ms, and every delay of 0 to 20 ms met
      it. A window of a millisecond needs a form at the event's moment, as `kill-now-<svc>` is.
    - The queued writes of rqlite without `wait` are lost when their node is killed or loses its
      power, as documented. A pause or a slow link of the leader loses them too (finding 1's
      path). So the blind exploration of finding 2 left `kill`, `cut` and `powerloss` out
      (`--without`). With them, seed 9's schedule also lost a write to a kill. The shrinker kept
      both faults, because the signature counts the lost writes.
    - The record `walk.setup_acked` counts a setup's writes in each run, and `--setup-faults`
      draws k up to the setup's clicks and key presses. A click that writes nothing makes some
      draws never fire (a note says so). The records reach the console only in a run that reacts
      to the walk.
    - The redirect's id is the last part of its path. Gitea's comment form answers with the
      issue's page, so a comment's word names the issue's number, not the comment.
    - rqlite's finding 3 needs the removed node to start again while the leader still replicates
      the removal entry to it. The blind seed 61 kept five other faults in its shrink, and the
      removal and the power loss alone passed in twenty directed variants. A shrink that keeps the
      moment of a restart when it drops a fault is not built.
    - In six blind schedules a running rqlite node that `J=` removed, and that the removal command
      restarted 30 s later, never joined again either. That 30 s is longer than the window that
      Milestone 369 described, and why the node still heard the leader was not traced.
    - Some kinds of `J=` did not run: a removal of several members at once, and a member that
      another command adds in the meantime. Nor did an `add:` of rqlite: it has no such command,
      because a removed node joins again by itself.
    - The rqlite variant `rqlite/faults/` is not in `hydo/onboard/recorded.json`, and its client
      is shared with `rqlite/hydo/`, whose image gets new bytes when it is built again.
    - With two workers of 4,096 MiB, the first Gitea exploration ended with SIGPIPE (exit status
      141) after 2 minutes, as in open item 200. The machine had about 13 GB free beside other
      sessions. One worker ran it.
205. Onboarding without a hand-written client (M402, tentative number). What is left:
    - Only hvx ran it. The Mac engine and KVM did not. Both releases ship `guest/hydo-drive` since
      0.10.0.
    - AMQP, NSQ and etcd have no driver. Since M427 HTTP with a sign-in, the Redis protocol,
      NATS JetStream, S3, Kafka and SQL (through `hydo sql-gen`) have one; open item 229 has
      what those lack.
    - The client writes plain items. It has no administration commands but `SAVE` (no
      `BGSAVE`, no `EVAL`, no index swaps), no operator's actions (failovers, slot moves), and no
      cluster formation, so Garnet's findings were not tried.
    - The OpenAPI path reads version 3.0 and 3.1 only, and takes one collection: the first `PUT`
      of `<collection>/{x}` with a `GET`, else the first `POST` with a `GET` by id. A body field
      whose schema has a `format` gets the schema's example or a number, which a server may
      refuse. No proof ran an OpenAPI description: none of the four systems has one.
    - The write routes give a guessed body and a read at `<path>/{id}`; the trial write of
      `hydo-drive init` says when the guess is wrong. ntfy's routes are regular expressions, which
      the scan does not read, so its plan needed five lines by hand.
    - A plan with the system's own ids (`sid json`) keeps the map from a client's id to the
      system's in `$HYDO_OUTCOMES` lines `<id>~<system id> ack`. An item whose answer had no id
      is unknown, not acknowledged.
    - The read-back waits `settle` seconds (60, or 120 for an API that indexes later) for a
      missing item. A system that applies writes later than that gives a false loss.
    - ntfy's candidate (a power cut loses the last acknowledged message with a cache file) was
      not traced in a run; the cause is read from go-sqlite3's default. Nothing was posted.
    - The proofs ran the first exploration only, without shrinks. `hydo shrink` was not run on
      their problems.
206. What the example `weaviate` left (M403, tentative number):
    - Finding 1 (an empty `proplengths` after a power loss) is posted as weaviate/weaviate#14107
      (2026-11-30). It was replayed twice from a clean clone of `efb1bb64` with the 0.9.0 release. The older
      #5268 (a panic on the same file state in 1.19) has no reproduction. Finding 2 is a clock
      effect of the documented behaviour, not posted.
    - Finding 3 first ran with a whole-guest clock step of 60 s. Its follow-up uses
      `skew/hydo.yaml` and `seq=replace`. There the re-insert is lost with two nodes' clocks 20
      ms apart and one cut link. A skew of 10 ms passes. It is posted as weaviate/weaviate#14110
      (2026-11-30), replayed twice from a clean clone of `d18e299e` with the 0.9.0 release.
    - Not tried for finding 3: a slow replica instead of a cut link, and the KVM engine.
    - A restarted node's readiness check holds the run while a partition is still in place. The
      schedule ends that partition at a later step, so a node that waits to join before it
      serves never becomes ready (seed 32 of the second exploration). The example's readiness check takes
      the gossip port instead.
    - A serial driver runs in 1 of 4 compositions only, so the operator's actions (new
      collections and shards, replica moves) are missing from most schedules.
    - Not run: KVM and the Mac engine, more than three nodes, and `cut` (#13563 is known). Nor
      the scale plan, which Weaviate 1.41.0 refuses (3 to 2). Searches at QUORUM and at ALL
      (#13302 is known), backups, and the vector index's own promises did not run either.
207. What the example `directus` left (M404, tentative number):
    - Finding 1 (stale cached lists after Redis restarts) is not reported upstream. The blind
      explorations did not reach it; only directed runs and the native script did.
    - The walk cannot open a saved item. Directus's list rows are table rows with a click
      handler, not links. So no walk changed a saved item, and no two accounts edited one item.
    - Directus 12 keeps permission rules over rows for its licensed editions, so the example's
      two members share every row, and `explore.second`'s checks of one account's objects did not
      run.
    - The setup's steps find a field by its label or placeholder only. Directus's form fields
      have neither, so the seed job makes the data model and the first objects through the API.
    - The readiness check that `hydo compose` imported from the Compose healthcheck
      (`hydo-oci directus ... wget --spider -q http://localhost:8055/server/ping`) never passed,
      although Directus served at 70 s. Why the loopback address refused was not traced.
    - The Playwright image's Firefox and WebKit, which the walk never starts, take 595 MiB of
      hvx's 4 GiB.
    - While Redis was stopped, every request of Directus waited for ioredis's retries, so the
      walk saved nothing. The second trigger of finding 1, a write during Redis's outage, ran
      only with Docker.
    - Not run: KVM and the Mac engine, uploads (the walk has no file chooser), flows, a second
      Directus instance, and the WebSocket subscriptions.
208. One shrink per problem of a merged exploration (M405, tentative number). What is left:
    - A shrink job that does not end within its job's limit (355 minutes, `timeout 20400`) leaves
      nothing. `hydo shrink` writes a problem's minimal schedule only when its shrink ends. Such a
      problem stays unshrunk in the folded report. A shrink that keeps its best candidate so far
      is not built.
    - Of more than 40 problems and error kinds, the workflow shrinks the first 40.
    - As open item 195 says, the cost of shrinks in `hydo stats` counts only the shrinks that
      the exploration made. So a folded exploration whose parts explored with `--shrink-later`
      shows no cost of shrinks. The times of the shrink jobs are only in `shrinks/<n>/host.txt` and in
      the file `jobs.txt` that `ci/remote-explore.sh` writes.
    - A shrink job's runner has a random CPU vendor. The shrinker keeps a candidate by its
      verdict and signature. But KVM's AMD and Intel hosts differ (open item 102), so a failure
      whose cause depends on the CPU can shrink otherwise on the other vendor. It may also not
      fail there at all. No run showed it.
    - Each part still makes `hydo explore`'s diagnosis replays of its own first four problems,
      and the shrink jobs make none.
    - `hydo ci run --shard` and `hydo ci merge` still shrink in each shard.
    - Garnet's e2 and RocketMQ's e1 explorations of the evidence did not run again. The review
      asked for one minimal schedule of Garnet's finding 2, and for RocketMQ's 14 seeds that did
      not boot to be named as not run. The scripted scenario
      `a_part_that_could_not_run_is_no_failure` stands in for the second.
209. What the three onboarding fixes left (M407, tentative number):
    - The import's port comes from what the Compose project names. A port that only the
      program's own defaults give stays unknown. Pulsar's bookies (3181) get no port, and
      GreptimeDB's datanodes get their healthcheck's 5000 instead of the 3001 that they register
      with the metasrv.
    - The import's readiness check is still a TCP connect to that port, or the Compose
      healthcheck as written. Three cases need a hand-written `ready:`: a port that opens only
      with a quorum (ClickHouse's Keepers), a SQL port that opens only after `cockroach init`,
      and `pg_isready` without `-h` (River).
    - The sizes of `--check` are exact for x86_64 only. The Mac with `guest.root: disk` keeps the
      estimate of Milestone 338. An image's tree is read member by member only when the disk is
      within a tenth of 4,096 MiB. For RocketMQ's image that took 4.2 s with a release build.
    - A run with a power cut whose fault found no primary still ends with the ERROR at the cut,
      because the recovery boot does not carry the fault. None of the three runs of the evidence
      ran again with this tree.
210. The test client on its own partition (M409, tentative number). What is left:
    - An arm64 image whose root is on its disk (`guest.root: disk`, the default with
      `browser:`) is refused with `client.partition: true`. Its client would need a partition
      of the Mac's disk, which the helper VM of the Mac release formats.
    - A new, removed, or renamed command or check can build every part. The compiled manifest in
      the root (`manifest.sh`) names each `eventually` and `finally` command by its place in the
      command list (the composer's invariants `compose.sh end <n>`), and it holds the checks'
      header settings. Moving those lines to the client partition would make such a change quick
      too.
    - A client change still moves the timing of every run on the image, so a saved schedule can
      pass afterwards (the Redpanda onboarding's friction 7). A diagnostic program that runs in
      a replay without changing the run is not built.
    - No onboarded example uses the key yet: each one that opts in changes its image and its
      recorded values (open item 105).
    - The KVM engine boots the same x86_64 image, and no run on KVM was made.
    - The key of the system part hashes the tools of every `HYDO_*` input. The test
      `client::tests::every_input_is_in_the_key` fails when an input is added without it.
211. Each service's resources at its exit and at the verdict (M406, tentative number;
    `docs/design/resource-account.md`). What is left:
    - No KVM run was made: the build machine did not answer, and GitHub's runners need a pushed
      branch. The four KVM kernels' layouts (`<kernel>.btf`) hold every member the reading
      needs, with and without SMP, and their maps have `super_blocks`.
    - The Mac engine writes the dump since M418; what it left is item 219.
    - Since M419 the releases ship the kernels' symbol files (open item 220). An installed hydo
      reads the account on hvx and on the KVM and Mac images of the fingerprint epoch 7.
    - Prometheus's first clean run never filled its file system: the server's preallocation of
      512 MB was refused whole on 488 MiB, and the file system stayed at 2 MiB used. The run's
      warning links the 8 lines of `no space left on device` with the 451 MiB free instead.
    - A process whose output is not its service's log, and whose environment lacks `HYDO_SVC`,
      counts for no service.
    - Counts at chosen stops of a run, to show a growth (the evidence's Milestone 2b), are not
      built. Only ext4 file systems are read.
212. Why a failing run differs from a passing one (M412, tentative number;
    `docs/design/explain.md`, "Why: the first difference of the system"). What is left:
    - The logs are read at the end of each run, so a log line has no stop. Part 4 cannot say
      at which stop a service logged a line, and the stacks come at the stop of the events'
      difference, not at a log line's.
    - Since M421 part 4 picks a log's lines that the other log never has by the objects that
      the other run's own lines name (`--lines N`). A unit test proves the pick on RabbitMQ's
      lines as the report of M412 quotes them. No replay of the RabbitMQ runs ran it, because
      their run folders are gone.
    - A run whose guest reboots before the stop gives no logs and no stacks. `hydo inspect`'s
      replay cannot reboot the guest, which Mender's image does.
    - A replay to the stop costs about as long as the run up to there: 100 to 250 s each for
      RabbitMQ and Garnet on a loaded bare-metal machine.
    - The second step of the benchmark's plan is not built. It adds system calls, interrupts,
      VM exits, packets and disk requests, for the gaps of hydo's own engines (part B). So is the
      counterfactual branch that moves or leaves out a fault from a snapshot.
    - The case A8 (rqlite seed 28) was not proven: it fails only on exploration e1's image,
      which is gone. No case ran on KVM.
    - Frames of stripped code are named after a nearby symbol (`_fini` in RabbitMQ's BEAM), and
      .NET's frames have no names (open item 194).
213. What the examples `consul` and `n8n` left (M408, tentative number):
    - Neither candidate is posted. Consul's candidate is a server that never starts after a
      forward clock step of more than 7 days. It needs a step that NTP does not make on a running
      host. Consul's open issue 20722 has the same refusal without a known cause.
    - In the n8n example, a restart of PostgreSQL leaves executions running for good. That
      candidate is posted as n8n-io/n8n#45828 (2026-11-30). Its cause is plain in the code, so it
      has no reproduction without hydo.
    - Consul's servers start during provisioning, so a new server's first seconds did not run: its
      `node-id` is written without an fsync (`agent/nodeid.go:58-63`). hydo has no operator's
      action that replaces a service's data directory during a run.
    - hydo's restart of a service after `K=` or `L=` does not follow the service's `restart:`
      policy while the service starts, as the start at the boot does (MANIFEST.md, "Restart
      policies"). The n8n process exits when its database is down at its start. So a power loss
      of n8n while PostgreSQL was down ended two runs with `ERROR n8n restart failed` (seeds 30
      and 32 of the second exploration). Docker would start n8n again.
    - A regression whose run ends with an error (`ERROR c2 restart failed`) cannot say `expect:
      violation`, so Consul's first regression expects its fingerprint, which moves with any
      change of the image.
    - `n8nio/n8n:2.49.9` has zstd-compressed layers, which hydo-build 0.9.0 refuses; the
      example's `fetch-images.sh` makes them plain with `unzstd-layers.sh`, on x86_64 only. The
      arm64 image and the Mac engine did not run.
    - n8n ran in the regular execution mode only. The queue mode (Redis and workers), several
      mains, the Code node's task runners, and other triggers (schedules, forms) did not run.
    - Not run: KVM and the Mac engine, and `clock: own` (Consul measures its timeouts on Go's
      monotonic clock, and n8n is one process). Nor Consul's catalog, health checks, ACLs, or
      client agents, nor a Consul datacenter of five servers.
214. What the two fixes of the n8n onboarding left (M413, tentative number):
    - The n8n example's `hydo/fetch-images.sh` still runs `hydo/unzstd-layers.sh`. The example is
      on its own branch; once it is merged, the workaround can go.
    - The zstd decoder does not check a frame's own checksum. The layer's `diff_id` is checked
      instead, as for a gzip layer. Only x86_64 images with zstd layers were built; the arm64
      build on the Mac was not run.
    - Two kinds of start still do not follow the policy during the readiness check: the members
      of a group with `restart: together`, and the start of a new version by `U=`.
    - A restart that the policy takes over after a fault does not count toward `on-failure:<max>`;
      the supervisor counts only its own restarts.
215. What the examples `kafka` and `mattermost` left (M414, tentative number):
    - Closed by M420 (tentative number). These were the group's members, the restart during a
      fault of the database, the host out of memory with the exit status 141, and the output of
      every command. Milestone 413 had fixed the restart; the campaign's build predated it. Open
      item 221 has what M420 left.
    - Not run on Kafka: `clock: own` per node, the dynamic controller quorum, membership changes
      (`J=`), consumer groups of KIP-848, and a consumer that reads and writes in one transaction.
    - Not run on Mattermost: its plugins, several servers (Enterprise), the read states of
      collapsed threads, and retried posts with the same `pending_post_id`. KVM and the Mac
      engine did not run; Mattermost's image is for amd64 only.
216. What the run's faults file for the checks left (M415, tentative number):
    - The file lists the faults that the host controller makes. It does not list the faults of
      the engine's data disk (`disk=`, `torn=`, `mis=`, `lse=`, `hang=`), the protocol faults of
      fakes and proxies (`H=`), freezes (`F=`) or BUGGIFY (`B=`). A cut that the engine makes at a
      disk flush (`cf=`) gets a `cut disk` line without its `before` times.
    - A reboot that the guest asks for (`guest.reboot`) does not carry the lines: the new boot's
      file starts empty.
    - The restarts of a restart policy's supervisor are not in the file; the heal's restarts are.
    - Only the Prometheus example reads the file. The clients of Valkey, Iggy, Temporal, and Dragonfly
      still write their own clock marks into `$HYDO_ACKED`; each can read `clock` lines instead.
    - The messages check (`type: messages`) still finds the clock steps by their `fault.clock_*`
      assertion records. It could read the `HYDO-FAULT` lines and their times instead.
    - Only hvx ran the converted example. KVM and the Mac engine ran only the controller's tests.
218. What the examples `scylladb` and `outline` left (M417, tentative number):
    - ScyllaDB's finding 1, an applied lightweight transaction missing on two of three replicas
      after a power cut, has no cause yet. It needs a node's restart, packet loss on that node,
      and the power cut, around an operator's repair (`storage_service/tablets/repair`). The
      next steps are two. Read the first boot's logs of every node between the transaction and
      the cut with `hydo inspect` before the cut. Run the schedule with `tablets=off`.
    - hvx's guest CPU at `guest.cpu: v3` does not list PCLMULQDQ, so ScyllaDB's image runs only
      with its start-up check patched out (`scylladb/hydo/patch-scylla.sh`). A CPU level that
      lists PCLMULQDQ and AES-NI, which the host's processor has, would run the image as it is.
    - `scylla` ended with a segmentation fault at its start in 2 of 3 nodes' first starts of two
      runs, and `scylladb/hydo/scylla-start.sh` starts it again. It is not judged. The binary
      has no symbols, and no node log read after `fs.aio-max-nr` was raised shows the crash.
    - Not run: a second blind round of ScyllaDB, because the first ended after 11 schedules. Also
      not run: KVM, the Mac engine, Outline's browser walk and its collaborative editor, and
      ScyllaDB with `commitlog_sync: periodic` or with vnodes.
219. Thread stacks and the resource account on the Mac engine (M418, tentative number;
    `docs/design/inspect-stacks.md`, `docs/design/resource-account.md`). What is left:
    - Since M419 the Mac release ships `<kernel>.System.map` and `<kernel>.btf` beside
      `Image-explore-io`, `Image-explore-netns-io` and `Image-explore-containers-io` in
      `hv/hvm/explore/out/` (open item 220). Every Mac run of an epoch-7 image of an installed
      hydo now takes the resource account by default.
    - The kernels of older epochs (`Image-explore`, `Image-explore-cg`, the `-netns` and
      `-containers` kernels without `-io`) have no such files.
    - The debug build's symbols differ from the pinned build's in a block of `.init.data`:
      237 lines for `Image-explore-io`, 212 for `Image-explore-netns-io` and 213 for
      `Image-explore-containers-io`. The kept map is the pinned build's own, and the layouts do
      not depend on it. No run read `Image-explore-containers-io` with its files; only its
      layouts were read.
    - Since M419 a second build of the three kernels gave the same Images, maps, and `.btf`
      files (docs/BUILD-PINS.md, "The guest kernels' symbol files in the releases").
    - A dump writes the guest's whole RAM, and on the Mac one dump took about a second. So
      `--check-run --every 10` of a run of 3,858 stops took about two minutes.
    - A frame of a shared library (Redis's glibc) is not named, as on hvx. A leaf function's
      caller is taken from x30, and a call within the same function can fool that rule. Without
      the library's symbols, an x30 within 256 bytes before the program counter counts as the
      function's own call.
220. The guest kernels' symbol files in the releases (M419, tentative number; docs/BUILD-PINS.md
    "The guest kernels' symbol files in the releases"). What is left:
    - The Linux release builds from `~/hydo-rel040-assets` on the bare-metal machine with
      `HYDO_ASSETS_FROM`. That folder does not hold the 9 new Linux files yet, because 0.10.0
      builds from it and its `assets.sha256` does not name them. Before the first release with
      M419, copy the 9 files from `~/hydo-m419-symbols/linux/` into its `guest/`. Without them
      the release build stops at the check of the assets.
    - The Mac release needs `HYDO_KERNEL_SYMBOLS` once, to copy the 6 Mac files into
      `hydo/dist/mac/assets/`. They are in `~/hydo-m419-symbols/mac/` on the bare-metal machine.
    - No KVM run of an installed release with the files was made. The bare-metal machine runs no
      KVM. The KVM runners of the next release are the first such runs.
    - The KVM and Mac kernels of the fingerprint epochs 6 and before have no symbol files, so
      runs of their images have no stacks and no resource account.
221. What the four fixes of the Kafka and Mattermost gaps left (M420, tentative number):
    - Peers that wait for each other start late. The first member uses up its readiness limit
      alone first, and `hydo build --check` gives no hint for such a group. The fallback ran on
      the scripted agent only, not on Kafka's image without `restart: together`.
    - Closed by Milestone 518 (tentative number). A restart's readiness check waits while its
      database is paused, down, or cut off by a fault that drops packets. Item 296 keeps the
      rest.
    - The host's lack of memory is known only from the hvx engine's `(os error 12)` lines; the Mac
      and KVM engines give no such verdict. No real run showed the new verdict, because the
      shared machine's memory was not exhausted on purpose.
    - The command outputs are kept for composed commands only, not for a plain `workload.run` or
      for checks that pass.
223. What the fixes of campaign E's gaps left (M422, tentative number):
    - hvx's and KVM's guest CPU lists PCLMULQDQ and AES-NI at no `guest.cpu` level, although the
      bare-metal machine's processor has both. ScyllaDB's image runs only with its start-up check
      patched out (item 218). A level `v3` with both, or a new level, needs the module's CPUID
      and KVM's table, and it is opt-in so that no recorded value moves.
    - The four saved schedules of composed plans with a reaction `:cut` were found while the cut
      came at the end of the composition (M422). Each was run again on hvx with the cut on
      time, twice, and each finding holds. Kvrocks's and Garage's schedules and Meilisearch's
      `payload-lost-at-a-power-cut.schedule` keep their schedules with new fingerprints.
      Meilisearch's `swap-runs-twice-after-a-crash.schedule` showed only the payload loss, so it
      now holds `disk=none | run A=meili.swap_acked@30+34:cut`. The examples' `RESULTS.md`
      files record the values. Still open: the reaction grids of the explorations of composed
      plans ran with the late cut too. Examples are Kvrocks's grid r3 (`--reactive-at
      kvrocks.failover_done`, 14 of 30) and Garage's grids e2 and e4. Their counts in
      `RESULTS.md` and in the strategies guide wait for a new run.
    - The diagnosis names a missing CPU feature only when the process's output names it. hydo
      does not read the instruction at the faulting address.
    - Item 218 keeps ScyllaDB's finding 1, its segmentation faults at start, and the memory of the
      shared host. Its reaction cut and the SIGILL wording are closed by M422.
224. SIGPIPE on macOS (M420, found by the full CI tier of the 0.11.0 release). macOS sends the
    SIGPIPE of a write to a pipe whose reader has ended to the process, not to the thread that
    wrote. So the thread mask of `quiet_sigpipe` (`hydo/crates/hydo-engine/src/link.rs`) stops
    the signal on Linux only. On a Mac, a write to an engine program that has ended can still end
    `hydo` with exit status 141, as before M420; no Mac run showed it yet. The test
    `link::tests::a_send_to_an_ended_engine_fails_without_sigpipe` sets the signal's default
    action. On GitHub's macOS runner another thread of the test program took the signal, and the
    program ended. Since 0.11.0 the test runs on Linux only. A fix for the Mac is
    `fcntl(F_SETNOSIGPIPE)` on the engine program's stdin.
225. What the examples `immich` and `paperless` left (M423, tentative number):
    - Paperless-ngx's image starts s6-overlay's `/init`, which must be process 1. Such an image
      cannot run as one service. The example runs the container's programs as three
      services of one image. Their commands are copied from the image's s6 scripts, and a later
      image can change them without a sign. M424 (tentative number) documents the split in
      `hydo guide services` and says why; item 226 keeps the process 1.
    - Closed by M424 (tentative number): `K=<service>@<step>+<n>:term` and `term-<svc>` send
      SIGTERM to the service's main process only, as `docker stop` does. Before, every process
      of the service got it, also a Celery worker's pool child.
    - Closed by M424: `hydo build --check` warns about image services. It names the keys of a
      top-level `env:` that a service lacks. It names a folder that the image declares as a
      volume or makes writable for all, outside the mounts (Immich's `/etc/postgresql`). It
      names a PostgreSQL storage smaller than `max_wal_size`. A storage needs at least 40 MiB, which the check refuses
      before the build. Item 226 has what the warnings do not see.
    - Partly closed by M424: the run directory keeps the output of the `eventually_` and
      `finally_` commands, of each check, and of a failing `first_` command. The output of a
      `first_` command that succeeds and of a check's `final:` read-back stay in the guest
      (item 226).
    - Paperless's finding 1: the permanent loss of the task that runs at the worker's kill rests
      on runs with an earlier client. Three kills with a clock step of 3,700 s hit no running
      consumption. A kill during a long consumption, then a clock step, would confirm it.
    - Not run: KVM, the Mac engine, Immich with its machine-learning service, and Paperless with
      OCR of scanned PDFs and with its folder consumer. On Immich the reaction's power cut right
      after a permanent delete came after the workload's last step.
226. What M424 (tentative number) left of item 225:
    - Docker's `/dev/shm` comes from a mount only, until the next fingerprint epoch.
    - The launcher's own `/dev/shm` moves the bytes of every image with an image service. Until
      then, the check names the services without one.
    - Done at epoch 8 by Milestone 447 (tentative number): an image built at the fingerprint
      epoch 8 gets the launcher's own `/dev/shm`, and the check has nothing to name.
    - An image whose supervisor must be process 1 (s6-overlay's `/init`) needs a PID namespace
      of its own. Only the guest kernels for containers have PID namespaces. hvx's guest kernel
      was not checked. Such an image still runs as one service per program.
    - The output of a `first_` command that succeeds is not kept. Nor is the output of a check's
      `final:` read-back. The host does not read them. A read would change every fingerprint of
      a plan with them. An opt-in key could read them.
    - The read-only root warning sees the image's `VOLUME` and its build's `chmod` and
      `install -m` only, not what an entrypoint script writes. The WAL warning takes
      PostgreSQL's default of 1 GiB when the command sets none. Immich's image sets 5 GB.
    - An upgrade's stop (`U=`) still sends SIGTERM to the service's whole tree.
    - `ready:` for a service without a port (Paperless's worker asks Celery's `inspect ping`,
      and its scheduler's is `true`) has no helper.
227. What the examples `plane` and `nocodb` left (M425, tentative number):
    - The guest has no DNS server. A lookup of a name that `/etc/hosts` lacks waits for the
      resolver's timeout (5 s with musl), where Docker's embedded DNS server answers at once.
      Plane's RabbitMQ took 5 s for every AMQP handshake until its Erlang looked names up in
      `/etc/hosts` only, and the diagnosis named only the client's `timed out`. Another image may
      need the same, and nothing says so. Closed by M431 (tentative number): `guest.resolv_conf`,
      the default from the fingerprint epoch 8.
    - `hydo-oci` runs a readiness probe as root. RabbitMQ's first probe made the Erlang cookie
      as root before the server did, and the server stopped with `eacces`. The probe of the
      example runs through `su-exec`. Closed by M431: `guest.ready_as_user`, the default from
      the fingerprint epoch 8.
    - The `acked_outcome` claim judges only acknowledged writes. A create whose answer was not
      certain may have made its record or not, but never two; Plane needed its own final check
      (`final_unique`) to judge it. A claim "at most one effect per key" would cover it. Closed
      by M431: the claim `effects: at-most-one`.
    - The output of the setup and of the final command is still not kept (item 225).
    - `hydo repro --regressions` leaves out a regression whose build parameters differ from the
      image's. Plane's folder needs two builds for its four regressions. Closed by M431: the
      replay takes the build in a folder `params-...` beside the image and names the command
      that makes it.
    - Plane's finding 3: a rewritten file of a writable root stayed unwritten for at least 100 s
      of guest time under `disk=cut`, longer than Linux's 30 s writeback age. Why is not known.
    - Both folders set no restart policy, while Plane's Compose file restarts every service
      (`condition: any`) and NocoDB's has `restart: unless-stopped`. NocoDB's exploration seed 25
      failed only for that: a start race that the policy retries. The folders keep their recorded
      values; adding the policies moves them.
    - Not run: KVM, the Mac engine, Plane with its web app, live server and MinIO (file
      uploads), and NocoDB with S3 storage or another data source than its PostgreSQL.
228. What the examples `plausible` and `authentik` left (M426, tentative number):
    - authentik's entrypoint `ak` is a Rust program with AWS-LC in FIPS mode. It stops in the
      guest when its CPU jitter entropy test fails, as Go programs in FIPS mode do. `hydo guide
      hazards` names only Go. The example runs the Python programs that `ak` starts, without
      `ak`'s proxy, its static files, and its embedded outpost (open item 230 has the hvx change
      this needs). The Mac and KVM engines were not tried.
    - Milestone 428 closes the parent's signal (`own_parent:`), Compose's `ulimits:`, and the
      logs of a failed run (`guest.violation_logs`, `hydo inspect logs` from the end). The two
      examples do not use these keys yet: authentik's services still run under their shell
      scripts, and Plausible's ClickHouse has no `ulimits:`.
    - Plausible's finding 1: a kill of ClickHouse for 5 rounds passed once, when the flush
      waited in the connection pool's queue until ClickHouse was back. Which downtimes lose
      events depends on where the flush tick falls. The regressions use a graceful stop of 10
      rounds, a pause of ClickHouse of 25 s, and a pause of Plausible of 7 rounds.
    - Not run: the Mac engine, KVM, Plausible's session counts (visits, bounce rate), and
      authentik's flows, sessions, outposts, and LDAP or SCIM syncs.
229. What the drivers of `hydo onboard --auto` left (M427, tentative number):
    - Only hvx ran the new drivers. The Mac engine and KVM did not, and the arm64 `hydo-drive`
      was built but not run.
    - The Kafka driver reads back with Fetch at the acknowledged offset. It joins no consumer
      group, commits no offset, and uses no idempotent or transactional producer. Its topic has
      one partition. A compressed record batch, which a topic's own `compression.type` can make,
      is a read without an answer.
    - The NATS driver has no sign-in (user, token or credentials file), and its read is
      `MSG.GET` of the item's subject, not a consumer with acknowledgements. A NATS server
      without JetStream gets nothing.
    - The S3 driver signs path-style requests without TLS and only for MinIO's image. Garage,
      SeaweedFS and other stores need their keys written into the plan by hand. Objects are
      at most a few KiB, so multipart uploads are not tried.
    - The SQL driver configures one database, with the workloads `set` and `bank`. A password
      given as a file (`POSTGRES_PASSWORD_FILE`, Docker secrets) is not read, and a MySQL root
      without a password in the environment gets nothing.
    - The web apps known by their images are Directus, Paperless-ngx, Immich, n8n, and
      Mattermost. Outline needs an outside sign-in provider or its installation call, and has
      no plan. Another app's sign-in must be written into the plan by hand (`login`, `token`).
    - Closed by M429 (tentative number): the plan's `keep` line gives a later line the id that
      a setup request made, and the Mattermost plan posts in a channel that `init` creates.
    - Partly closed by M429: the plan reads lists and their counts (Directus). It changes a
      channel's header while posts are written and compares its count with its posts
      (Mattermost). It follows a webhook's executions to their end (n8n). Kafka's
      transactions are not driven. Open item 231 has what the new measurement reached.
    - Paperless-ngx does not start: its supervisor, s6-overlay's `/init`, must be process 1.
      The example replaced it with start scripts of its own, and `--auto` has no such step.
    - Closed by M429: Kafka's plan has the line `documented cut`, so a loss of acknowledged
      records after a power cut of the whole guest is the known finding
      `drive.<id>.documented_loss` in `hydo/known-findings.yaml`, not a failure.
    - `minio/minio` is no longer served without a login (Docker Hub and quay.io answered 401
      for every tag on 2026-12-14). Bitnami's legacy image runs as uid 1001 without a passwd
      entry, which Docker puts in the group 0, while hydo's launcher does not; the run needed
      `user: "1001:0"` by hand. Such a fix in the launcher moves fingerprints, so it waits for
      an epoch. Done at epoch 8 by Milestone 447 (tentative number). A user id without a group
      that the image's `/etc/passwd` does not name then runs with the group 0. No Bitnami image
      ran with it.
    - The home mount `dst: "~"` and `/var/tmp` are written by the import only; a hand-written
      manifest without them keeps the read-only root there.
    - `hydo report` printed "-0%" for the share of busy time spent on failures in an
      exploration without failures.
230. What the fixes of campaign H's gaps left (M428, tentative number):
    - AWS-LC's and Go's FIPS modes still cannot start on hvx. Their entropy sources time short
      pieces of work, and each read of the TSC moves the guest's clock by the same step, so the
      sources' health tests fail. A deterministic fix needs a module feature: a TSC read that
      moves by a step drawn from the run's seed, or by the guest's retired branches since the
      last read. Either changes `hvx.c`, so it needs a side module and the full suite. The Mac
      and KVM engines were not tried.
      Fixed by Milestone 454 (tentative number) with `guest.clock_jitter: true`: each read of
      the clock first moves it by a seeded amount (`HVX_VM_TSC_JITTER` on hvx, the clock port on
      KVM). Go's and AWS-LC's FIPS modes start in the example `fips-entropy` on the side module
      `hvxcj` and on KVM (AMD and Intel), each schedule twice with one fingerprint. The main
      module does not have the flag yet, and the Mac engine has no answer (open item 255).
    - `own_parent:` and `guest.violation_logs` are on by default from the fingerprint epoch 8
      only. Before it, a project sets them in its manifest. `hydo compose` does not write
      `own_parent: true`. Done at epoch 8 by Milestone 447 (tentative number): both are on
      for an image built at the fingerprint epoch 8, so `hydo compose` needs to write nothing.
    - A program that sends its parent a stop signal (SIGTERM) stops itself with `own_parent:`,
      because the parent passes the signal on. In a container, process 1 decides that.
    - A service of the guest's own root (`cmd:`) has no `own_parent:`; its `cmd:` can keep a
      shell as the program's parent.
    - With `own_parent:` the resource account (`result.json` `resources`) names busybox as a
      service's program, because it names the service's main process. authentik's worker read
      `/oci/server/.hydo/busybox` in the run with graceful stops.
    - `guest.violation_logs` keeps each service's output (`/tmp/hydo/<service>.log`), not the
      files of its `logs:` key, and not its log from before its last restart.
231. What the operations of `hydo onboard --auto` left (M429, tentative number):
    - Only hvx ran them. The Mac engine and KVM did not, and the arm64 `hydo-drive` was built
      but not run.
      Proved on the Mac by Milestone 440 (tentative number): `--auto` on the Directus example's
      Compose file ran the arm64 `hydo-drive` (`8b1669d5…`). The run without faults passed with
      18 acknowledged items read back, and none of 20 schedules failed, as on hvx. The run
      without faults first stopped, because the import's `guest.ram_mib` leaves out the Mac's
      root in RAM (open item 241). KVM did not run them.
      Proved on KVM by Milestone 451 (tentative number), on a GitHub runner with an AMD EPYC
      9V45. `--auto` on the same Compose file passed its run without faults with 18
      acknowledged items read back. None of 10 schedules failed, 7 minutes from the start.
    - Directus's stale lists were not reached: 0 of 20 schedules, and four directed runs with a
      restart of Redis or a power cut passed. In one of them Directus acknowledged an item while
      Redis was down, after Redis's last `SAVE`, and the list after Redis's restart showed it.
      Why the generated client does not meet the stale answers that the example's walk met is
      not known. The plan's Redis resource sends `SAVE` after each of its writes, so Redis's
      snapshot is newer than the example's periodic one.
    - Kafka's transactions are not driven: no transactional producer and no check of the last
      stable offset. The example's held result also needs a corrupted index (`G=`), and the
      import's `faults:` has no corruption.
    - The lists are judged at the end only, after the read of each item. A stale list that a
      later write purges during the workload is not seen. A list is one page: the plan's path
      must ask for all items (Directus's `limit=-1`), and a children's list that fills its page
      (`per_page=`, `limit=`, `page_size=`) is not judged.
    - Mattermost's aggregate is compared after the workload. With more than 200 posts in its
      channel the children's list fills its page, and the run judges nothing.
    - The children that `hydo-drive patch` writes beside its updates are not in the messages
      history, so their loss is not judged; the aggregate counts them.
    - A documented loss excuses every acknowledged item that is gone after that fault, also one
      that a bug of the system lost in the same run. Every resource's documented loss has one
      finding key, because the explorer replaces numbers with `#`.
    - The documented losses that the generator knows are Kafka's (without
      `log.flush.interval.messages=1`) and Redis's `appendfsync everysec`. Redis without the
      append-only file still acknowledges with `SAVE`.
    - Jobs come from the n8n plan only. The OpenAPI path proposes no job for a `202` answer with
      a status endpoint.
    - Milestone 432 (tentative number): a Redis-compatible store that a known web app names in
      its environment gets no workload of its own. A Redis that Directus names no longer gets a
      `SAVE` after each write of the plan. Directus's stale lists were not tried again. Mastodon and
      Strapi, which that milestone added, ran on hvx only (open item 234).
232. What the examples `mastodon` and `strapi` left (M430, tentative number):
    - `hydo rules scan --kind writes` reads no Ruby on Rails routes (`config/routes.rb`), and
      Strapi's content API comes from routers that `createCoreRouter` makes at run time. So
      `hydo onboard --auto` gave neither web app a resource. The plan for Mastodon drove only
      Redis and PostgreSQL directly, and the plan for Strapi only PostgreSQL. A known web app
      needs a sign-in that the plan can make. Mastodon's API needs an access token, which only
      a Rails console or the sign-in flow of an app creates.
      Partly closed by Milestone 432 (tentative number): the scan reads Rails's routes files.
      `--auto` drives Mastodon with a token that `rails runner` makes in its image, and Strapi
      through its content types and its upload route. Open item 234 has what they reached.
    - `hydo build --check` warns about a directory that an image's build made writable for every
      user (`/usr/local/bundle`). It does not warn about a directory that the image's user owns
      and writes at its start (Mastodon's `/opt/mastodon/tmp`, where Sidekiq writes a marker). The
      `--auto` folder's Sidekiq stopped with `Errno::EROFS` in the run without faults.
      Closed by Milestone 432: the check warns about a folder that a build step gives to the
      service's user (`chown`), and `--auto` adds a tmpfs there. A run without faults that
      fails on the read-only root names each folder with its mount line.
    - `writable: true` on an image with about 96,000 files (Strapi's `node_modules`) fails the
      build in `mke2fs` with "Could not allocate inode": the writable layer's file system is
      sized by bytes. `hydo build --check` says nothing about the number of files.
      Closed by Milestone 432 for x86_64 images: a failed `mke2fs` of a tree runs once more with
      an inode count from the tree. Open item 234 has what is left.
    - A `tmpfs` mount at `/tmp` is refused with a message that lists `/tmp` among the paths
      that are not allowed, without saying what to use instead. Milestone 431 (tentative
      number) allows a tmpfs or a volume on `/tmp`; Milestone 432 left this to it.
    - A project without a published image (Strapi) needs Docker for `hydo compose` to build
      it; the bare-metal machine has none, so the example builds its image by hand
      (`mkimage.py`).
    - The check `sql_set` that `--auto` generates reads PostgreSQL once at the end. After a
      kill of PostgreSQL near the end it stopped 4 of 20 Strapi schedules with an error ("the
      database system is starting up") instead of waiting for the recovery. Closed by
      Milestone 432: the final SQL checks ask again for up to 180 s while the database does not
      answer.
    - Mastodon's eventually_ checks wait their whole deadline in every schedule that has a
      known finding, which made an exploration of 20 schedules take about an hour.
      `--known-findings` keeps the explorer from running such a schedule again, but not the
      wait. A `final_` check of its own for the finding avoided it. Partly closed by
      Milestone 432: a check that prints `HYDO-DECIDED` ends its wait, and with
      `--known-findings` the check of a known finding waits 60 s after its anchor. Open item 234
      has the measurement and what is left.
    - Mastodon's `eventually_counters` fails after a documented loss of Sidekiq's jobs (a power
      cut, a kill of Redis or of Sidekiq), because a lost `RemovalWorker` job leaves the deleted
      status in `statuses_count` and `replies_count`. It should leave those runs out, as
      `eventually_home` does. Closed by Milestone 432: the check leaves out the runs with such a
      fault.
    - Not tried: the Mac engine and KVM; federation between two Mastodon servers; Strapi's
      locales and relations; Mastodon's media uploads (30 per 30 minutes per user).
233. What the fixes of campaign G's gaps left (M431, tentative number):
    - The examples `plane` and `nocodb` keep their recorded values. So Plane still has its
      workarounds: `ERL_INETRC`, the readiness check through `su-exec`, and its own check
      `final_unique` beside `acked_outcome`. At the fingerprint epoch 8 the first two can go,
      and `final_unique` can become the claim `effects: at-most-one`, when `pnc readback` writes
      the counts in `f=`. Milestone 447 (tentative number) raised the epoch to 8 and left the
      example as it is. A change of the example needs a run of Plane at epoch 8. Its images take
      several GB, which the bare-metal machine's free disk did not hold beside the milestone's
      builds. The check through `su-exec` also needs `user: rabbitmq` (the next bullet), which
      changes how RabbitMQ's entrypoint starts. Both belong to the re-recording pass of the
      example's own values.
    - `guest.ready_as_user` takes the service's user from `user:` or the image's `User`.
      RabbitMQ's image runs as root and its entrypoint drops to `rabbitmq`, so its check still
      runs as root unless the manifest sets `user: rabbitmq`. Docker runs that check as root too,
      and its first check comes after the interval, when the server has made its cookie. hydo's
      first check comes at once.
    - A service name with a hyphen is still refused. `aliases:` keeps the Compose name in the
      default `/etc/hosts`, and the refusal names it. Accepting the name itself needs a quoting
      in fault tokens, where `-` has a meaning, and in the image's `manifest.sh`.
    - `hydo repro --regressions` does not build the image of other build parameters. It finds it
      only in a folder `params-...` beside the image, as its `SKIP` line says to build it.
    - The Rust SDK's `Item::effect` writes `f=1` or `f=0` only. A client that counts records
      writes `f=<count>` itself.
    - Only hvx ran the new keys. The Mac engine and KVM did not, and nothing ran glibc's or Go's
      resolver with `timeout:0`; their waits of at most 1 s come from their sources.
      Proved on the Mac by Milestone 440 (tentative number). Redis from its Debian image and its
      Alpine image ran with `own_parent:`, `ulimits:`, `aliases:`, a tmpfs on `/tmp`, `guest.ready_as_user`,
      `guest.resolv_conf`, `guest.faults_file` and `guest.violation_logs`. With
      `guest.resolv_conf` a lookup of a missing name took 0 s in musl's and in glibc's
      resolver. Without it musl's took 20 s. Go's resolver and KVM did not run.
      Proved on KVM by Milestone 451 (tentative number), on GitHub's runners with an AMD EPYC
      7763 and an Intel Xeon 6975P-C, each schedule twice the same. The check printed
      `parent=busybox parent_uid=999 nofile=12345/23456 ready_uid=999 tmp=tmpfs`, lookups of a
      missing name of 0 s in musl's and in glibc's resolver, and the alias in `/etc/hosts`. Go's
      resolver did not run.
234. What the fixes of campaign I's gaps left (M432, tentative number):
    - Only hvx ran the new plans. The Mac engine and KVM did not.
      Proved on the Mac by Milestone 440 (tentative number) for Mastodon's plan: the user made
      through `rails runner`, the replies and the thread's count. The run without faults, a kill
      of the web service and a power cut passed, each twice with one fingerprint, after a person
      raised `guest.ram_mib` (open item 241). Strapi's plan and an exploration did not run on
      the Mac, and KVM ran neither.
    - Mastodon's favourite findings were not reached: the plan has no favourite, unfavourite or
      second user. Its run found a `replies_count` of 18 with 22 replies after a power cut
      (seed 12), which was not judged further. The example found that `Status#increment_count!`
      loses counts under concurrency, and a power cut was in the same run. Under hvx Mastodon
      answered slowly. 15 of 33 writes of the run without faults timed out. 4 schedules failed
      `drive_serves` because the web service took more than 180 s after the heal. The
      exploration of 20 seeds took 89 minutes. 5 schedules stopped with `ERROR streaming restart
      failed` after a power cut, and one with `service cannot recover (committed data
      unrecoverable) (web)`; neither was investigated.
    - Strapi's plan writes through the administrator's content manager and upload route, signed in as the
      first administrator. The content API (`/api/<plural>`) and its API tokens are not driven,
      and only the first collection type is written. Relations, components, media fields and
      locales are left out of the body.
    - A Strapi image is built with Docker. Without Docker `--auto` still stops at the images, and
      a person places the image under the import's name.
    - The Rails scan reads the routes files' plain forms. Routes made in Ruby code are left out:
      loops, `concerns:` with their routes, constraints that a method computes, and engines
      mounted with `mount`. A Rails app without a known image still needs a sign-in written
      into the plan by hand.
    - Mastodon's `ALTERNATE_DOMAINS` gets the service's address because `hydo-drive` cannot set
      the `Host` header. A `Host` line in the plan would need a new `hydo-drive`, a re-pin.
    - A known finding's check stops 60 s after its anchor. A run in which the check would have
      held later counts as the known finding, and a new finding of the same run behind it is not
      reported. `hydo run` of such a schedule waits the whole deadline.
    - The arm64 build makes the data disk empty and copies a writable layer at the first start,
      so a layer with too many files still runs out of inodes there. `hydo build --check` says
      nothing about the number of files.
    - A folder that the image gives to its user gets a tmpfs, so what the program keeps there is
      lost at a restart. A folder of data that must last needs a storage directory by hand.

235. What the examples `rocketchat` and `zulip` left (M433, tentative number):
    - Neither chat server got a resource. For the server of `rocketchat`, the
      write-route scan (`hydo rules scan --kind writes`) reads none of the server's routes, which
      the server declares through its own API object. Closed by Milestone 434 (tentative
      number): the scan reads `API.v1.addRoute`, `API.v1.post` and their chains (328 routes in
      `Rocket.Chat`'s source), and `--auto` knows `Rocket.Chat` by its image.
    - A plan's headers are fixed text. The chat server's API needs a token from a login
      answer. So a resource written by hand cannot sign in either. A sign-in step in
      `hydo-drive` would close it. Closed by Milestone 434: `token json <path> as <Header>`.
    - `writable: true` copies an image's whole tree onto the data disk. The Zulip image's 2,362
      MiB did not fit hvx's 4,096 MiB disk. The example lists each written folder as a tmpfs
      with `copy_up: true` instead, found one failed run at a time. A writable root that keeps only the
      changes would avoid both. Closed by Milestone 434 on hvx: `writable: overlay`. The Mac and
      KVM engines boot their kernels for containers for it, and no run there proved it yet (open
      item 236).
    - The size estimate of `hydo build --check` counts every layer's files, deleted files and
      hard links too. It gave 2,696 MiB for a tree of 2,362 MiB, and 1,810 MiB for 1,586 MiB
      after a layer of deletions. Closed by Milestone 434: on x86_64 the numbers were already the
      trees in blocks of 4 KiB, which the root takes, and the smaller numbers are the files' bytes
      alone. The Mac's estimate now reads the layers' members near the room.
    - Paths can be dropped from an image only by a derived image (`zulip/hydo/slim-image.py`). A
      list of paths to leave out in `hydo.yaml` would do it in the build. Closed by Milestone
      434: `drop:`, and the Zulip example uses it.
    - `Rocket.Chat` 7 and later refuse every message of an unlicensed workspace that cannot reach
      the vendor's cloud (`restricted-workspace`). Nothing in hydo's diagnosis named it. The
      example replaces one file of the image (`rocketchat/hydo/airgap/`). Closed by Milestone
      434: the diagnosis names it with the hint to mount a changed file or give a license.
    - The `Rocket.Chat` checks `counters` and `unread` compare messages by their time `ts` and the
      last read time `ls`. They fail after a backward clock step without a bug (6 of 24 schedules
      of `--strategy process`) and should leave such runs out through `$HYDO_FAULTS`. Closed by
      Milestone 435 (tentative number): after a clock step back, `counters` leaves out only
      `lastMessage` and `unread` is not judged.
    - `Rocket.Chat`'s exploration seed 52 (a power cut and NATS faults) ended with a thread parent
      whose `tcount` is 1 and which has no reply, `fp=3f779f9c2f478184`. Explained by Milestone 441
      (tentative number) as a new candidate (`rocketchat/RESULTS.md`, finding 3). The parent's
      edit overlapped the delete of its one reply. `chat.update` writes back the whole message
      that it read before, with the old `tcount`.
    - Zulip's test client: in exploration seeds 1 and 9 an acknowledged send of a `burst` had no
      final state in the read-back, because the client's outcome file did not say `ack`. The
      messages were stored. Not explained (seed 9 gives `fp=5d6273b1fe708e3a`). Closed by
      Milestone 441: the outcome file was right. The client's history records gave the five
      sends of a burst one process, so the first answer completed the last invocation. The client now writes
      `<command>#<key>`, and so does `Rocket.Chat`'s client.
    - Zulip's exploration covered 24 schedules of `--strategy process` in 95 minutes. They did not
      reach the publish to RabbitMQ after a commit without publisher confirms
      (`zerver/lib/queue.py:126-145`). The 7 schedules that stopped RabbitMQ gracefully, paused
      it or cut its link held `eventually_hooks`. None killed it with SIGKILL during a mention.
    - The saved regression of the MongoDB restart depends on the kill's moment. With the folder
      without `dmrace` the kill in round 13 fails. On the example's own image it passes, and the
      kill in round 12 fails, so the regression uses round 12.

236. What Milestone 434 (tentative number) left of campaign J's gaps:
    - `writable: overlay` ran only on hvx. On the Mac and KVM engines such an image boots the
      kernels for containers, and no run there has proved it. A service with `versions:` cannot
      have it yet, as with `writable: true`.
      Proved on the Mac by Milestone 440 (tentative number), after a fix. Before it, the Mac's
      image booted the default kernel, which has no overlayfs. The service's start stopped with
      status 125. With the fix, Redis kept its data in its overlay root through a kill and a power
      cut, and `drop:` left out two folders. KVM keeps the bug (open item 241).
      Proved on KVM by Milestone 451 (tentative number), after Milestone 443's fix of the kernel
      choice. The image booted the kernel for containers. Redis kept its append-only file in its
      overlay's upper folder through a kill and a power cut, and `drop:` left out both folders.
      Each schedule gave one fingerprint twice on an AMD host and on an Intel host.
    - The room for an overlay's changes is a fixed 256 MiB for each service. A service that
      writes more into its root needs a volume, or a larger `data.size_mib`.
    - The Zulip example with `writable: overlay` failed `eventually_hooks` in the run `disk=none |
      run K=zulip@11+1 C=24`: three acknowledged mentions of the webhook bot never reached it
      (`fp=f0e04cbdbab8eaa3`). Zulip came back after the kill and the power cut. So the overlay
      is not the likely cause, but the run is not explained. Explained by Milestone 441
      (tentative number). The three events waited in RabbitMQ's classic queue, because the
      restarted worker was not consuming yet. The power cut lost the queue's unsynced file. It is
      RabbitMQ's documented behaviour without publisher confirms (`zulip/RESULTS.md`, section "A
      power cut soon after a restart of Zulip").
    - The Zulip example's sections about runs and explorations describe the campaign's setup
      with the slimmed image and tmpfs mounts; they were not run again on the new setup.
    - `hydo onboard --auto` on `Rocket.Chat`'s Compose files wrote a plan that signs in and
      writes through the API, but its run without faults stopped. The Compose files have no
      `depends_on`, so the import starts `rocketchat` first and MongoDB only after it is ready,
      and `rocketchat` exits (`ERROR service start (rocketchat)`). The import also
      leaves `guest.cpu: v3` commented out, which MongoDB 8 needs, and makes the two one-shot
      MongoDB containers into services with a port check. Docker starts all services at once and
      restarts `rocketchat` until MongoDB answers. Closed by Milestone 435 (tentative number): a
      service without `depends_on` starts after the services it names. The one-shot containers
      are jobs that run once, and MongoDB 5.0 and later get `guest.cpu: v3`. The Compose file got
      a bind mount of the changed `AirGappedRestriction.js`. Then `--auto` passed its run without
      faults and found the uncounted message in 1 of 20 schedules, 41 minutes from the start.
    - `--auto` cannot pass `Rocket.Chat`'s air-gapped restriction by itself: the diagnosis names
      it, and a person mounts a changed file or gives a license.
    - Done in 0.12.0: both Mac release builds made the aarch64 `hydo-drive` with its pinned bytes
      (`8b1669d5…`), and the bare-metal machine built it again with the same bytes.
237. The Linux release's bytes depend on the C compiler of the machine that builds it (the 0.12.0
    release). The TLS code in `bin/hydo` and `bin/hydo-fetch-image` is C, which
    `hydo/dist/linux/build-release.sh` compiles with the host's `cc` when the host has no
    `musl-gcc`. The bare-metal machine took Ubuntu's `gcc-13` 13.3.0-6ubuntu2~24.04.2 on
    2026-12-13 and `binutils` 2.42-4ubuntu2.12 on 2026-12-16. A GitHub runner with older packages
    built 0.12.0's tarball with other bytes in these two programs (run 49839808485). The same
    runner image with these packages installed built it byte for byte (run 49843044085). A user
    who rebuilds a release needs the same packages, which the release does not name. A pinned C
    compiler (the Nix store's static musl gcc of docs/BUILD-PINS.md) would remove the dependency.
    Closed by Milestone 439 (tentative number). The script compiles this code with the pinned
    nixpkgs's `pkgsStatic.stdenv.cc` (GCC 13.2.0 with binutils 2.41, `w6aac5il…`), never with
    the host's `cc`. The compiler is in cache.nixos.org. The bare-metal machine built the release
    twice, with Ubuntu's compiler and with another gcc and binutils as the host's. A GitHub runner
    with the older packages of run 49839808485 built it once more (run 49988608120). All three
    builds gave the same tarball (`f35c9c2c…`).
238. What Milestone 435 (tentative number) left of the Compose import:
    - A one-shot container is known by a word of its name (`init`, `setup`, `migrate`, `seed`,
      `fix`, `create`, `bootstrap`, `provision`, `prepare`). One without such a word, or one
      that another service names, stays a server with a port check.
    - The start order reads a service's environment, command and entrypoint, not the files it
      mounts. A service that names its database only in a mounted configuration file still
      starts in the Compose order.
    - The launcher's `copy_up` fills a volume from the image whenever the volume is empty, at
      each first mount of a boot, not once as Docker does. An empty volume whose owner a service
      changed gets the image folder's owner back at the next mount of another service. The
      import avoids it only for a one-shot job and the service that runs it. A change in the
      launcher moves fingerprints, so it belongs to the fingerprint epoch 8. Done at epoch 8 by
      Milestone 447 (tentative number). The first mount that finds the image's folder fills an
      empty volume and leaves a mark beside it. Later mounts leave the volume as it is.
239. What `hydo onboard --auto` lacked on the four apps of campaign K (M436, tentative number). Each
    `--auto` ran in a copy of the app's newest release tag, on hvx. None reached its
    exploration, and each example's RESULTS.md has the run.

    Closed by Milestone 437 (tentative number), for the gaps that apply to more than one app:
    - the scan reads Rocket's prefixes, and it ranks settings, credentials, and AI pages after
      the data;
    - the import reads an example `.env` and fills in what the guides have a person do;
    - a first start may run its migrations past its limit while its output grows;
    - Vaultwarden is a known web app.

    `--auto` then passed the run without faults on Vaultwarden (63 s), Chatwoot (26 minutes) and
    Twenty (13 minutes), and explored each. What stays open is item 240. The gaps as they were:
    - The write-route scan reads Rocket's attribute routes without the prefix of their `mount`
      call. On Vaultwarden 1.37.5 it chose `POST /accounts/api-key`
      (`src/api/core/accounts.rs:1520`), which Rocket serves at `/api/accounts/api-key`
      (`src/main.rs:584`). The trial write got `404` 1 minute 24 seconds after the start.
    - The scan takes the first `POST` route. It does not tell data routes from the routes of
      settings and first-start pages. It chose an API key on Vaultwarden, and the first start's
      database page on Uptime Kuma 2.5.13 (`POST /setup-database`). In a copy of Twenty's older tag
      `v2.9.0` it chose a text generator (`POST /rest/ai/generate-text`).
    - Three kinds of API that no scan or plan reaches:
      - The Bitwarden API. An account needs keys that a client makes, the sign-in is a form, and
        each item names the account's id.
      - `Socket.IO` events, which carry every write of Uptime Kuma but the push of a heartbeat.
      - Twenty's REST API, which the server makes from its metadata at run time.

      `hydo-drive` speaks neither forms nor `Socket.IO`, and a write's body cannot carry a field
      of an earlier answer.
    - A first start that waits for a person. Uptime Kuma 2 serves only its database page until
      someone chooses. `UPTIME_KUMA_DB_TYPE=sqlite` skips the page, and `--auto` does not know it.
    - A missing `env_file` stops the import (Chatwoot's `.env`). An unset `${VAR}` becomes an
      empty string, and Twenty's server stops with `Config variables validation failed`
      (`SERVER_URL`, `STORAGE_TYPE`). Both projects' guides copy `.env.example`, which the
      repository has. The import does not offer it.
    - Chatwoot's `docker-compose.production.yaml`:
      - The service `base` only holds settings that rails and sidekiq share (a YAML anchor).
        Docker starts it, and it exits. The import makes it a service whose exit stops the run
        (`ERROR service start (base)`, 9 minutes 56 seconds after the start).
      - sidekiq got the image's port 3000 and a readiness check of it, but it listens on no port.
      - `pgvector/pgvector:pg16` is not known as PostgreSQL, so the database got no `hydo-sql`
        workload.
      - The Platform API of the OpenAPI description went to `base`, which has no port. That API
        needs a token that only a super administrator makes.
      - The guide's one-time `rails db:chatwoot_prepare` is not run.
    - Twenty's image gives `/app/.local-storage` to its user, and `hydo build` warned about it.
      `--auto` added no tmpfs there, although Milestone 432 says it does. The readiness wait of
      160 s came from the Compose healthcheck, and it ended during the first start's
      migrations. `--auto` stopped there 8 minutes 28 seconds after the start, after the
      guide's `.env`. Without it, the server stopped on its empty settings after 9 minutes 52
      seconds. The server got no resource, because Twenty makes its records' REST API from its
      metadata at run time.
    - An image's `VOLUME` that the Compose file does not mount gets no mount, where Docker makes
      an anonymous volume. `redis:8` declares `VOLUME /data`, and Twenty's Compose file mounts
      nothing there. In hydo, Redis could not write its snapshot to the read-only root and then
      refused every write (`MISCONF`). Twenty's server and worker logged each refusal. Two runs of
      the first exploration ended in `ERROR agent lines full`, because hvx keeps at most 16 MiB
      of the agent's lines. The example mounts a folder of the data disk there.
    - Each stop came minutes after the start. The build of a large image (132 to 576 s on a busy
      machine) and a boot come before the plan's trial write. A trial against the running
      Compose services, or a cheaper first boot, would report the stop sooner.
240. What Milestone 437 (tentative number) left of `hydo onboard --auto` on campaign K's apps:
    - Uptime Kuma writes through `Socket.IO`, which `hydo-drive` does not speak. Its `--auto`
      stops at step 1 with the line that says what a person adds.
    - Twenty makes its REST API from its metadata at run time. Its sign-up is a chain of
      GraphQL requests with a session cookie, a header and the server's own origin. Its
      `--auto` drives Redis and the PostgreSQL database beside the server, not the server.
    - Chatwoot's API needs a user's token, and its Platform API a super administrator's.
      Its `--auto` drives Redis and PostgreSQL. Its first run without faults stops on Rails's
      write to `/app/tmp`, and the retry rebuilds the image.
    - Every schedule of Twenty's exploration that kills the server (4 of 20: seeds 4, 9, 14 and
      18) ended in `ERROR server restart failed`. After the restart the server's output stays at
      `Running database setup and migrations...` for the whole limit of 160 s, so
      `ready_while_output` does not extend it. Not investigated: a restart that needs more time
      without output, or one that waits for something.
    - A trial write before the image's build needs the services to run, and only the build
      makes them run. No cheap way was found.
    - The retry after a write to a read-only root builds the whole image again (322 s for
      Chatwoot), although only `hydo.yaml` changed.
    - `ready_while_output` is read by the engines that the host controller drives (hvx, KVM,
      the Mac). The import writes it only for a service with `depends_on`.
    - The table of first-start settings and commands, and the names of a program's own secrets,
      are lists of names. A new app needs a line there.
      Milestone 479 (tentative number): a secret is found by the shape of its name and of its
      value. A variable whose name ends in `SECRET`, `_KEY`, `_TOKEN` or `_SALT` and that holds a
      placeholder, or that the Compose file requires unset, gets a test secret in the form that
      the documentation names. The table of first-start settings stays a list of names.
    - `hydo-drive` judges an item that its read by id cannot judge (a client error, or a system
      id that the recovery boot lacks) only through the resource's `list`. Without a list such
      an item still has no final state, and the check ends in `ERROR`.
    - The aarch64 `hydo-drive` (`739f0d3e…`) was built on the bare-metal machine only. Its
      second build on the Mac, which must give the same bytes, is to do before the release.

241. What Milestone 440 (tentative number) left of the Mac engine's proofs:
    - The x86_64 build records the KVM engine's default kernel for an image with a `writable:
      overlay` service. The arm64 build did the same before this milestone. `oci::prepare` takes
      `writable:` out of the manifest, and `record::kernel_variant` reads the manifest after it.
      By the code, KVM then boots a kernel without overlayfs, and the service does not start; no
      KVM run tried it. The fix is the arm64 one (`record::record_of_build` in `x86.rs`). It
      changes the image record inside every x86_64 image with such a service, so the Zulip
      example's hvx values move. Until then such an image needs `guest.kernel: containers` on
      KVM. Closed by Milestone 443 (tentative number): `record::kernel_variant` reads the image
      services on both architectures. The Zulip example's image record moved; no recorded value
      holds it. Milestone 447 (tentative number) keys the x86_64 part on the fingerprint epoch 8
      (`hydo_image::EpochDefaults::kernel_of_services`), as the epoch rule asks for a change
      of an image's record. From the merge of Milestone 443 to the merge of Milestone 447,
      `main` built the Zulip example's x86_64 image with the new record at the epoch 7.
    - On the Mac, `hydo compose` and `hydo onboard --auto` guess `guest.ram_mib` from the services
      alone. The Mac engine's root lives in guest RAM too. So the run without faults of `--auto`
      stopped with `ERROR the root does not fit in guest RAM`. For Directus the guess was 1,024
      MiB and the root about 1,273 MiB. For Mastodon the guess was 1,536 MiB and the root about
      1,677 MiB.
      `hydo build` warned with these sizes, and a person raised the value to 3,072 and 5,120 MiB.
      `--auto` could take the build's estimate into the guess on an arm64 build. Closed by
      Milestone 443 (tentative number): on arm64 `--auto` takes the check's estimate of the root.
    - An image service's root has its own `/etc/hosts`, without the services' names and
      `aliases:`. A hand-written manifest reaches another service by name only with a mount
      `{src: /etc/hosts, dst: /etc/hosts}`, which `hydo compose` writes for every image service.
      MANIFEST.md's section "Service names" does not say so.
    - Three things did not run on the Mac. They are Strapi's plan of Milestone 432, whose image
      needs a Docker build, Go's resolver with `guest.resolv_conf`, and an exploration of
      Mastodon's plan.

242. What Milestone 443 (tentative number) left of s6-overlay and of the guest RAM of `--auto`
    on the Mac. The branches of campaign M and Milestone 437 use the numbers 239 to 241. So
    this number may change at their merge.
    - `pid_namespace: true` is opt-in. Docker gives every container a PID namespace, also an
      image without s6-overlay. A daemon that a service's entrypoint starts outlives hydo's kill
      without the key (Linkding's supervisord in item 244, campaign L's php-fpm), and a pid
      file names other processes in the guest's `/proc`. The key as the default would bring the
      kernels for containers to every image service on the Mac and KVM. That moves
      fingerprints, so it belongs to the fingerprint epoch 8 if at all. Milestone 447 (tentative
      number) left it out of epoch 8. Only the Mac engine ran the key (the next bullet). As a
      default it would change the kernel of every image service on the Mac and KVM. It waits for
      runs on hvx and KVM and for the next epoch.
    - Only the Mac engine ran the key. The kernels of hvx and KVM have PID namespaces, but no
      run there has proved it.
      Milestone 451 (tentative number) ran it on KVM: Redis under the key ran as process 1 of its
      own namespace through a kill and a power cut. s6-overlay's `/init` under the key did not
      finish its boot on KVM (item 252). hvx did not run it.
    - `hydo-oci <service> <command>` runs in the guest's PID and mount namespaces, not in the
      service's, as `docker exec` would. A command there sees the guest's `/proc` folder.
    - The Paperless-ngx example still runs the programs of the image's s6 scripts as services of
      their own. With the key it could run the image's `/init` as Docker does.
    - Milestone 434 wrote that a `writable: overlay` image boots the kernels for containers on
      the Mac and KVM. It did not: the kernel choice read the manifest after the image services'
      keys were taken out of it. Milestone 443 fixed the choice. Item 236's open runs of the key
      on the Mac and KVM stay open.
      KVM ran it in Milestone 451 (tentative number), item 236.
    - `--auto` raises `guest.ram_mib` only in a folder that it imported itself, and only up to
      8,192 MiB. A root that does not fit even then needs `guest.root: disk`, which `--auto`
      does not write. The engine's stop `the kernel or the initramfs does not fit in guest RAM`
      still ends in "no verdict" without a diagnosis that names `guest.ram_mib` (item 244).
      Closed by Milestone 451 (tentative number): `--auto` writes `guest.root: disk` for such a
      root, and after that engine stop it writes the key and runs once more. The diagnosis of
      such a run names `guest.ram_mib` and `guest.root: disk`. No run proved the root case; the
      unit tests of `autogen::fit_ram` do.
    - Karakeep under `--auto` passed the start of s6-overlay and the guest RAM. Then it stopped
      at the trial write of the route that the scan chose, the crawler sandbox's `POST
      /archive-page` (item 244's route scan). The exploration ran with that resource taken out
      of the plan by hand.

243. What `hydo onboard --auto` lacked on the four apps of campaign N (Milestone 444, tentative
    number; the number can change when the campaigns' branches are merged). Each `--auto` ran on
    hvx, in a copy of the app's newest release tag with the project's own Compose file. Open
    items 239, 240 and 241 have the gaps of campaigns K, L and M, and this item names only new
    ones. Each example's RESULTS.md has the runs.
    - The route scan wrote a plan line without a path. Gotify 3.2.0 chains its route after a
      middleware, `g.Group("/user").Use(...).POST("", ...)` (`router/router.go:168`). The scan
      took the empty path, and `hydo-drive init` refused the line `write POST  {...}` when the run
      started, 1 minute 15 seconds after the start. A check of the plan when `--auto` writes it
      would stop at step 1.
    - The scan ignored the base path of an OpenAPI description's `servers:` in two of three apps:
      - Trilium 0.108.1 gives `http://localhost:8080/etapi`, and the trial write of
        `POST /attachments` got `404` after 2 minutes 23 seconds.
      - Navidrome 0.65.0 gives `/api/v1`, and the trial write of `POST /auth/password` got `404`
        after 2 minutes 29 seconds.
      - For Grafana 13.4.0 the scan used its `/api`.
    - Credentials that the Compose file or the documentation gives are not used. Gotify's
      Compose file sets the administrator's password (`GOTIFY_DEFAULTUSER_PASS`). Grafana's first
      administrator is `admin` with the password `admin`, as its documentation says. Grafana's
      plan wrote to `POST /api/teams` without them and got `401` after 5 minutes 45 seconds.
      `hydo-drive` has no basic authentication.
      Closed by Milestone 479 (tentative number): an account that the Compose file names signs
      in through the description's sign-in operation, or by basic authentication that the
      description declares. Gotify's `--auto` signed in as `admin` with
      `GOTIFY_DEFAULTUSER_PASS` and passed its run without faults 27 s after the start.
    - Two first starts that need a request before the API works (item 239 has Uptime Kuma's page
      and item 240 Listmonk's administrator):
      - Trilium asks for a new document (`POST /api/setup/new-document`) and a password, and
        ETAPI then needs a token from `POST /etapi/auth/login`.
      - Navidrome makes its first administrator through `POST /auth/createAdmin`.
    - Navidrome needs songs before a playlist can hold one. Its Compose file names the music
      folder only in a comment. The example writes eight WAV files there.
    - The Compose import ignores `read_only: true` (Navidrome) and says so. The named volume
      `navidrome_data` on `/data` was not mounted, because the image's `/data` is the data
      disk's root. The image's `VOLUME /data` got an anonymous folder in its place.

244. What `hydo onboard --auto` lacked on the four apps of campaign M (Milestone 442, tentative
    number), the first `--auto` runs on the Mac engine. Each ran in a copy of the app's newest
    release tag with the project's own Compose file. Open items 239 and 240 have the gaps of
    campaigns K and L, and this item names only new ones and the known ones that cost a run here.
    Each example's RESULTS.md has the runs.
    - On the Mac the image's root lives in the guest's RAM, and `--auto` keeps the import's
      `guest.ram_mib` although the build says how much the root needs (item 240 has it). Every
      app stopped there in its first run that booted. Actual Budget had 1,024 MiB and needed
      1,280. Karakeep had 1,024 and needed 7,168 with its Chrome. Mealie had 1,280 and needed
      3,072. Linkding had 1,024 and needed 1,280. A person raised the value and ran `--auto`
      again, which cost each app one run of 1.5 to 6 minutes.
    - Karakeep's compressed root alone, 962 MiB, did not fit its 1,024 MiB. The run then gives
      no verdict. The engine prints `the kernel or the initramfs does not fit in guest RAM`, and
      `--auto` stops with "no verdict" and without the diagnosis that names `guest.ram_mib`.
      Closed by Milestone 451 (tentative number), as item 242 says.
    - The route scan reads routes without the prefixes that mount their routers (item 239 has
      Rocket's `mount`):
      - In Express, Actual Budget's `POST /access/transfer-ownership/` is served at
        `/admin/access/transfer-ownership/` (`app.use('/admin', ...)`,
        `packages/sync-server/src/app.ts:79`). The trial write got `404`.
      - In FastAPI, Mealie's `POST /api-tokens` is served at `/api/users/api-tokens`. Its
        `APIRouter(prefix="/users")` is included in `APIRouter(prefix="/api")`
        (`mealie/routes/users/api_tokens.py:17`, `mealie/routes/__init__.py:20`). The trial write
        got `405` from the web app's catch-all route.
    - Again the scan chose a route of the account's settings or of the server's administration,
      not one that writes the user's data. Actual Budget's was the ownership transfer of a
      budget, and Mealie's makes API tokens (item 239 has Vaultwarden's API key).
    - `--auto` reads an OpenAPI description only from a file whose name starts with `openapi` or
      `swagger` (`hydo/crates/hydo-cli/src/autogen.rs:749`). Karakeep's is
      `packages/open-api/karakeep-openapi-spec.json`, so the scan chose `POST /archive-page`, a
      route of the crawler's internal sandbox server (`apps/workers/workers/sandbox/server.ts`).
    - An image that starts s6-overlay's `/init` (Karakeep's) stopped at step 4 after 6 minutes 9
      seconds with `s6-overlay-suexec: fatal: can only run as pid 1` (item 240 has Firefly III's).
      The example runs the image's three s6 services from a shell.
    - Karakeep's and Linkding's Compose files name an `env_file` that the repository lacks, and
      the import stopped after 1 and 2 seconds (item 239 has it for Chatwoot and Twenty). Their
      guides say to copy a sample or to write four lines.
    - The route scan keeps Django's path converters in the path. Linkding's plan wrote to
      `POST /bookmarks/<int:bookmark_id>/edit` (`bookmarks/urls.py:43`), the web page's edit
      form, and got `404`. It does not read Django REST framework's routers
      (`bookmarks/api/routes.py`), which serve the API.
    - Linkding's first start needs a person. It has no user until `LD_SUPERUSER_NAME` is set,
      which the sample leaves empty. Its API takes only a token that the settings page or
      Django's shell makes. The example's client makes the token with `hydo-oci`.
    - A daemon that a service's entrypoint starts outlives hydo's kill of the service. Linkding's
      `bootstrap.sh` starts supervisord as a daemon; after a kill the new one could not start,
      because the old one still answered on its socket (14 of 20 exploration runs logged it).
      Docker stops a whole container. Campaign L met the same with php-fpm's `--daemonize`.
    - `--auto`'s client `hydo-drive` ran on the Mac for the first time, in the trial writes of
      step 4 (Actual Budget, Mealie, Linkding). `hydo guide capabilities` still says "not run on
      the Mac yet" for it.

245. What Milestone 445 (tentative number) left of the `hydo onboard --auto` gaps of campaigns L
    (open item 248), M (open item 244) and N (open item 243). Each of those items also says which
    of its gaps Milestone 445 closed.
    - Closed by Milestone 445:
      - The route scan reads Express's `app.use('/prefix', router)` across files, FastAPI's
        `include_router(..., prefix=...)` and routers named after `APIRouter`, Django's path
        converters and REST framework routers with their `include`, and Laravel's routes files
        with their groups.
      - `--auto` reads an OpenAPI description from any JSON or YAML file whose top level has the
        `openapi` or `swagger` key (Karakeep's `karakeep-openapi-spec.json`). The scan's routes
        of an OpenAPI 3 description start with its `servers:` path (Trilium's `/etapi`,
        Navidrome's `/api/v1`).
      - A gin route at the end of a group's chain (`g.Group("/user").Use(mw).POST("", h)`,
        Gotify's) takes the group's prefix, and a guessed route at `/` keeps its path.
      - Grafana's documented default administrator signs in by basic authentication.
      - Listmonk, Mealie, Linkding, ntfy and Windmill are known web apps with a sign-in that
        `--auto` makes. Listmonk's empty administrator variables get values. ntfy's documented
        loss at a restart is a known finding, and its request limit exempts the guest.
      - The import leaves out a service with `deploy.replicas: 0`. It warns about a command that
        installs packages at each start. It makes the output file writable for a service that
        runs as a user other than root.
      - A folder of the image's user that holds the working directory gets `writable: overlay`
        from `--auto`, not a tmpfs that copies the program into RAM.
      - An image that alone does not fit hvx's disk: the build names it and its largest folders
        for `drop:`, and `--auto` names the services that the test may leave out.
    - Still open:
      - Firefly III's API takes a personal access token, which only its web pages make, with a
        CSRF token in each form. `hydo-drive` does not read a page's form fields, so its
        `--auto` drives MariaDB and leaves the app's routes as a comment.
      - ntfy's own router (a regular expression for every topic) is not read by the route scan;
        ntfy is driven as a known image instead.
      - Actual Budget writes through a protobuf sync protocol, and its other routes need an
        account's token (`POST /account/bootstrap`, then `X-ACTUAL-TOKEN`). The scan now finds
        the paths with their prefixes (the trial write got `401`, not `404`), but no plan line
        speaks the protocol, and `hydo-drive`'s headers cannot carry an item's id.
      - Trilium's ETAPI needs a token that its web page makes, and Navidrome's OpenAPI
        description lists only the sign-in routes of its API (campaign N). Neither is a known
        web app yet.
      - Windmill still stops at step 3 without a person: `--auto` does not delete services or
        choose `drop:` paths by itself.
      - The s6-overlay images (Firefly III, Karakeep) and the arm64 RAM guess are Milestone 443's
        (open item 242).
      - Twenty's restart after a kill: the restarted server's first command and the worker
        reached no connection to Redis for 650 guest seconds (Milestone 445). To check: whether
        the server's network namespace reaches Redis after a kill (`nc -z redis 6379` there),
        and Redis's own log. Until then every schedule that kills Twenty's server fails.
        Closed by Milestone 452 (tentative number): not the network. The guest ran out of
        memory at the import's guess of 1,280 MiB. `--auto` now sizes guest RAM from the run
        without faults, and a kill of Twenty's server passed on KVM.
      - Not started, because product work came first (2026-12-17):
        - a resource for Windmill's jobs;
        - `auth` as a word of the sign-in class (Actual Budget's
          `POST /enablebanking/complete-auth` ranks as data);
        - a run of Firefly III and Karakeep with Milestone 443's s6-overlay support.
      - The Mac's second build of this re-pin's aarch64 `hydo-drive`, which must give the same
        bytes, is to do before the release.

246. What `hydo onboard --auto` and the Mac engine lacked in campaign O (Milestone 446,
    tentative number), the first `--auto` runs on images of the LinuxServer project. Each ran on
    the Mac engine, in a copy of the app's newest release tag with the image's documented Compose
    file. Open items 239, 240, 243, 244 and 248 have the earlier gaps, and this item names only new
    ones. Each example's RESULTS.md has the runs.
    - A LinuxServer user has a Compose file and no source. In a folder with only the Compose
      file of Wiki.js, `--auto` stopped at step 1 after 5 seconds, because the scan had no
      source to read.
    - Three kinds of API that no scan or plan reaches:
      - GraphQL. Wiki.js writes its pages through mutations at `POST /graphql`, and the scan
        chose the setup page of a new wiki, `POST /finalize` (`server/setup.js:76`).
      - A PHP app's own router. FreshRSS's routes are `?c=<controller>&a=<action>`, and its
        Google Reader API parses its paths in `p/api/greader.php`. The app got no resource, and
        `--auto` stopped at step 1 after 2 seconds.
      - WebDAV. Nextcloud's files go through `PUT /remote.php/dav/files/<user>/<path>`, which no
        OpenAPI description lists. The plan took a route that changes a share from
        `apps/files_sharing/openapi.json`, which needs a share that exists and a signed-in user.
    - `hydo-drive` speaks plain HTTP. Nextcloud's Compose file publishes only port 443, and the
      trial write got `400 The plain HTTP request was sent to HTTPS port` after 6 minutes 13
      seconds. The same nginx serves port 80.
    - Apps that are installed with their own command-line tool in the container: `occ maintenance:install`
      for Nextcloud, `cli/do-install.php` and `cli/create-user.php` for FreshRSS. Their
      documentation runs them with `docker exec`. `--auto` runs no such step.
    - A feed reader needs feeds. `--auto` makes no fake server for the URLs that an app fetches,
      and FreshRSS refuses internal addresses until `INTERNAL_HOST_ALLOWLIST` names them.
    - Nextcloud's first start copies about 700 MiB into `/app/www/public`, Docker's container
      layer. On the Mac the root lives in RAM, and the copy stopped with `No space left on
      device`. The readiness probe of `--auto` passed on nginx's answer, so the run went on to
      the trial write. Neither the import nor `hydo build --check` proposed `writable: overlay`.
      The example uses it with a data disk of 3,072 MiB.
      Milestone 451 (tentative number): a run without faults may stop on the Mac while a
      service's log says `No space left on device`. Then `--auto` gives that image service
      `writable: overlay` and 2,048 MiB more data disk, and builds and runs once more. A service that writes
      1,200 MiB into its root at its start passed the second run. The import and the check still
      propose nothing before the first run.
    - Firefly III's image now starts under `pid_namespace: true` (campaign L stopped at `can only
      run as pid 1`). The run then stopped at step 4 after 5 minutes 33 seconds with `ERROR
      boot: exit budget exhausted` while the readiness probe of `app` waited. A run that stops in
      its boot saves no service logs, so the cause was not found.
    - `--auto` printed its stop four times, and three of the lines ended in raw JSON of the
      agent's protocol (`...needs a person","n":38819,"t":"note"}`).
    - On the Mac engine, seed 2 of Wiki.js's exploration printed `hvm: SPIN: no VM exit and no
      provable loop for 10 s ... this run is invalid`, and the engine went on at 100% of a CPU for
      11 minutes while the explorer waited. Killing the engine, as `engines.txt` says, ended the
      whole exploration (exit status 141) instead of that schedule.
    - `disk=ioerr:<p>` also reaches the client's own files on the data disk. FreshRSS's client
      lost its list of articles, so `eventually_serves` failed in every such run.

247. Two saved regressions of campaign J pass since Milestone 441 (tentative number). The bugs
    stay, but each schedule caught its moment by chance, and the clients' longer history records
    moved the moment.
    - `rocketchat`'s `send-failed-after-insert-mongodb-restart.schedule` (a kill of MongoDB in
      round 12) passes with `fp=9473aa2863c31140`, and so do kills from other rounds. The
      example's other regression of the finding, `send-failed-after-insert-retry-refused`,
      still fails.
    - `zulip`'s `webhook-dropped-on-worker-timeout.schedule` (PostgreSQL paused in round 27)
      passes with `fp=2da924d6f0a06fd5`. The mention of round 25 reaches the webhook before the
      pause. Pauses from rounds 25 and 26 pass too.
    - A regression that needs a fault inside one request would hold with a fault at an event of
      the program (`A=`), not at a round. An example is the worker's first query of the mention.
      Each needs a new schedule from an exploration of the folder as it is now.

248. What `hydo onboard --auto` lacked on the four apps of campaign L (M438, tentative number). Each
    `--auto` ran on hvx, in a copy of the app's newest release tag with the project's own Compose
    file. Open item 239 has the gaps of campaign K, and this item names only new ones. Each
    example's RESULTS.md has the runs.
    - The write-route scan reads no route of two more kinds of router:
      - Laravel's route groups with arrays (`Route::post('transactions', ['uses' => ...])` in
        Firefly III's `routes/api.php`). Firefly III's OpenAPI description is in another
        repository.
      - ntfy's own router, where a regular expression matches every topic
        (`PUT /<topic>` publishes). The app got no resource, and `--auto` stopped at step 1, 5
        seconds after the start.
    - On Windmill the OpenAPI description gave a settings route, `POST
      /settings/email_domain_test`, as the first `POST` with a `GET` (item 239 has the same for
      the scan's routes).
    - Windmill's Compose file needs a disk of 14,913 MiB, and hvx maps 4,096 MiB. The image
      `windmill:main` alone is a tree of 4,133 MiB. `--auto` stopped at step 3, 4 minutes 16
      seconds after the start, and changed nothing in the plan. It does not leave out the
      optional services (`windmill_extra`, the editor's language server; `windmill_indexer`,
      whose `deploy.replicas` is 0) and does not propose `drop:` for the language runtimes that
      the job does not use. The example's `drop:` list makes the tree about 1,200 MiB.
    - The import starts a service with `deploy.replicas: 0` (Windmill's `windmill_indexer`),
      which Docker does not start.
    - Firefly III's image (serversideup's PHP base) starts s6-overlay's `/init`, which must be
      process 1 (open item 18 and the guide). `--auto` does not know such an image and
      stopped at step 4 after 10 minutes 22 seconds with `s6-overlay-suexec: fatal: can only
      run as pid 1`. The example runs the image's entrypoint with `php-fpm --daemonize` and
      then nginx.
    - A program that runs as a user other than root and opens `/proc/self/fd/2` cannot write
      its log. php-fpm as `www-data` stopped with `failed to open error_log (/proc/self/fd/2):
      Permission denied`, because a service's log is a file of root's. Docker gives a pipe. The
      example makes the log writable in the service's `setup:`.
    - The import gives the home folder of the service's user a tmpfs that copies the image's
      content (`dst: "~"`). The home of `www-data` is `/var/www`, which holds all of Firefly
      III, and `--auto` added a second tmpfs there. Laravel's `storage/`, with the keys that sign the
      access tokens, then lives in RAM, and a power cut empties it. Docker keeps a
      container's layer. The example uses `writable: overlay`.
    - The entrypoint of Firefly III writes `/etc/nginx/nginx.conf` at each start. The build's
      check of folders that the image's user owns does not see it, so the first run without
      faults stopped at step 4 after 4 minutes 50 seconds. `--auto` then printed the fix.
      Milestone 479 (tentative number): a write to `/etc` gives the service `writable:
      overlay` and one more run, without a person. Not run on Firefly III.
    - Firefly III's service `cron` runs `apk add tzdata` at each start, which needs the
      network.
    - Three APIs need a sign-in that `--auto` does not make:
      - Listmonk creates its administrator only when `LISTMONK_ADMIN_USER` and
        `LISTMONK_ADMIN_PASSWORD` are set, and the Compose file leaves them empty. Until a person
        opens the login page, no user exists (item 239 has Uptime Kuma's first start). The API
        takes the administrator's session or an API user's token, which only an administrator
        makes. The trial write got `403 invalid session` after 2 minutes 46 seconds.
      - Windmill's API needs the token of a sign-in. Its first superadmin has a password that the
        documentation gives.
      - Firefly III's API needs a personal access token, which a signed-in user makes on the
        profile page.
    - A documented loss is not in `known-findings.yaml`. ntfy keeps its messages in memory
      unless `cache-file` is set, and its documentation says that a restart loses them. With a
      plan written by hand, `--auto` reached its exploration after 3 minutes 43 seconds: 12 of
      20 schedules failed on that loss.
    - ntfy answers `429` after 60 requests at once from one address. `hydo-drive` and a client
      are one visitor, so their writes fail under load unless
      `NTFY_VISITOR_REQUEST_LIMIT_EXEMPT_HOSTS` names the guest's network.

249. What `hydo onboard --auto` lacked on the four apps of campaign P (Milestone 448, tentative
    number). Metabase 0.66.1 stopped at step 4 after 6 minutes, and Baserow 3.0.1 after 14
    minutes. Appsmith 2.8.2 stopped at step 4 after 6 minutes, and Payload 3.97.0 at step 1 after 1
    second. Item 243 has
    the plan line without a path, which Appsmith's `@PostMapping` without a value under a class
    `@RequestMapping` gave again. Each example's RESULTS.md has the runs.
    - Docker gives each container a hostname, a line for it in `/etc/hosts`, and the variable
      `HOSTNAME`. In hydo a service sees the guest's hostname `(none)`, no line for it, and no
      `HOSTNAME`, and the Compose file's `hostname:` does not reach it:
      - Metabase's scheduler (Quartz) resolves the host's name in the first start's migration
        and stopped with `Couldn't get host name`.
      - Appsmith's supervisord names its log file after `$HOSTNAME` and stopped with "contains
        names ('ENV_HOSTNAME') which cannot be expanded".
      Milestone 479 (tentative number): the import's `/etc/hosts` names the guest's host name,
      and Metabase's first start passed it. Since the merge with Milestone 482 the line is
      `127.0.1.1 hvm (none)`, for every engine. Milestone 488 (tentative number) gives a service
      of a `network: bridge` system the Compose file's `hostname:` (`guest.service_hostnames`).
      Milestone 512 (tentative number) gives an image service the variable `HOSTNAME` with
      `guest.hostname_env`, the default from the fingerprint epoch 10.
    - A start script that writes many places of the root gets a hint for the first one only.
      Metabase's adds a user to `/etc/group` and `/etc/passwd`, makes `/metabase.db`, and changes
      the mode of `/app/metabase.jar`; `--auto` named `/etc/group`, and the build warned only
      about `/plugins`. Appsmith's renews `/etc/ssl/certs`. `writable: true` covers Metabase, but
      it copies the image onto the data disk, which Appsmith's 2.4 GB image does not fit.
      Closed by Milestone 479 (tentative number): a write to `/etc` or to the root's top gives
      the service `writable: overlay`, which keeps only the changes. Metabase's `--auto` passed
      its run without faults 590 s after the start. It needed that overlay, and then more guest
      RAM after Java's `OutOfMemoryError`.
    - Two readiness checks fail. One never passes, and one passes too early.
      - `hydo-drive ready redis` sends no password, and Baserow's Compose file starts Redis with
        `--requirepass`. The check never passed. `--auto` stopped after 13 minutes and 43
        seconds.
      - Appsmith's loading page passed `hydo-drive ready http` 13 seconds after the boot. The
        Java server was not up yet.
    - The import leaves out the variable PWD. So Baserow's bind mount of `$PWD/Caddyfile` became
      an empty folder, and its Caddy has no configuration. The import's 1249 warnings, one for each
      empty variable of Baserow's file, hide that one.
    - Two APIs that no scan reads, Metabase's Clojure routes (`api.macros/defendpoint`) and
      Payload's one Next.js route for every path (`/api/[...slug]`). For Baserow the scan chose
      `POST /api/abuse-reports/`, which is not the app's data.
    - Payload's template runs `corepack prepare pnpm@latest && pnpm install && pnpm dev` at
      start, which needs the network. Its named volume `node_modules` starts empty. The
      example builds the app for production on the host and copies it into the root.
    - Appsmith got 1024 MiB of RAM for a 2.4 GB image that runs a Java server, MongoDB, Redis,
      and Node.js. It got the CPU level `v2`, without the AVX that its MongoDB needs. The run
      stopped before either mattered.

250. What Milestone 449 (tentative number) left of the faults of hydo itself in open item 246. Open
    items 240 to 249 are on other branches, so this number may change at their merge.
    - The logs at the engine's end need the guest kernel's `System.map` beside the kernel, as
      the resource account does, and `HYDO_RESOURCES` not `0`. They come only from file systems
      in RAM, so a service's `logs:` on the data disk is not read there. A log keeps its last
      16 KiB, so a `No space left on device` line before them is lost.
    - Only the Mac engine ran it. The hvx and KVM engines take the same `DUMP`, and the reading
      is the same code for x86_64, but no hvx or KVM run read logs at an engine's end yet.
    - An exploration whose worker's boot the engine ends keeps the logs in
      `<worker>.logs/`, and its report does not name them.
    - A person's `kill -9` of an engine looks like the kernel's out-of-memory killer, so the
      explorer still runs that schedule once more. `kill <pid>` (SIGTERM), as `engines.txt` says,
      does not.
    - The resource account does not measure a root in guest RAM. So the diagnosis cannot tell a
      full root from a full data disk, and it names both places.

251. What Milestone 450 (tentative number) left of the work on speed:
    - The unpacked layers are not kept between builds. Unpacking took 45 s of the Chatwoot
      example's build of 302 s. A build after a change of the manifest unpacks them again.
      A kept tree could share its files with the next root through hard links. Then every later
      step must replace a file instead of rewriting it, and `root.fix_pyc` rewrites the Python
      bytecode caches in place. A copy takes the root's size again on the build machine's disk.
    - `hydo onboard --auto` boots and provisions the guest for its run without faults. Each
      worker of its first exploration does it again, and that took 237 s for Chatwoot's worker
      and 297 s for Twenty's. The run without faults could be the pool's first run, or the explorer
      could start from its snapshot.
    - `mke2fs` of the root and the two `debugfs` passes for owners and modes took 85 s of
      Chatwoot's build. Merging the two passes or making the root inside the disk file must keep
      the image's bytes; `debugfs` writes counters into the superblock, so it was not tried.
    - The deadlines of `eventually` checks cost little wall time on hvx and on the Mac engine
      (Milestone 450, section 1). KVM was not measured.
    - The line of a new problem is on standard error only. `report.md` and `hydo report` show the
      problem after every first run and re-run, as before.
    - In Grafana's second exploration of campaign N, the job of seed 14 took 657 s, and its run
      68.5 s. Where the other 590 s went is not known.
    - Milestone 453 (tentative number) did the first three parts of this list. They are the
      kept layers, one boot for `--auto`'s run and its exploration, and the file systems made in
      the disk. It measured the Mac's build. What stays is in open item 254.

252. What Milestone 451 (tentative number) left of the limits of the engines.
    - Closed by Milestone 478 (tentative number): the main module on the bare-metal machine has
      the sparse disks since 2026-12-19 (srcversion `50189A3BAE396F349F4F6A8`, `main` at
      `0fcb4602`). The safety net passed on the combined module first.
      `deploy-metal.sh load` printed `ALL PASS (38 checks)`.
    - Closed by Milestone 465 (tentative number): the hvx safety net ran on GitHub's Intel
      runners. Under KASAN, kmemleak, UBSAN, and lockdep the module of `main` gave no splat and no
      leak. Its tests failed only where `hvx.c` before Milestone 451 failed on the same host.
      `hvx_sparse_test` passed on both models. syzkaller ran 20 minutes and found no crash in hvx.
    - Ship the module with the sparse disks. The 0.13.0 release ships the module source of 0.12.0
      (`hydo/dist/linux/module/`, the module that the bare-metal machine had loaded) because the
      safety net had not run. The safety net and the reload are done (Milestone 478). In the next
      release,
      `hydo/dist/linux/build-release.sh` copies `hv/hvx/hvx.c` and `hvx_abi.h` again, the
      module's entry of `hydo/dist/linux/third-party.json` names them, and the folder goes.
      Until then a release gives disks of at most 4 GiB on hvx.
    - A guest write to a sparse disk that finds no page ends the run with `ENOMEM`. No run
      reached that path: it needs a host that has no page left for the pool or for an atomic
      allocation.
    - The engine counts a sparse disk at its whole size when it decides whether to keep a VM for
      reuse or to prepare the next one (`HYDO_HVX_REUSE`, `HYDO_HVX_PREPARE`). A large sparse
      disk turns both off on a host with less free memory than its size.
    - `hydo build` reads the limit of the module that `HVX_DEV` names on the machine that
      builds. An image of more than 4 GiB built there does not run with a module that lacks the
      sparse disks. The run stops with the engine's line, which the diagnosis names.
    - No Windmill or Zulip image was built again with the larger disk.
    - `--auto` writes `guest.root: disk` for a Mac root that does not fit even at 8,192 MiB,
      and after the Mac engine's stop `the kernel or the initramfs does not fit in guest RAM`.
      Milestone 452 (tentative number) ran both on the Mac and fixed the bind mounts in the
      initramfs of a root on the disk. Open item 253 has what is left.
    - `--auto` adds `writable: overlay` only after a run without faults that found no room, and
      only on the Mac. The import and `hydo build --check` still propose it for no image before
      the first run.
    - Closed by Milestone 452 (tentative number). Syncthing's image under `pid_namespace: true`
      did not finish its boot on KVM. Syncthing measures its hashing speed for a fixed time of
      its own clock at start, and the KVM engine's clock moves only at exits. s6-overlay
      and the key had no part in it. The engine now names such a crawling clock and ends the run
      after `HYDO_KVM_CRAWL_SECS`.

253. What Milestone 452 (tentative number) left of the engines' follow-ups. The number may change
    when the branches of Milestones 445 to 452 are merged.
    - Open item 245 (on the branch of Milestone 445) says that Twenty's restart may not reach
      Redis. Milestone 452 found the cause. The guest ran out of memory at the import's guess
      of 1,280 MiB. At the merge, that line of item 245 says that Milestone 452 closed it.
    - `--auto` sizes guest RAM from one run without faults. A service whose memory grows with
      the workload can still run out under faults. So can a restart that needs more than the
      first start. The import's guess itself did not change, so `hydo compose` without `--auto` still
      writes 1,280 MiB for Twenty.
    - No run on hvx proved the RAM rule on Twenty, because the bare-metal machine's VM slots
      were taken. KVM proved it on GitHub's runners.
    - The Mac engine's clock also moves only at exits, and it has no crawl watcher. Syncthing's
      image ran there in Milestone 443: its arm64 build hashes with the CPU's SHA instructions.
      A program that measures itself for longer would wait there without a word.
    - On KVM a benchmark of fixed time still costs up to `HYDO_KVM_CRAWL_SECS` and then ends the
      run. Syncthing's image cannot pass there: no setting turns its measurement off, and its
      log level `WARN` did not. A clock that counts the guest's work (as hvx counts its branches) would let it
      finish. Only Intel hosts with a virtual PMU could give that count (`guest.branch_tick`).
    - A Mac image whose root of 2,972 MiB goes on the disk was not built: its build needs about
      four times the root of free disk. The Mac had less than that beyond its 15 GB that must
      stay free.
    - `hydo-build` keeps three large files at once while it makes a root on the disk: the
      archive, the helper VM's disk and the root file system. Its peak is about four times the
      root.

254. What Milestone 453 (tentative number) left of the work on speed after open item 251:
    - Only the first worker of an exploration skips its own boot in `hydo onboard --auto`. Each
      other worker of an exploration with several workers boots and provisions the guest itself.
      A copy of the first worker's snapshot after provisioning (S1) in the engine could start
      them: hvx keeps S1 in memory, the Mac engine in files. No engine can copy a worker yet.
    - `--auto` runs `hydo run` again when no worker of its exploration booted, to give the boot's
      diagnosis. Then the guest boots twice, as before.
    - `mke2fs -d` of the root itself took 86 s to 166 s of the Chatwoot example's builds. It
      writes the root's 3.3 GB on the rotating disks of the bare-metal machine.
    - The disk's hashes take about 30 s of Chatwoot's build: about 130 MB/s for 3.9 GB. The
      bare-metal machine's CPU has no SHA instructions. The hash of the whole disk is one stream,
      so more threads do not shorten it.
    - The two `debugfs` passes (owners, then owners and modes) took 15 s of Chatwoot's build.
      Merging them changes the bytes that `debugfs` counts in the super block, so a change there
      needs the next fingerprint epoch.
    - A disk with volumes (`storage:`) is still assembled from files of their own.
    - Only the Linux release's x86_64 builds keep layers. The Mac's build unpacked the voting example's layers in
      6 s. A person who edits a file of a root tree in the build folder changes the kept layer
      too; a build notices only a kept file of another size.
    - The Mac's build of the voting example spent 90 s of its 102 s on the initramfs: deflate at
      level 9 on one thread, 353 MB. A faster compression changes the image's bytes, so it needs
      the next fingerprint epoch. Milestone 473 (tentative number) keyed a parallel gzip of the
      initramfs on the fingerprint epoch 9: a test build at the epoch 9 built the image in 15 s.
      Until a release raises the epoch, zlib's level 9 takes 86 s of each such build. The helper
      VM's data file system (5 s) is then the longest step.
    - Milestone 456 (tentative number) did the second, third, and fourth parts of this list. It
      measured the first part on hvx. What stays is in open item 257.
    - Milestone 475 (tentative number) makes the empty data file systems and volumes of 35 MiB to
      6 GiB in hydo-build, with the helper VM's bytes. No helper VM boots for them. Two cases
      still boot a helper VM. The first is a file system outside that range, which the test
      `mac_datafs::` has not compared. The second is the root on the disk (`guest.root: disk`),
      which busybox fills in its own helper VM.

255. What Milestone 454 (tentative number) left of programs that time their own work. The number
    may change when the branches of Milestones 445 to 454 are merged.
    - Closed by Milestone 478 (tentative number): the main module on the bare-metal machine has
      `HVX_VM_TSC_JITTER` since 2026-12-19 (srcversion `50189A3BAE396F349F4F6A8`).
    - Closed by Milestones 465 and 478 (tentative numbers): the safety net ran on GitHub's Intel
      runners instead of the build machine. It ran on the change alone first, and then on the
      combined module of `main`. Neither run found a splat, a leak, or a crash in hvx.
    - The Mac engine has no answer for either key. Its guest reads the arch counter without an
      exit, so the engine cannot add an amount to a read, and it has no counter of the guest's
      branches. arm64 images ignore both keys, so Go's and AWS-LC's FIPS modes still stop there.
    - Load the main module with `HVX_VM_TSC_JITTER`: this needs the user, after every other
      session is told. The main module loaded on 2026-12-19 (srcversion
      `50189A3BAE396F349F4F6A8`) ran an image with the key in Milestone 481 (tentative number). Only the side module `hvxcj` has it now, and it passed the whole suite,
      `hvx_hugeram_test` and the pinned reproducers. With the main module an image with
      `guest.clock_jitter: true` stops before the boot and says why.
    - Run the hvx safety net on the change before that load: the smoke run of syzkaller and the
      suite under KASAN (`hv/hvx/SAFETY.md`). They need the build machine, which did not answer
      during Milestone 454.
    - The Mac engine has no answer for `guest.work_clock`: it has no counter of the guest's
      branches. `guest.clock_jitter` works there since Milestone 481 (tentative number): every
      read of the guest's clock is a trapped read of `CNTPCT_EL0`, so the engine adds the amount.
    - `guest.work_clock` runs only on hosts whose counters count a guest: of GitHub's runners the
      Xeon 6975P-C, 8 of the 28 jobs of Milestone 454. Elsewhere the image is refused before the
      boot, and without the key the crawl watcher of Milestone 452 ends such a run. A faster step
      per exit without a counter was not built (Milestone 454 says why).
    - The rate of 2 ns per user-mode conditional branch is fixed. Branches in the guest kernel
      are not counted, so a guest that computes in its kernel (compression, a file system's
      checksums) gets no time for it.
    - At the merge with the branch of Milestone 452, its open item 253 and its hazard "Programs
      that measure themselves for a fixed time" name `guest.work_clock`. Item 253 says that a
      clock that counts the guest's work would let Syncthing finish on KVM, and the hazard names
      no key.
    - SeaweedFS and authentik still replace their images' FIPS-mode entrypoints. Neither example
      ran again with `guest.clock_jitter: true`.

257. What Milestone 456 (tentative number) left of the work on speed after open item 254.
    - Each other worker of an exploration still boots and provisions the guest. On hvx the
      workers boot at the same time. Vaultwarden's two workers took 15.5 s and
      13.5 s to start, and one worker alone 26.8 s to start. So a copy of the first worker's snapshot
      after provisioning saves no wall time there. On the Mac engine the workers boot one after
      the other when memory is short, and there a copy could help. No engine can copy a worker
      yet. On the bare-metal machine each worker is an engine program of its own, run with sudo.
    - A diagnosis replays a run that ended with an error. The replay reads the services' logs
      at the failing stop, also when the run kept them. For Chatwoot's boot that could not start
      rails, the replay took 278 seconds. Milestone 463 (tentative number) did this part. A
      failed run keeps the agent's events. The diagnosis replays only when the kept files do
      not explain the failure.
    - Without the wait for the disk, `mke2fs` returns before its 3.3 GB reach the disk. The
      kernel then slows the next steps that write, while it writes the data back. In one build,
      the step of the data file system took 38.3 s, where it took 2.6 s with the wait. The
      disk's speed still bounds the build when other programs also write to the disk.
    - Chatwoot's `--auto` without its failed try (Milestone 463, tentative number) built the
      image twice, about 170 seconds apart. `mke2fs` took 52.9 s to 243.3 s in those builds. In
      the builds of the program before, which booted twice in between, it took 5.5 to 27.1 seconds.
    - Chatwoot's first boot under `hydo onboard --auto` ended with `ERROR service start (rails)`:
      rails could not write `/app/tmp` on its read-only root. `--auto` added a tmpfs there,
      which took a second build and boot. The import does not propose that tmpfs before the
      first build. Milestone 463 (tentative number) did this part. `hydo build --check` names
      the folder that the Rails server makes at its start. `--auto` gives it a tmpfs before the
      first build.

258. What Milestone 457 (tentative number) left of KVM fingerprints across CPU vendors.
    Milestone 460 (tentative number) closed four of its parts and moved the rest to open item
    261.
    - Closed: a v3 guest's XSAVE headers. The view reads their x87 and SSE bits as set, and the
      v3 images gave one portable fingerprint on AMD and Intel runners.
    - Closed: several vCPUs. The view reads the flags that MUL leaves undefined. Since then the
      Redis image and a system of two services gave one portable fingerprint on both vendors on 2
      and 4 vCPUs.
    - Closed: the explorer's result cache and `hydo explore --merge`. Runs of the portable form
      share cache entries across vendors, and the merge names no vendors for them.
    - Closed for merged explorations: `hydo repro` takes each failure's CPU from the part that ran
      it.
    - Moved to open item 261: the portable form as the default, the stale FXSAVE copy, and runs
      recorded by hydo 0.2.0 or older. Milestone 474 (tentative number) made the portable form
      the default of an image of the fingerprint epoch 9.

259. What hydo lacked in campaign Q (Milestone 458, tentative number).
    - The campaign took two flaky tests of Apache DataFusion and ran Ballista under faults. The
      examples `datafusion-flaky-20027`, `datafusion-flaky-26354` and `ballista` have the runs.
    - The flaky-test guide's method for a race between threads is a turn sweep on several vCPUs.
      DataFusion's `spill_pool::channel` doctest failed 0 of 93 schedules that way on 2 and 4
      vCPUs. It failed 21 of 60 on one vCPU with two tokio worker threads and `--preempt
      --timing`. The guide does not say when to use one vCPU with more runtime threads than
      vCPUs.
      Closed by Milestone 461 (tentative number): the guide starts with that setting, and `hydo
      explore` of a test program on one vCPU draws `--preempt --timing` by default.
    - A run with a short turn on several vCPUs has no limit in wall time. A test that takes 11.8 s
      at the default turn did not end in 900 s with `hydo run --vcpus 4 "disk=none q=1024 | run"`.
      And `hydo explore --vcpus 4 --turns --timing` ran 0 schedules in 10
      minutes and printed neither the schedule that ran nor its turn length.
      Closed by Milestone 461 (tentative number) on hvx: `--run-limit SECS`, the verdict `ERROR
      host time` that names the short turn, and a line for each run that takes long. The KVM
      and Mac engines stay in open item 262.
    - A guest has at most 8 vCPUs, and nothing makes a program see more CPUs. DataFusion's
      `smj_with_mem_limit_1` fails only on 32-CPU hosts in its report, and no run here failed.
      Moved to open item 262.
    - A parameter of `hydo.yaml` is fixed when the image is built, and `hydo build --set` writes the
      image of every value to the same path. Each variant of a test program, and each setting,
      needed a copy of the example's folder.
      Closed by Milestone 461 (tentative number): such a build goes into the folder
      `params-<name>-<value>`, and `hydo run --set` and `hydo explore --set` take it.
    - The guide's build section shows a Go test only. A Rust test program that loads the C library
      needs the library files in the image, and each Rust example has its own script that fetches
      them from Ubuntu's packages.
      Closed by Milestone 461 (tentative number): the guide has a section for a Rust test. Each
      example still has its own script, and open item 262 keeps a shared one.
    - `hydo onboard --auto` on Ballista 56.0.0's `docker-compose.yml` stopped at its first step,
      2 s after the start, because no service had a resource for `hydo-drive`:
      - The Compose file names `apache/datafusion-ballista-*:latest` on Docker Hub, which has no
        such tag. The project publishes its release images on ghcr.io with the version as the
        tag. The import fell back to a local build, and the machine had no Docker.
      - `deploy.replicas: 2` became one executor, with a warning only.
      - The scheduler serves its OpenAPI description at `/api/openapi.json` while it runs. The
        scan reads only files, and the repository holds none.
      - A query engine has no place to write items and read them back. `hydo-drive` has no
        resource of a query whose right answer it knows from a data set it wrote.

260. What Milestone 459 (tentative number) left of the starved timer interrupt:
    - The report named an older hydo's image of the same project that passed. That image was
      built again before the milestone, so it was not checked. The milestone's MySQL loop is the
      same with the kernels of the epochs 6 and 7 and with 4 GiB of RAM. So neither the kernel
      nor the RAM explains it.
    - An image of the epoch 7 or before waits one second for a starved timer interrupt. A guest
      that waits on the tick count many times then makes one tick per second of guest time. It
      reaches its end, but slowly. Such an image gets the 4 ms rule only when it is built again
      at the epoch 8.
    - The example `examples-mac/times-loop` takes `workload.kind: test` since its merge, because
      the explorer refuses fewer than 4 steps otherwise. That changes its image. Its fingerprints
      in Milestone 459 (`b0ab7a6caab902ac` at epoch 8, `3c75ea52b8e2bbfc` at epoch 7) are to
      measure again on the Mac.

261. What Milestone 460 (tentative number) left of portable KVM fingerprints.
    - Closed by Milestone 474 (tentative number): the portable form is the default of an image
      of the fingerprint epoch 9 (`hydo_image::EpochDefaults::kvm_portable_fp`), and
      `HYDO_KVM_PORTABLE_FP=0` keeps the host's form. It waits for the release that raises the
      epoch and for the re-recording pass of open item 105.
    - Closed by Milestone 474: saved RFLAGS in a general register. Two schedules of the Redis
      example with disk faults ended with RBP `0x2` on Intel and `0x12` on AMD. The view now
      reads the undefined flags of such a register as 0, and both schedules give one portable
      fingerprint on the two vendors.
    - A stale copy of an FXSAVE image whose mask was written over, but whose x87 pointers were
      not, still reads otherwise on the two vendors. Milestone 460 found no sound rule: without
      the mask the pointers are ordinary 8-byte words. Only a guest kernel that clears them
      before each save would remove the source, and that needs a fingerprint epoch.
      Partly closed by Milestone 538 (tentative number). The voting app's .NET worker left such
      a copy on a thread's stack. glibc's lazy-binding trampoline saves FXSAVE there. The next
      frames covered the mask, and Intel's FIP of an earlier x87 instruction stayed. From the
      fingerprint epoch 10 the view reads bytes 6 to 23 as zeros in every block with the shape
      of such a copy (`portable::stale_image_at`). What stays open:
      - Some copies still read otherwise. No run showed one:
        - a copy whose tag byte is not 0, such as a kernel's copy of a task preempted inside x87
          code;
        - a copy whose control word was written over too;
        - FIP or FDP that a program copies elsewhere.
      - The rule cannot see a change in bytes 6 to 23 of a data block with the same shape, for
        example the number 895 followed by two pointers. The voting app's RAM held 80 to 88 such
        blocks in 2 GiB.
      - An image of the epoch 9 or before keeps the old view. There a system like the voting app
        gives one value per CPU vendor: its programs run x87 instructions and bind symbols
        lazily. The voting app has no recorded KVM value.
      - Pulsar's KVM runs give one value per vendor at the epoch 10, with the same `ctl` and
        verdicts (Milestones 544 and 548, tentative numbers). HotSpot saves FXSAVE64 images on
        Java threads' stacks, and later frames cover their control words. Milestone 548 found no
        fix at the source on stock KVM. No CPUID bit, save form or VM exit keeps Intel's FIP out
        of a guest's own image. Guest kernels that zero freed pages, or freed pages and slab
        objects, did not make Pulsar one value. They also made long stretches without an exit,
        whose end as a SPIN is host-timed. Pulsar has no recorded KVM value.
    - The view's blind spots grew. A change of bits 2, 4, 6 or 7 alone in a small number with
      the shape of RFLAGS is not seen, for example 2 against 6. Neither is a change of the x87 or
      SSE bit alone in a v3 guest's XSAVE header.
    - DIV, BSF, and BSR leave CF and OF undefined too. The view reads both as they are, and no run
      showed a difference there.
    - The proof ran the Redis image, the stack, and two v3 images on GitHub's runners, with AMD
      EPYC and Intel Xeon CPUs (Milestone 460 names the models). No run on a hybrid Intel CPU
      and no run on 8 vCPUs was made in the portable form.
    - `hydo repro` compares by verdict across vendors only when the record names the host's CPU.
      A run recorded by hydo 0.2.0 or older has none.
    - Closed by Milestone 464 (tentative number): the stack's reproducer images did not run on 2
      or 4 vCPUs on KVM. Two mysqld threads spun on two vCPUs, each waiting for a thread that
      needed a timer tick, and the engine's turns never moved the clock. Since the parking rule
      the pinned schedule gives its verdict on 2 and 4 vCPUs, and one portable fingerprint on AMD
      and Intel runners. Open item 265 keeps what the rule does not cover.

262. What Milestone 461 (tentative number) left of the flaky tests of open item 259:
    - A guest has at most 8 vCPUs, and nothing makes a program see more CPUs. DataFusion's
      `smj_with_mem_limit_1` fails only on 32-CPU hosts in its report (issue 26354), and no run
      on 1 to 8 vCPUs failed.
    - The option `--run-limit` is the hvx engine's. On KVM a run ends at its exit budget or at
      `HYDO_KVM_CRAWL_SECS`. No run of a short KVM turn was measured.
      Closed by Milestone 462 (tentative number): `--run-limit` sets the KVM engine's
      `HYDO_KVM_WALL_SECS` and the Mac engine's `HVM_WALL_SECS`. A phase whose guest clock moved
      less than a hundredth of the host time ends with `ERROR host time`. On KVM the Redis example
      on 4 vCPUs took 2 s with `q=1` and 3 s at the default turn, so a short turn is no reason
      there. What stays open is in open item 263.
    - The limit counts each phase of a run (the workload, the checks, the recovery), not the whole
      run. A run at the default turn that reaches it still ends with `TIMEOUT <phase>`, which the
      explorer shrinks.
    - On the 26354 example, `--turns` on 4 vCPUs drew 4 turns in 20 schedules that did not end in
      120 s: `q=91`, `q=1262`, `q=6218` and `q=9096`. The explorer draws turns of 1 to 10,000
      branches for one schedule in ten, whatever the test's length.
    - Each Rust example fetches the C library's files with a script of its own (`build-test.sh` of
      `datafusion-flaky-20027`, `datafusion-flaky-26354` and `qdrant-flaky-10200`). hydo has no
      shared command or manifest key for them.
    - The explorer's default `--preempt --timing` applies only to a test program on one vCPU. A
      test program explored on several vCPUs without an option still draws one schedule.

263. What Milestone 462 (tentative number) left of the limit of host time on the KVM and Mac
    engines:
    - The KVM and Mac engines have no limit unless `--run-limit` gives one. Without it, a run whose
      guest clock crawls goes on for hours. On KVM a workload that computed until 20 s of its own
      clock had passed had not ended after 3,600 s. A default such as hvx's 900 s would end real
      runs, for example Twenty's runs of 1,089 to 1,913 s on KVM (Milestone 452).
    - A phase out of host time whose guest clock moved less than a hundredth of the host time is
      not run. An endless loop of the system that computes between VM exits ends the same way,
      so on these engines it is not reported as `TIMEOUT`.
    - The Mac engine has no watcher of a crawling clock, as KVM has since Milestone 452. It names
      a slow clock only at the limit.

    Closed by Milestone 469 (tentative number):
    - The KVM and Mac engines end a phase after 7,200 s of host time by default
      (`hydo_engine_proto::DEFAULT_WALL_SECS`; `HYDO_KVM_WALL_SECS=0` or `HVM_WALL_SECS=0` turns it
      off). The longest real runs on these engines, Twenty's on KVM, took 1,089 to 2,268 s for
      the whole run (Milestone 452).
    - The Mac engine has the crawl watcher (`HVM_CRAWL_SECS`, 300 s, 0 off). It is the KVM
      engine's watcher, which moved to `hydo_engine_proto::crawl`. Both engines measure each phase
      afresh, so a crawl of an earlier run of the same engine counts nothing.
    - The middle point is kept by decision. A phase whose clock crawls cannot tell an endless
      loop of the system from a program that waits for a time of its own clock. The system's own
      limits count guest time, so it did not get the time that they need, and the run is not
      run. When the watcher measured the crawl, the verdict names the address where the guest
      computed, which tells whose code it is. A system that hangs and waits gets its guest time,
      because an idle guest's clock jumps to its next timer. On the Mac a stopped Redis and a
      check that waited for it ended with `TIMEOUT check`, after the guest's clock had moved
      3,189,516 s in 60 s of host time.
    - On KVM a crawling workload ended after 332 s, and on the Mac one ended after 338 s, each as
      the watcher's SPIN. What stays open is in open item 269.

265. What Milestone 464 (tentative number) left of spinning vCPUs on KVM.
    - The parking rule parks a vCPU only at a loop that the spin observer proves by its registers.
      Such a loop stores nothing. A loop that the full-state cycles prove stores the same bytes in
      each pass, and a counter loop changes a register in each pass. When every vCPU that can run
      waits in such loops, the vCPUs still take turns without moving the clock. The run then ends
      as a SPIN after `HYDO_KVM_CRAWL_SECS`. No run showed it. Milestone 466 (tentative number)
      left it open. A parked vCPU looks again before each turn. For such a loop that look is a
      full-state proof, with a dirty-page log and a single-stepped period.
      That proof also counts on one vCPU: no other vCPU writes RAM during a pass. With several
      vCPUs the rule needs a proof that holds while the other vCPUs run.
    - Closed by Milestone 466 (tentative number): `hydo inspect stacks <run dir> --at end` refused
      a run that the engine ended as a SPIN. Now such a run keeps every thread's stack from the
      engine's last stop (`stacks-at-end.json`), and the command and the diagnosis read it.

267. What Milestone 467 (tentative number) left of the work on a boot's time on hvx.
    - The guest kernel waits about one second of guest time, twice in every boot, for the CMOS
      clock. The module answers a read of an unhandled port with all bits set. So the clock's
      update-in-progress bit never clears, and the kernel prints `Unable to read current time
      from RTC` after its wait. The two waits take about 175,600 of the 186,248 stops of the
      Vaultwarden example's boot. After the milestone they take about 3 s of its 5.5 s.
    - A clock port that answers is a change of the module that every guest sees. So it needs a
      reload of the main module and the next fingerprint epoch. Milestone 470 (tentative number)
      added the clock to the module (`HVX_VM_CMOS_CLOCK`) and keyed it on the fingerprint epoch
      9. The main module's reload and the epoch are open item 270.
    - Since Milestone 468 (tentative number) the KVM engine and the Mac engine also skip the
      stops after `QUIET`. They stop every 64 exits, so a boot and run of the Redis example make
      about 410 stops. The skipped stops saved 0.01 s per run on KVM and 0.002 s on the Mac.
      Their time is the guest's own. The engine's phase is 1.7 s of a KVM run of 1.9 s, and
      1.0 s of a Mac run of 3 s. The host waits take 0.03 s and 0.02 s of it.
    - Each stop is still a run call of the module: about 16 µs of host time for 16 events in the
      kernel's wait. Fewer, longer run calls would move the stops at which the host sees a
      line, so they need the next fingerprint epoch. Milestone 476 (tentative number) measured
      a run call at about 4 µs of host time beyond the guest's own. That is about 0.5 s of
      Chatwoot's boot of the epoch 9 (119,084 calls), and about 3 s of its run. The milestone
      left the run calls as they are.
    - Chatwoot's boot is mostly the guest's own work: 73 s of its 78 s are run calls. Of these,
      17 s are the module's single steps that land a tick on its branch. A smaller landing
      margin is a change of the module. Milestone 476 (tentative number) lands a tick at the
      guest's next retired exit from the fingerprint epoch 9, and the rest with half the margin
      (open items 270 and 276).
    - The hvx fingerprints (`wfp`, `fp`) hash guest RAM as one FNV-1a chain on one thread. That
      takes about 2 s each for Chatwoot's 3 GiB at every run's end. The Mac engine and KVM hash
      a tree of page hashes on several cores since the fingerprint epoch 4. hvx could do the
      same only at the next fingerprint epoch. Milestone 470 keyed the tree hash on the epoch 9
      (open item 270).
    - An exploration's runs gain little. In two rounds of 12 seeds of the Vaultwarden example,
      the runs took 76.4 s and 62.1 s before, and 77.2 s and 64.1 s after. A run's stops more
      often bring lines, and its time is mostly the guest's.
    - Other sessions used the bare-metal machine during the measurements. A run's guest then ran
      up to 30 % slower in some rounds than in others, more than the change in a run's own time.
    - On KVM an image that starts s6-overlay's `/init` under `pid_namespace: true` never
      finished its boot. That happened on AMD runners and on Intel runners. That was Syncthing of the LinuxServer
      project. Redis under the key passed, and the Mac ran the same image (Milestone 451 has the
      runs). The next step
      is a run with `HYDO_KVM_TRACE` on a KVM machine, to see where the guest is.

269. What Milestone 469 (tentative number) left of the crawl watcher and the default limit:
    - A window of 30 s with a faster clock restarts the count. On the Mac
      a shell loop that crawled had such a window: the guest's kernel read its clock about
      100,000 times in a row, 273 ms of guest time. The run then ended as a plain SPIN in the
      kernel's memory reclaim, 10 s without an exit. An awk loop did neither. Neither the
      kernel's reads nor the reclaim were traced to their cause.
      Closed by Milestone 471 (tentative number): the shell's loop unmapped memory, and the
      guest's kernel frees its records of each unmapped region through RCU after a timer tick.
      The tick needs guest time, which the loop's work between exits does not give. When a tick
      came, the kernel ran about 3 million RCU callbacks and read its clock once per 32 of them,
      an exit each. Without a tick for minutes the records filled the guest's RAM, and the
      kernel's reclaim, which cannot free them, ran without an exit. Both are effects of the crawl.
      One window whose clock moved now pauses a crawl, and two in a row end it. A SPIN of one
      stretch without an exit after a crawl comes with the watcher's own SPIN line, which names
      the crawl. The engine cannot give the loop's work guest time on the Mac (open item 13).
    - The default of 7,200 s rests on Twenty's runs of Milestone 452, which were not run again with
      it. The longest recorded runs that ran with it took 85 s on KVM and 19 s on the Mac.

270. What Milestone 470 (tentative number) left of the CMOS clock and the RAM's tree on hvx.
    - Closed by Milestone 478 (tentative number): the main module on the bare-metal machine has
      the clock since 2026-12-19 (srcversion `50189A3BAE396F349F4F6A8`). A host that loads the
      module that 0.13.0 ships still refuses images of the epoch 9. So a release that raises the
      epoch to 9 must ship the module of `main`.
    - Closed by Milestone 497 (tentative number): `hydo_image::EPOCH` is 9, and its pass
      re-recorded every hvx value (docs/REBASELINE.md section 45). The release that ships it must
      ship the module of `main`.
    - Closed by Milestone 474 (tentative number): the KVM engine needs no CMOS clock. Its guest
      kernel takes the wall clock from the engine's port `0x5e4` and has no RTC driver, so it
      never reads the ports `0x70` and `0x71`. Boots traced on AMD and Intel runners touched no
      unknown port but `0x87`, twice, and an image of the epoch 9 boots as one of the epoch 8.
    - The data partition's part of an hvx fingerprint is still one FNV-1a chain. With
      Chatwoot's image the whole fingerprint took 0.23 s with the RAM's tree, so the partition
      costs little there.
    - The clock raises no interrupt, and it keeps a write of the time without reading it back.
      A guest that sets the clock (an NTP daemon every 11 minutes) reads the virtual TSC's time.
    - Done at the merge of Milestones 465 and 470: `hv/hvx/safety/build-debug.sh` lists
      `hvx_cmos_test`.
    - Milestone 476 (tentative number) keys a third change on the epoch 9, the ticks at the
      guest's exits (`HVX_VM_EXIT_TICK`). Closed by the reload of 2026-12-21: the main module
      (srcversion `51C0F04A0EDB55BDFBAFA72`, `main` at `f7cd48be5`) has both flags, so images of
      the epoch 9 run on hvx. `deploy-metal.sh load` printed `ALL PASS (40 checks)`.
    - Closed by the 0.14.0 release: `hydo/dist/linux/module/` holds the module of `main` at
      `921a64f50` (srcversion `0A6E3C6949244C0115815E0`), so a user who installs 0.14.0's module
      runs images of the epoch 9 on hvx.

272. What Milestone 472 (tentative number) left of the speed of `hydo onboard --auto` on KVM.
    - The import's guess of guest RAM is too small for Twenty: 1,280 MiB for services that use
      about 2,100 MiB. The kernel's out-of-memory killer ended the server. On KVM the first run
      then used up the engine's exit budget of 50 million exits in 994 s. Since the
      milestone `--auto` doubles the RAM after it, but the 994 s stay. The host could end such
      a run at the first kill that hydo did not send, or the import could guess from the
      images' memory needs.
    - Most of a run's time is now the guest's work and its exits. Vaultwarden's exploration
      makes 4.75 million exits, 3.77 million of them bytes that the agent writes to the console.
      On a runner an exit takes about 13 µs in `KVM_RUN` and 1.8 µs for its completion. Fewer exits
      per byte (a console with a FIFO, or coalesced port writes) would move every KVM
      fingerprint, so it waits for a fingerprint epoch.
    - The completion of each I/O, MMIO and MSR exit is a second `KVM_RUN`: 4.2 % to 9.4 % of the
      time in the runs measured. The engine could complete an instruction only before a decision
      that needs it. Then it would see a string I/O instruction's next part at another place,
      so that change needs a proof that no stop and no interrupt moves.
    - The full-state looks still take 42 s of 217 s in Twenty's first run on an AMD EPYC 9V74,
      3.1 million arrivals at the kicks' instructions. Each arrival is an exit to the engine.
    - An exit-free stretch is kicked after 5 ms (`HYDO_KVM_SPIN_MS`). Its looks take about as
      long as the stretch ran freely (Milestone 265), so a Node.js service's computing still
      runs about twice as long on KVM.
    - Manifests that the import wrote before the milestone keep `chpst -u <user>` in a
      readiness check of a service whose user is not root. At the fingerprint epoch 8 that
      check never passes. Since hydo 0.13.1 `hydo build --check` warns of it and names the words
      to remove. Done at the merge of Milestones 476 to 483: the examples `lago`, `baserow`
      and `directus` (its `hydo-compose.yaml`) of `hydo/onboard/examples` no longer have such
      checks. Their setup jobs keep `chpst -u`, as the import still writes it for a job.
    - `HYDO_KVM_PHASES` counts only the engine. The host's side of a stop (the controller, the
      resource account's read of a dump) shows only as the engine's wait.

276. What Milestone 476 (tentative number) left of the single steps that land a tick on hvx.
    - The main module has `HVX_VM_EXIT_TICK` since its reload on 2026-12-21 (srcversion
      `51C0F04A0EDB55BDFBAFA72`). Before, only the side module `hvxtl` had it.
    - Most of a boot's ticks still land by single steps, because a kernel boot computes for long
      stretches without a retired exit. The Redis example's boot found an exit for 22 of its 229
      ticks, and Chatwoot's for 3,191 of its 18,096. Chatwoot's boot still spends about 7 s in
      steps.
    - In the Vaultwarden example's boot, 43 % of the steps step a REP string instruction. Each
      iteration is one exit, in the last 128 branches before a target. A hop over such a stretch
      needs more branches left than the largest skid, so the module steps them.
    - The margin of 128 branches trusts the skid measured on the bare-metal machine's CPU. It
      was at most 40 branches in this milestone's boots, 49 in Linux, and 107 in a crafted loop.
      No other CPU model was measured. An overshoot makes the run one that may not repeat, and the
      engine then prints `ticks of the branch clock overshot their landing`.
    - A VM with several vCPUs and the in-kernel scheduler ignores the flag. Its turn ends land
      exactly, as before.
    - A run call costs about 4 µs of host time beyond the guest's own. Fewer, longer run calls
      would save about 0.5 s of Chatwoot's boot and about 3 s of its run. They would also move
      the stops at which the host sees a line, so they need a fingerprint epoch.
    - A latest landing of 262,144 branches instead of 65,536 would land more ticks at exits.
      Chatwoot's boot and run would spend 1.8 s and 1.4 s less in steps, and its ticks would
      come up to a quarter of a tick's period late.

277. What `hydo onboard --auto` lacked on the three apps of campaign R (Milestone 477, tentative
    number). Umami 3.5.1 stopped at step 4 after 2 minutes 28 seconds. Docmost 0.98.1 stopped at
    step 4 after 2 minutes 36 seconds, and again after 3 minutes 8 seconds with the secret that
    its README asks for. PhotoPrism stopped at step 4 after 4 minutes 55 seconds. Each example's
    RESULTS.md has the runs.
    - Closed by Milestone 472 (tentative number), merged before this item. The import no longer
      writes `chpst -u` into a readiness check. `hydo build --check` warns of one that an older
      import wrote (open item 272). What campaign R saw: a Compose healthcheck of an image with a
      non-root user never passed at the fingerprint epoch 8. The import wrote it as `hydo-oci
      <service> /.hydo/busybox chpst -u <user> ...`. Since epoch 8, `hydo-oci` itself runs a
      readiness check as the service's user (Milestone 431, `hydo-build/src/oci.rs:2694-2703`). So the
      inner `chpst` runs as that user and ends with `chpst: setgroups: Operation not permitted`.
      Umami's check failed 60 tries of 60 in its last minute. The diagnosis ran the check once
      more as root, where it passed, and did not say that the users differed.
      Umami ran on that fix in Milestone 479 (tentative number). Its run without faults passed
      after 104 s, without a hand edit.
    - The scan reads no Next.js route files. Umami's whole API is `export async function POST`
      in `src/app/api/**/route.ts`, the layout of Next.js's App Router.
      Closed by Milestone 479 (tentative number): the scan reads the App Router's
      `app/**/route.ts` and the Pages Router's `pages/api/**`.
    - For Docmost the scan chose `POST /attachments/delete`, a delete, without the prefix
      `/api` that `app.setGlobalPrefix` gives every NestJS route. Docmost's data routes are
      `POST /api/pages/create` and `POST /api/pages/update`, and they need a workspace and a
      sign-in (`POST /api/auth/setup`). So `--auto` left Docmost out and tested PostgreSQL and
      Redis.
      Closed by Milestone 479 (tentative number), but for the sign-in. The scan adds NestJS's
      global prefix. The trial write takes a route that makes an item, never one that removes
      an item. Docmost's plan names `POST /api/attachments/upload-image`. Its first user
      is made by a request, so its API stays a comment of the plan (open item 279).
    - PhotoPrism's Compose file names its administrator (`PHOTOPRISM_ADMIN_USER`,
      `PHOTOPRISM_ADMIN_PASSWORD`), and its OpenAPI description has `POST /api/v1/session`.
      `--auto` did not sign in, and its trial write got `401`. Its write was a `PUT` of an
      album with an id that the client chose, but only `POST /api/v1/albums` makes an album.
      Closed by Milestone 479 (tentative number). The client signs in as the administrator that
      the Compose file names, through the description's sign-in operation. A `POST` that makes
      items comes before a `PUT` of a client's id. PhotoPrism's run without faults passed
      after 178 s.
    - Docmost's Compose file has the placeholder `APP_SECRET: 'REPLACE_WITH_LONG_SECRET'`,
      which Docmost refuses at its start. `--auto` kept it. The diagnosis named the reason well.
      Closed by Milestone 479 (tentative number): the import gives a placeholder secret a test
      value in the form that the documentation names.
    - Docmost writes its web app's `index.html` at every start
      (`apps/server/src/integrations/static/static.module.ts:66-73`). On the read-only root the
      start failed with `Application failed to start`, and its logger left out the error. The
      folder belongs to the service's user, so the build's warning about folders that every
      user may write did not name it. `--auto` finds a write to the read-only root only in the
      logs, so it named nothing. The run kept only the last of nine starts' output: two lines.
      Closed by Milestone 479 (tentative number), but for the kept output (open item 279). A
      service that exits at its start while its logs name no cause gets `writable: overlay`
      once. Docmost's run without faults then passed after 216 s.
    - The import warned for Docmost and PhotoPrism that "the variables come from
      .env.example", but neither Compose file uses a variable.
      Closed by Milestone 479 (tentative number): the import reads an example `.env` only for a
      Compose file that uses a variable.
    - PhotoPrism's root of 3,776 MiB leaves a data disk of 256 MiB in the 4,096 MiB that hvx
      maps. `--auto` made it so by itself, and photos would not fit.

278. What Milestone 490 (tentative number) left of the host time of a many-service run on hvx and
    KVM. A run of `hydo/onboard/examples/many-services` took 29 s to 33 s on hvx after it. The
    guest's own work took 22.6 s of that time. Milestone 490 in `docs/HISTORY.md` has the runs.

    - Each run hashes guest RAM twice for its fingerprints: 2.3 s for 5,888 MiB on hvx. From the
      fingerprint epoch 9, RAM is hashed by its tree (Milestone 470).
    - The snapshots S0 and S1 took 1.5 s on hvx, and the VM's setup took 1.0 s.
    - On a KVM runner, the first `debugfs` start of a process took 3.0 s and 3.5 s. It reads the
      image's file system metadata from the disk for the first time.
    - No run of an image with a client partition was measured. The test
      `the_reader_answers_as_one_debugfs_per_file` covers the client partition's `.plan`.

279. What Milestone 479 (tentative number) left of `hydo onboard --auto`'s run without faults on
    apps that it has never seen. The number may change at the merge. Open item 277 (campaign R)
    has the gaps that the milestone took up.
    - Done in Milestone 493 (tentative number): a first user that a setup or sign-up request
      makes, or a default account that the README documents, gets a sign-in. Docmost's and
      Umami's own APIs are resources of the plan. Item 288 has what that milestone left.
    - `writable: overlay` after an exit without a named cause is a guess. A service that exits for
      another cause that its log does not name costs one more build and run. Docmost's cause is
      known from its source only: its logger drops the error of its write of `index.html`.
    - A run keeps only the last start's output in `logs/<service>.log`. The diagnosis reads the
      earlier starts' `.log.old` in the guest, but `--auto` reads the kept folder. Docmost's nine
      starts left two lines.
    - A secret that a program refuses without naming its variable is not found. An example is
      Laravel's `Unsupported cipher or incorrect key length`. The import takes such a secret's
      length only from its placeholder or the documentation (`SomeRandomStringOf32CharsExactly`
      gives 32 characters).
    - The request body of a create from an OpenAPI description has every optional field. Fields
      such as an order or a country code get the item's value, and an app that checks them
      refuses the write.
    - A Next.js catch-all route (`[...slug]`, Payload's whole API) has a parameter in its path,
      and the trial write takes no such route.
    - Investigated after the milestone. Gotify's first exploration failed 6 of 20 schedules,
      because a power cut rolls back the last user that the API acknowledged. SQLite's rollback
      journal with `synchronous = NORMAL` does not sync the delete of the journal that ends a
      commit. The folder `hydo/onboard/examples/gotify/auto` and its `RESULTS.md` have the runs.
    - `--auto` fitted PhotoPrism's disk with a data disk of 256 MiB beside its root of 3,776
      MiB, too small for photos (item 277).
    - Closed by Milestone 512 (tentative number): the variable `HOSTNAME` reaches an image
      service with `guest.hostname_env`, the default from the fingerprint epoch 10. A Compose
      file's `hostname:` does since Milestone 488 (tentative number), in a `network: bridge`
      system with `guest.service_hostnames`.

280. What Milestone 480 (tentative number) left of the bounds on hvx's loops with interrupts off.
    - Closed by the reload of 2026-12-21: the main module (srcversion
      `51C0F04A0EDB55BDFBAFA72`, `main` at `f7cd48be5`) has the bounds. The module before it held
      a host CPU with interrupts off on a snapshot whose branch count was far past its next tick,
      with the in-kernel scheduler.
    - A guest that never leaves a state with interrupt blocking still keeps the run loop from
      giving the CPU back to the host scheduler. After this milestone only an NMI's blocking
      lasts longer than one instruction, and no NMI reaches a guest. A new path that delivers
      NMIs, for example NMI IPIs between vCPUs (open item 4), needs the same check again.

281. What Milestone 485 (tentative number) left of a user's onboarding with 0.13.1 on the Mac.
    - Milestone 487 (tentative number): `hydo run` and `hydo explore` name a guest that used far
      less than its size, and `hydo onboard --auto` lowers a new manifest's `guest.ram_mib`. The
      import still guesses the RAM. A person changes an existing manifest by hand. The kernel's
      part is measured at the run's RAM, so the suggestion errs a little high for a smaller
      guest. The explorer still counts twice the guest's RAM per worker on macOS 27. A snapshot
      now holds only the pages the guest wrote, so a measured count would allow more workers.
    - Docker Desktop does not share folders under `/private/tmp` with its VM: a bind mount of
      such a folder is empty in the container. The guide's recipe for a seeded database uses a
      bind mount of `$PWD/init`, which works in a project folder.
    - Variables of a composer command (`HYDO_CMD_ID`, `HYDO_SEED`, `HYDO_ROUND`) and
      `HYDO_FAULTS` do not reach a process that `hydo-oci` starts. Passing them changes the
      launcher's bytes, so it waits for a fingerprint epoch.
    - The marketplace of Claude Code follows the repository's `main` branch. A release tag pushed
      before `main` leaves Claude Code users one release behind until `main` is pushed. On
      2026-12-19 the published `main` still listed 0.13.0.

282. What Milestone 486 (tentative number) measured of a many-service run on the Mac and did not
    change. Each number comes from a run without faults of the example
    `hydo/onboard/examples-mac/many-services`. It has 16 image services and a guest of 5,888 MiB.
    After the milestone's change, such a run takes 41 s to 57 s of host time.
    - The engine spent about 13 s of a run on the snapshots S0 and S1. It keeps their guest RAM
      in files, because `HVM_RAM_SHARE` is off by default on macOS 27 and later. The calls that
      took the time were `pwrite` (5.7 s), `memcmp` (4.4 s), `memmove` (1.8 s) and
      `hv_vm_protect` (1.5 s). A run without a power cut and without `hydo inspect` uses neither
      snapshot. The host asks for them at the controlled boot's steps. So leaving them out needs
      a proof that every fingerprint stays.
    - Closed by Milestone 511 (tentative number): the resource account dumped the whole guest
      RAM at the run's end (Milestone 406), and the dump took 10.5 s. The Mac engine now reads
      the account from guest RAM itself and writes no dump.
    - MySQL's first start is 2,186,432 of the boot's 2,614,208 exits (84%). The guest does this
      work in every boot. An image whose data directory is already made (a seeded image) skips
      it.
    - Services that depend only on services before them still start one after the other. Each of
      the 13 small services waited until the one before it was ready. Their starts took 271,744
      exits, 10% of the boot's. Nine of them were ready only at the second poll, one second of
      guest time later. The Mac engine passes an idle second in one exit, so this costs little
      host time here. Compose starts such services together. The import could write
      `start_after: started` for them, which changes the manifests that it writes and so their
      fingerprints.
    - Closed by Milestone 490 (tentative number), merged before this item: on hvx and KVM,
      `hydo` reads an x86_64 image's own files with two `debugfs` starts per process.

283. What Milestone 484 (tentative number) left of the diagnosis of a used-up exit budget.
    - hvx has no exit budget and no count of a phase's last exits. Its VM loop runs in the
      kernel module, so the count needs a module change. A phase out of time keeps only the
      stacks of Milestone 466.
    - The KVM engine's count ran only on its scripted vCPU, not on a KVM host.
    - A user-mode address is named by a frame's function in the stacks at the engine's end, or
      else by the program that a vCPU ran there. A program and the offset in it would need the
      process's memory map from the dump.
    - The rule of the stuck case rests on Milestone 459's hang and the scripted vCPU. A device
      that raises its interrupt in a loop while the timer still ticks is judged busy.

284. What Milestone 481 (tentative number) left of seeded counter reads and AWS-LC's jitter source.
    - Run the example `rustls-entropy` on KVM, with and without the key, each schedule twice. The
      KVM engine did not change, but the example did not run there: `explore.yml` stopped in its
      release setup on GitHub's `main` (`0fcb4602`), and the branch `release-0.13.1` has no
      Milestone 454. After the merge is pushed, run `explore.yml` with the example
      `hydo/onboard/examples/rustls-entropy` and `prepare: sh build.sh x86_64`.
    - Milestone 489 (tentative number) finds the programs before the first run: `hydo build
      --check` warns, and `hydo onboard --auto` and `hydo compose` set the key in a manifest that
      they write. It also names a program that a workload command starts. The build looks up only the words of
      a service's command. So it does not find a program that an entrypoint script starts by a
      variable or a relative path.

285. What Milestone 482 (tentative number) left of the guest's host name and of images saved from
    the local Docker.
    - Closed by Milestone 497 (tentative number): the 120 example manifests whose own
      `/etc/hosts` did not name the guest's host name have the line `127.0.1.1 hvm (none)`. Their
      images moved with the fingerprint epoch 9 (docs/REBASELINE.md section 45).
    - The host name resolves to the loopback address 127.0.1.1, not to the service's own
      address as in Docker. A program that sends its peers the address of its own host name
      sends them an address that answers only inside its own namespace. Milestone 488
      (tentative number) gives each service of a `network: bridge` system its own host name at
      its own address (`guest.service_hostnames`, the default from the fingerprint epoch 9).
      A `network: loopback` system keeps one host name. `hydo k8s` gives each init container of
      a pod a host name of its own, not the pod's. Milestone 492 (tentative number) proved it
      with a three-node RabbitMQ cluster on hvx and KVM, and ran every `network: bridge` example
      with the keys (item 289).
    - Done by Milestone 497 (tentative number): at the fingerprint epoch 9, `guest.hosts_own_name`
      puts one more line into the `/etc/hosts` of every image without a `root.text` one, and into
      every image service's tree. The pass re-recorded the moved values (docs/REBASELINE.md
      section 45).
    - An image of a Compose `build:` service (`local_build: true`) is built again only when its
      file is missing. A change of its sources still leaves the old file, without a warning.
      Milestone 488 (tentative number) closes it. fetch-images.sh builds the file again and
      keeps it when Docker's cache gives the same image. `hydo build` warns of a changed build
      context or local image. Its context walk follows `.dockerignore` only in part (no `!`
      lines).
    - Done by Milestone 497 (tentative number): at the fingerprint epoch 9,
      `guest.service_hostnames` is on for every `network: bridge` image. Its services run in UTS
      namespaces of their own, and its arm64 and KVM images boot the kernels for containers. The
      pass re-recorded the moved values (docs/REBASELINE.md section 45).

286. What Milestone 494 (tentative number) left of the record of a run's hvx device.
    - The explorer records the configured device, not the device that each worker's engine
      opened. Its engines print the device's line, but the explorer does not compare it with
      `HVX_DEV`, as `hydo run` does.
    - `hydo run` takes the device only from `HVX_DEV`. A `--device` option would put the choice
      on the command line, where a script's reader sees it.
    - Milestone 476's `hydo-bench rebaseline --check` with `HVX_DEV=/dev/hvxtl` and the
      rel080 pinned reproducers of Milestones 476 and 480 ran on the main module. This
      milestone ran the four pinned reproducers on `main`'s `hvx.c` as a side module. Milestone
      480's `hvx.c` is not merged, and its own values on a side module wait for a run after the
      merge with `hv/hvx/gc/side-suite.sh`, which now checks the device.
    - The scripts that are not committed (each milestone's `tools/` folder on the bare-metal
      machine) check nothing. A script that runs `hydo` of a release before this milestone as a
      user still reaches the main module through `~/bin/hvx-run`.
    - Closed by Milestone 502 (tentative number): `hydo run` and `hydo explore` take `--device
      PATH`, which sets `HVX_DEV`. The explorer and `hydo-bench`'s pools read the device line of
      each worker's engine when the worker starts, and stop when it names another device. The
      explorer still records the configured device. It is the device of every worker now,
      because a worker on another device stops the exploration.

287. What Milestone 491 (tentative number) left of the record of the guest's last exits on hvx.
    - Closed by the reload of 2026-12-22: the main module (srcversion `0A6E3C6949244C0115815E0`,
      `main` at `921a64f50`) has `HVX_VM_EXIT_WINDOW`, and `deploy-metal.sh load` printed `ALL
      PASS (41 checks)`. hydo 0.14.0 ships this module's source.
    - With the flag on, every exit the guest makes costs one or two more VMREADs (the guest's
      CPL, and for an I/O or EPT exit its port or address). `hvx_exitwin_test` measured no
      difference. A run of 80,002 exits took 0.03 s on the bare-metal machine with the flag and
      without. In the debug VM on a runner it took 27.01 s without and 27.15 s with. No Linux
      run measured the cost.
    - The debug VM on a runner's Xeon 6975P-C has 6,600 s, and the new module used up to 6,319 s.
      Most of it is the 5 tests of the PMU clock, which time out at 900 s each there. The next
      test that adds 5 minutes passes the limit.
    - Closed by Milestone 502 (tentative number): the debug VM's init reads `hvx_pmu_test`'s
      first branch count. On a host whose PMU is not exact, the 6 tests of the PMU clock print
      a SKIP line and take no time. Both bundles boot the same init, so they skip the same
      tests.
    - The summary covers the phase's last tenth of host time, or the last 65,536 events when that
      tenth had fewer. A guest that makes many exits per millisecond of its clock can give a
      window of less than 100 ms of its clock. Below 1,000,000 exits the rule of Milestone 484
      calls such a window busy.
    - The stuck case on hvx ran only through the testing parameter `test_starve_timer` of the
      side module, which holds the LAPIC timer's interrupt back. No real loop of the module or of
      a device was seen.
    - The record does not count the I/O ports by device, as the KVM engine's summary does. The
      ring has each I/O exit's port, so the summary could split them.
    - Closed by Milestone 494 (tentative number), merged before this item. A `hydo run` that a
      user starts with `HVX_DEV` set ran its engine through `sudo env`. That dropped the
      variable, so the engine opened the main module `/dev/hvx`. The engine now gets
      `HVX_DEV=<device>` among the words after `sudo env`, names the device it opened, and `hydo
      run` stops when that is another device (open item 286).

288. What Milestone 493 (tentative number) left of `--auto`'s first user. The number may change
    at the merge.
    - Done in Milestone 495 (tentative number): an empty data-disk folder of a service that is
      not root belongs to that service's user. The import writes `owner: user` for it. A create
      body leaves out the fields that the server sets. Vikunja's first run passes with no hand
      edit.
    - The owner is given only to an empty folder. A bind of a folder that exists is copied into
      the read-only root, as before, and a service that writes there still needs a volume.
    - Done in Milestone 496 (tentative number): a service that starts as root and switches to
      another user in its entrypoint script gets `owner:` from `--auto`. `hydo build --check` reads the script from the image's
      layers. A switch in a program that is not a shell script, or in a script that the
      entrypoint calls, is not found.
    - Done in Milestone 501 (tentative number): the check follows the entrypoint through an init
      (`tini`, `dumb-init`) and two levels of scripts that it starts. These are `exec "$@"`,
      `exec`, `source`, a script by its path, and `s6-svscan` and `runsvdir` folders. A switch in a program
      that is not a shell script (a Python entrypoint) is
      still not found. A script that a shell function or `$(...)` names is not followed.
    - Vikunja's acknowledged label was gone after a pause, a clock step back and a power cut, in
      5 of 20 schedules. Vikunja keeps its labels in SQLite. Not investigated.
    - A default account counts only when one line of a README or of a page under `docs/` names
      the user and the password, next to a word such as `default`, `login` or `account`. A table
      of variables or a screenshot of the sign-in page is not read.
    - The body reader knows NestJS classes and zod objects. Express's `req.body` fields, Python's
      Pydantic models and Go's structs are not read, so such a route's body stays a guess.
    - Done in Milestone 496: a description's setup body that takes a token reads it first from
      up to three `GET`s and keeps it (Metabase's `setup-token`). Without a description, the
      route scan lists no `GET`, so a setup route of the scan gets no token. The scan does not
      read Clojure routes.
    - Done in Milestone 501 (tentative number): the route scan lists `GET` routes when a setup
      route's body takes a token. The plan reads the token from up to three of them. No
      famous app was found whose setup takes such a token without an OpenAPI description; the
      proof used hydo's own small example. A token that only the server's log gives (Pangolin)
      or that a header carries (BookOrbit) is not read.
    - Done in Milestone 496: the trial write takes the collection that looks most like the
      app's main item. A `setup` line makes the item that a required reference names (Docmost's
      pages in a new space). An item that needs another reference is not made. Neither is an
      item under a path parameter (Vikunja's tasks under `/projects/{id}/tasks`). Such a
      collection is left out.
    - Done in Milestone 501 (tentative number): an item under one or two path parameters is made
      after its parents. A required reference of a description's body gets its item from a
      `setup` line. An item that the README names scores higher than the item that holds it
      (Vikunja's tasks in projects). A route of the scan under a parameter takes only a parent
      whose own body names no other item. It also takes a read of one item that the scan lists
      among the write routes.
    - A default account of the guide is read from any line that names a user and a password next
      to a word such as `login`. Metabase's documentation gives two wrong ones, which the plan
      keeps as later alternatives after the first user.

289. What Milestone 492 (tentative number) left of the check of the epoch-9 host name defaults.
    - The Mac engine was not checked but for the Redis bridge (`hvm/redis-bridge`, 9 of 9
      verdicts the same). The Mac's disk filled up. The voting app (`hvm/voting`,
      `compose-voting/hydo-mac.yaml`) and every onboarded example wait for a Mac run with the keys,
      which boots the kernels for containers there.
    - Eight folders with `network: bridge` were run on no engine: their builds need what neither
      the bare-metal machine nor a GitHub runner had ready. ballista and restate need Rust's musl
      target, payload pnpm, strapi Node 22, web-shop npm, and compose-voting-browser a browser.
      medusa and temporal need Docker, which the bare-metal machine lacks. On a runner, temporal's
      client build did not resolve the Go SDK, and medusa's saved image did not match its
      `image_ref`.
      temporal's image looks up its own host name (`getent hosts $(hostname)`), and its manifest
      sets the address by hand.
    - Erlang does not run on the Mac engine: three RabbitMQ nodes ended `ERROR boot: SPIN`, with
      `erts_aux_1` running without VM exits, with and without the keys and with `+sbwt none
      +sbwtdcpu none +sbwtdio none`. On KVM the RabbitMQ example, plane, pulsar, rocketmq,
      rocketchat and scylladb end `ERROR boot` with and without the keys, and zulip's first run as
      it is ended as a SPIN in Erlang. Milestone 498 (tentative number) found the cause and gave
      KVM the system-call clock; item 292 has what is left.
    - Ten examples set `params: arch: arm64` for their client, so a build for hvx or KVM needs
      `--set arch=amd64`; without it the readiness check stops with `Exec format error`. The
      default is the Mac's, and nothing says so but the comment.

290. What Milestone 506 (tentative number) left of the exit statuses. The number may change at
     the merge.
    - Status 1 still means "could not finish" in other commands. `hydo explore --configs` exits 1
      when a combination was not explored, and `hydo onboard --auto` when a step stopped. Every
      stop of a command that keeps the default status of a stop exits 1, for example in `hydo
      build`. These commands do not judge a system, and a later change can move them to 2.
    - Scripts outside the repository that run the pinned reproducers and read `rc=` need the
      change of `deploy-metal.sh`: the old pinned image's run exits with status 1 now.
    - Milestone 520 (tentative number) did the first part: every command that checks nothing
      exits 2 when it stops, `hydo explore --configs` and `hydo onboard --auto` too. Milestone
      532 (tentative number) did the rest: the libraries behind `hydo compose`, `hydo k8s` and
      `hydo fake` return 2 for a stop themselves (`hydo_compose::STOP_STATUS`).

291. What Milestone 500 (tentative number) left of the speed of `hydo explore` on KVM.
    - Milestone 247 replays each problem whose runs stopped with an error after the exploration.
      The replays run one at a time, each from a fresh boot. They took 136 s of the 16-service
      system's command of 502 s on a runner of 4 threads. To run them side by side, they need a
      measure of memory like the pool's, because 1 worker of that system fits the estimate.
    - The workers past the first ones start only after the first ones end their first run. On the
      16-service system they booted about 70 s after the first, and each waited idle about 100 s.
    - The Mac's pool counts busy threads with the load average alone. Its workers share their
      snapshots' RAM already (Milestone 335).
    - The change of busy threads applies to hvx, and it was not measured there: the 0.14.0
      release used the bare-metal machine at the time. The hvx pool keeps its own estimate of
      memory, which holds S0 and S1 in memory.
    - Milestone 504 (tentative number) did the first three parts of this list. The replays run
      side by side, the memory gate decides at S1, and the Mac counts busy threads as Linux
      does. Most of the late workers' idle time was the wait at the gate, which now counts as
      starting.
    - Milestone 508 (tentative number) measured both on hvx and on the Mac with one VM, and
      made the hvx pool keep one more VM and 1 GiB free. Left:
      - A measurement of 2 and 3 Mac workers, which needs the user's permission for several Mac
        VMs at once (Milestone 508, section 8). The pool would give the release's examples 3.
      - On the Mac the resource account (Milestone 406) writes the guest's RAM to a file twice
        per run. It took about half of each short Redis run: an exploration of 40 seeds took
        about 24 s with it and 11.9 s without.
      - On hvx a worker's engine makes the next VM ahead and so holds two VMs. With a smaller
        estimate more workers would fit; whether they run faster than the VMs made ahead was not
        measured. Milestone 516 (tentative number) measured it. With one VM made ahead between
        the workers and one more worker, the voting app took 15 % less time, and the stack 16 %
        less. The pool now does that where it gives more workers.
        - Done in Milestone 525 (tentative number): in-place reuse is the default, so no run
          waits for a new VM, and explorations took 23 % to 29 % less time. The memory gate starts
          more hvx workers from the snapshot memory that each engine reports, and the voting app
          gets 3 or 4 workers. Left: the waits for VMs fell to 1 % of the stack's engine time.
          The next cost is the guest's recovery boot after a power cut: 33 of 84 runs had one,
          10.7 s each, 45 % of the engine's time. On the host the fingerprints come next (3 %).
    - Milestone 534 (tentative number) measured where an exploration's host time goes on KVM.
      The KVM engine now reads the resource account itself, and the host's receive sleeps while
      the guest runs. Left on KVM:
      - The guest's own work in `KVM_RUN` is 69 % to 70 % of the engine's time. The second
        `KVM_RUN` that completes each I/O exit is 4 % to 6 %, and the spin observer's
        full-state looks are up to 11 % (the stack). A change of either changes what the
        engine does at an exit, so it needs a proof that no fingerprint moves.
      - The engine's receive of the host's next command still loops for up to 200 µs. It was
        0.8 % to 3.1 % of the CPU's samples.
      - The fingerprints are 2 % to 3 %, and the restores of S1 into a new KVM VM 1 % to 3 %.
      - A run whose guest loops without exits ends as a SPIN after some host time. So a loaded
        runner ended 1 of the voting app's 70 schedules, or 1 of the stack's 60, that another
        exploration finished.
        Such a run counts as not run.
      - The shrinks' runs differ from one exploration to the next with one program. The
        stack's explorations made 93 to 102 runs, and the 60 schedules they had in common
        gave the same values.
      - hvx still takes `DUMP`s for the account, and its host parses the kernel's BTF at each
        one. Done in Milestone 537 (tentative number), and for guest RAM of more than 3 GiB in
        Milestone 539 (tentative number).
      - The voting app's image gave other `fp` and `wfp` values on an Intel Xeon 6975P-C than on
        AMD EPYC 7763 and 9V74 runners, for 65 of its 70 schedules. The verdicts and `ctl`
        values were the same. This was so with `main`'s program too. The portable fingerprints of the
        epoch 9 should give one value on both.
    - Milestone 537 (tentative number) measured the recovery boot after a power cut on hvx and
      KVM, part by part, and hvx now reads the resource account in the engine. Left:
      - KVM still writes guest RAM to a file for each account. Milestone 534 (tentative number)
        reads it in the KVM engine; when both are merged, `resources::reads_in_engine` names all
        three engines. Done in Milestone 539 (tentative number), which merged both.
      - hvx still writes guest RAM of more than 3 GiB to a file for each account, because it
        maps such RAM in two ranges. Milestone 534's `Dump::in_memory` reads several ranges.
        Done in Milestone 539 (tentative number): hvx reads both ranges in place.
      - The rest of the stack's recovery boot is the services' own work. Kafka's `setup:`
        command runs again in every recovery boot (1.2 s of 6.2 s on hvx), because a `setup:` may
        write files outside the data disk. A manifest key that marks a setup as needed only once
        would let hydo skip it there. That changes what the guest does, so it needs the next
        fingerprint epoch.
      - On KVM a recovery boot of the stack took 12.1 s with one worker, and 94 % of it was the
        services' starts. Its run of seed 7 made 788,416 exits to the engine, and 670,870 of them
        were reads of the engine's clock port by MySQL and the JVM. Fewer exits per read of the
        time would change the guest's clock, so it needs the next fingerprint epoch.
    - Milestone 539 (tentative number) joined Milestones 534 and 537, so every engine reads the
      account itself, and hvx also reads guest RAM of more than 3 GiB in place. Left:
      - A KVM runner's exploration with the joined branch. It needs a temporary branch on
        GitHub, which was not pushed in that session. The KVM part is Milestone 534's code
        unchanged.
      - The hvx numbers were measured against `main` without Milestone 525 (tentative number),
        which reuses hvx VMs in place. They may change when both are merged.
    - Milestone 561 (tentative number) measured fork at a fault, and it is not built. A first run
      would continue from a snapshot of an earlier first run of its worker. That snapshot is taken
      before the faults of their common first fault step. On KVM the part of a first run before its
      first fault is 9.9 % to 27.7 % of the first runs' engine time. Few first runs share it,
      though. The prototype on the branch `m561-fork-prototype` explored Redis's seeds 1-400 7.5 %
      faster with the same runs. More sharing needs other draws: one host part and fewer first fault
      steps per exploration. Milestone 337 found that such draws cost search.
    - Milestone 561 (tentative number) also found that the reruns of a failure and the shrink
      candidates took no resource account when they ran through the shrinks' snapshots (Milestone
      340). That is the default on KVM, so their `resources` were empty there. Done in Milestone
      563 (tentative number): these runs and the state search's runs take the account. A run that
      continues from a snapshot gives the account file of its run from S1. On hvx the
      shrinks continue from snapshots with `--shrink-from-snapshots`, which stays off by default.
    - Milestone 564 (tentative number) measured where a KVM exploration's host time goes on
      GitHub's runners, part by part (`HYDO_KVM_PHASES=1` gives the time to each exit by its
      kind). The system-call clock's stops and the clock reads were 43 % (Redis) to 78 % (the
      stack) of the engine's time. From the fingerprint epoch 12 the guest counts both in the
      clock page. Explorations then took 27 % to 37 % (Redis), 53 % to 54 % (the voting app) and
      42 % to 66 % (the stack) less time. Left:
      - The console's bytes were the next part. Milestone 569 (tentative number) built the
        console's strings for the fingerprint epoch 12. Whole strings of output and up to 256
        typed bytes move through the clock page in one exit each. Stock KVM gives a string OUT
        one exit for each byte, so the guest copies the bytes into the page instead.
      - The engine offers the page to one vCPU only. With several vCPUs every read is an exit,
        as before. One page would do, because the vCPUs run one at a time between exits.
      - A program still reads the clock with a system call: the KVM kernels have no clock the
        vDSO can read. The call makes no exit now, but it enters the guest kernel.
      - The spin observer's looks and the kicked runs are 5 % to 13 % of the engine's time.
      - One first run of 40 of Redis and one of the voting app gave another verdict at the epoch 12
        than at the epoch 11. Redis's seed 37 lost an acknowledged write (`everysec`), and the
        voting app's seed 1 passed where it had ended with `ERROR restart after the faults (db)`.
        The guest's exits differ, so the lock-step protocol's stops and typed input come at other
        instructions.
      - The voting app's `fp` differed between AMD and Intel runners in 2 of 95 runs at the epoch
        12, and in 4 of 111 at the epoch 11. The verdicts and `ctl` values were the same. The
        portable form misses a byte that one vendor writes otherwise.
      - The release needs the four new kernels in `~/hydo/build` of the machine that builds it
        (`docs/RELEASING.md`), and the epoch 12's pass re-records every KVM value. Done in
        Milestone 578 (tentative number): the files are in `~/hydo/build` of the bare-metal
        machine, and the pass re-recorded every KVM value.
    - Milestone 569 (tentative number) measured where the console's exits come from. In a Redis
      exploration with the clock page, the console made 73 % of the exits. A third of them wrote the
      output's bytes, and two thirds read the host's typed input with its status register. From the
      fingerprint epoch 12 the guest moves whole strings through the clock page. Explorations then
      took 39 % to 48 % (Redis), 18 % to 22 % (the voting app) and 5 % to 8 % (the stack) less time.
      Left:
      - The early console (`earlyprintk`) and the kernel's lines before the clock page's
        registration still write one byte per exit. They come only in the boot to S1.
      - With several vCPUs, the clock jitter, the work clock or the branch tick, the engine
        offers neither the page nor the strings, so every console byte is an exit there.
      - Each interrupt of typed input still reads IIR twice: about 3,000 exits in a Redis
        exploration.
      - The four kernels changed again, so Milestone 564's pins are gone. Every KVM value of the
        epoch 12 moves with them, and the epoch 12's pass re-records them. Done in Milestone 578
        (tentative number).
      - The voting app's `fp` differed between AMD and Intel runners in 10 of 95 schedules with
        the strings, and in 5 of 108 with the clock page alone. The verdicts and `ctl` values
        were the same. It is the preceding difference, in more runs.
      - Of the 40 first runs of each example, 38 to 40 had the verdict they had with the clock
        page alone. Redis's seed 8 passed where it had ended with `ERROR restart after the
        faults (redis)`, and the voting app's seed 1 passed where it had ended with an `ERROR`.
        The stack's seed 24 passed where it had broken `stack.exactly_once`,
        and its seed 7 broke `stack.exactly_once` where its data disk had not mounted. The
        guest's exits differ, so the faults come at other instructions.
    - Milestone 572 (tentative number) measured where the Mac engine's time goes
      (`HYDO_HVM_PHASES`). It moved the system-call clock's breakpoint to the kernel's call of
      `el0_svc` from the epoch 12 and copies snapshots on threads. Left on the Mac:
      - A clock page in the Mac guest kernel, as KVM's of Milestone 564. The guest would read the
        clock and count its system calls in memory. After this milestone the voting app's
        exploration still made 40 million such trips and Redis's 1.07 million. At 1.2 µs per trip
        that is about 26 % and 11 % of their engine time. It needs three new Mac kernels with pins.
      - Typed input through the same page, as KVM's of Milestone 569. Typed input made most of the
        console's exits: 844,000 of 1,201,000 in Redis's exploration.
      - The restore of a large guest. The voting app's copy took 295 ms on six threads and about the
        same on one. A list of the pages that a run wrote would let a restore and a fingerprint skip
        the others.
      - The single steps to an unmask instruction took 7.5 % of both examples' engine time. Fewer
        steps move the values.
    - Milestone 574 (tentative number) built the clock page and the console's strings on the Mac
      from the epoch 12, the first two parts of this list. Left, measured in the voting app's exploration:
      - 5,064,000 reads of the counter were still trapped (10.6 s, 13 % of its engine time): reads
        with an interrupt pending, or past the room. Which of them dominates was not traced.
      - 7,243,000 single steps to an unmask instruction (8.7 s, 11 %).
      - `clock_gettime` is still a system call, because the vDSO's counter is off. A vDSO that
        reads the page would save the call's entry too.
      - The host tries the resource account's read at every stop when the kernel has no `.btf`
        beside it, at 0.46 ms each. It could remember that the read failed.
    - Milestone 576 (tentative number) restores and fingerprints guest RAM on the Mac from the
      pages a run wrote, the last part of Milestone 574's list. Left:
      - Making the instruction cache coherent with the pages a restore rewrote is most of a restore
        that is left: 37 ms of the voting app's 50 ms.
      - Each first write to a group of four pages stops the vCPU once. The voting app's runs write
        about 182 MiB each, so its exploration gained 4 %, and Redis's 33 %.
      - With RAM bases (`HVM_RAM_SHARE=1`, the default before macOS 27) a restore maps the base
        again and a fingerprint hashes every page. The list would let a fingerprint use the base's
        page hashes there too.
      - The KVM restore that gives back only the written pages gave no gain when Milestone 578
        (tentative number) measured it (run 52874920937). The voting app took 1 % to 7 % longer,
        Redis and the stack the same within 3 %, and the values were the same. Dropping the
        written pages (`madvise`) took longer than mapping all of RAM again. A KVM restore also
        makes a fresh VM, whose page tables the next run builds again. Since merge batch 23
        `HYDO_KVM_WRITTEN_PAGES` is off by default, and `=1` turns it on. A gain would need a
        restore that keeps the VM and its page tables.

292. What Milestone 498 (tentative number) left of loops through system calls. It also has what
    it left of RabbitMQ on the Mac and KVM engines.
    - Done in Milestone 507 (tentative number): the Mac engine has the system-call clock, a
      breakpoint at `VBAR_EL1` plus `0x400`. One RabbitMQ node and three nodes pass on the Mac.
    - RabbitMQ's streams do not replicate on the KVM and Mac engines. The stream's replica listens
      with a backlog of 0 (osiris's `listener_opts`), and Linux drops every connection to such a
      listener unless it answers with SYN cookies. The KVM and Mac guest kernels are built from
      `allnoconfig` without `CONFIG_SYN_COOKIES`. On KVM the RabbitMQ example's provisioning
      failed: `the stream has 0 replicas besides its leader`. The guest's kernel logged that it
      dropped the connections (`Possible SYN flooding on port 0.0.0.0:6174`). The fix is the
      option in every KVM and Mac kernel, new kernel twins for the next fingerprint epoch. Item
      295 has the plan.
    - Done in Milestone 510 (tentative number) for the epoch 10: seven KVM and Mac kernels with
      `CONFIG_SYN_COOKIES=y` boot the images of the epoch 10. A stream got its replicas there on
      both engines.
    - A loop without system calls still ends as a SPIN on KVM and on the Mac engine. Its memory
      changes in every pass, so neither the spin observer nor the system-call clock ends it. Items
      13 and 265 have more of this kind. In the example `rocketchat` the thread `OplogWriter` of MongoDB loops
      in a wait for oplog data. In the example `pulsar` the thread of Log4j2's asynchronous logger
      loops in Pulsar's broker. In the example `rocketmq` the broker's thread `TimerFlushService`
      loops in compiled Java code.
    - Done in Milestone 514 (tentative number): a loop without system calls whose memory changes
      in every pass has the loop clock of both engines (`loop=`). Item 298 has what is left.
    - The clock costs a stop of the vCPU at every system call. A RabbitMQ boot took about 35 to 40
      per cent more host time. One node took 4.2 s instead of 3.1 s, and three nodes 41.7 s
      instead of 29.7 s, each pair on one host. KVM's synchronized registers (`KVM_CAP_SYNC_REGS`) would save two
      ioctls of each stop.
    - The engine turns the clock off when the function contracts or the branch tick are on,
      because all three use the debug registers.
    - Done in Milestone 507 (tentative number): the one divergent run of 62. A full-state look at
      a kick where the vCPU had RF set, on AMD hosts, proved a cycle of no length. The look now
      gives up there.
    - Done in Milestone 515 (tentative number): the boot that ended `ERROR boot: SPIN` in
      `cpu_init` on an Intel Xeon 6975P-C. A kick at the guest's first `MOV` to a debug register
      came while KVM had given the guest the hardware's debug registers. The full-state look's
      breakpoint then became the guest's own. The look now gives up at such a kick. From the
      epoch 10 KVM's guest debugging stays on for the whole run.

293. What Milestones 499 and 503 (tentative numbers) left of `--auto`'s run without faults on 12
    apps that it had never seen, and of its writes through the apps' own APIs. The numbers may
    change.
    - An image that keeps its program in its working directory `/data` loses it under the
      import's data-disk folder there. Linkwarden 2.17.0 stopped with `prisma: not found`. Milestone
      437's rule for Redis 8's `WORKDIR /data` cannot tell an empty folder from a full one, because
      the import reads the image's settings, not its files. Its bind `./data:/data/data` comes
      before `/data` in the mounts.
    - Done in Milestone 503 (tentative number): such a folder gets `copy_up: true` and is
      mounted before the mounts under it. An image's own `/data` that holds files stays in place,
      and Linkwarden's run passed.
    - A pass-through `KEY=${KEY}` that nothing sets becomes empty, as in Compose, and a program
      that refuses an empty value stops. Joplin Server 3.7.27 refuses `TRANSCRIBE_ENABLED=""`.
    - Done in Milestone 503 (tentative number): `--auto` reads the log's refusal of an empty
      value. A secret's name or a refused length gets a test secret, and any other value is left
      out. Joplin Server's `TRANSCRIBE_ENABLED` is left out now.
    - An env file's example that is not beside it is not found. Rallly's `apps/web/.env` has its
      example at the repository's top (`.env.sample`), and its server refused its environment.
    - Done in Milestone 503 (tentative number): a missing env file takes the example of the same
      name in the Compose file's folder or in a parent folder. Rallly's stop was an empty secret after all,
      and its run passed.
    - The plan's counted children may need fields that the description marks optional. Homebox's
      maintenance entries need one of two dates, and its trial write got `500`. A refused trial
      write has no other resource to fall back to.
    - A command that installs packages at each start stays a warning (Wekan's FerretDB). The plan
      put Wekan's write routes on the FerretDB service.
    - Only one of the six passing plans writes through the app's own API (Audiobookshelf). The
      others drive their database through `hydo-sql`. Snipe-IT, Healthchecks, Ghostfolio and
      Documenso have a write route but no sign-in that the plan found, so the route is a comment.
      The scan found no write route of Planka's. Milestone 503 (tentative number) made Planka's
      and Ghostfolio's plans sign in and write through their APIs; the bullets below have the
      rest.
    - A required variable without a value gets a test value by its name. A value that the program
      checks against a list (Documenso's `NEXT_PRIVATE_SMTP_TRANSPORT`) gets `hydo`, which passed
      its start but would fail when it sends mail.
    - What Milestone 503 (tentative number) left:
      - The plan's first user `hydo-drive` has a dash, which some sign-ups refuse. Pingvin Share
        1.13.0's `POST /api/auth/signUp` answers 400 ("Username can only contain letters, numbers,
        dots and underscores"). The import's commented administrator is `hydodrive` already. The
        plan's `bodyscan::FIRST_USER` is not, so that the held-out set stayed unfitted.
      - Four passing plans write only through their database. Each API needs what only a person
        or a program inside the app makes:
        - Snipe-IT's Passport token after `snipeit:create-admin`;
        - Healthchecks's project API key;
        - Wakapi's sign-up by a web form, and heartbeats that have no id;
        - Documenso's address that a mail confirms.
      - Linkwarden's and Rallly's write routes stay comments: no sign-in was found for them.
      - An image that keeps its program in its user's home. Joplin Server's `mkdir
        '/home/joplin/packages/server/logs'` fails with `ENOENT` under the tmpfs on the home that
        the import gives a user that is not root.
      - Linkwarden's image `/data` is read-only on a read-only root, so the mount point of its bind
        `/data/data` cannot be made. The diagnosis added two tmpfs mounts that do nothing
        (`/oci/linkwarden/data/data`, `/data/vol/bind-data`) before `writable: overlay` passed.
      - The held-out set's stops:
        - Kutt's, Kanboard's and LinkAce's services exit at their start without a cause that hydo
          knows;
        - Zipline's `.env` has no example;
        - KitchenOwl's guessed route keeps Flask's `<int:id>`;
        - Shiori's and Formbricks's disks pass the 4,096 MiB that hvx maps.
      - Done in Milestone 505 (tentative number): the first user is `hydodrive`, and the
        held-out set's causes were fixed for every app. Kanboard, Zipline and KitchenOwl pass now,
        and Shiori's and Formbricks's disks fit the KVM engine. Item 294 has their new stops.
294. What Milestone 505 (tentative number) left of `--auto`'s run without faults on new apps. The
    number may change at the merge.
    - The fixes of the held-out set did not reach a third set of 12 new apps: it passed 2 of 12
      before and after. Its stops have causes that the earlier sets did not show:
      - a sign-in at routes that the scan places wrong (GrowthBook's `POST /auth/register` answers
        404);
      - an API key that a person makes (changedetection.io), and a guessed write that answers 302
        (Apache Answer);
      - a Caddy command that needs an argument from a variable (DocuSeal's `--to is required`),
        and a setup command that fails (Flagsmith);
      - a registry that refuses an image (Fider), a `.env` beside a Compose file in a subfolder
        with no example (Leantime), and a local build that fails (Wallabag);
      - no resource that hydo-drive can write (Wallos);
      - Flowise's disk now fits the KVM engine, but the build of its 4,273 MiB tree had not
        finished after an hour on a GitHub runner, after it staged `hydo-agent`.
    - A service that is not root may not listen on a port below 1024. Docker allows it with the
      container's `net.ipv4.ip_unprivileged_port_start=0`; hydo's services' namespaces keep the
      kernel's 1024. LinkAce's Caddy stops with `listen tcp :80: bind: permission denied`. A fix
      changes the guest's state, so it must be opt-in or a default of the epoch 10.
    - Done in Milestone 512 (tentative number): `guest.container_sysctls`, a default of the
      epoch 10, and LinkAce's run passed on KVM with it. Item 297 has what is left.
    - A test value that `--auto` gives one service's empty variable is not given to the other
      services that use the same variable. A URL that the import interpolated keeps the empty
      value. Formbricks's `AUTHZED_DATABASE_PASSWORD` is so, and SpiceDB's migration never gets
      ready.
    - The guessed trial write still picks routes that the app refuses. Kutt's `POST
      /api/v2/links/report` answers 400, and Pingvin Share's `POST /api/reverseShares` answers 403. Pingvin
      Share's shares need an id that the client makes, so the plan skips them.
    - Activepieces's sign-up and flows take bodies that a TypeBox schema in another package
      describes, which the body scan does not read.
    - Shiori's Compose file runs a development image whose `go run` needs a newer Go.
    - Item 293's Homebox, Joplin Server and Wekan causes stay as they were.

295. What Milestone 507 (tentative number) left of RabbitMQ on every engine, the SYN cookies of the
    KVM and Mac guest kernels. A RabbitMQ stream replica listens with a backlog of 0, so Linux
    drops each connection to it unless the kernel has `CONFIG_SYN_COOKIES` (item 292). The
    milestone did not build the kernels, because each needs two builds with the same bytes on
    two machines and a release that ships them. The plan:
    - The option is one line. `SYN_COOKIES` sits under `INET` in `net/ipv4/Kconfig` and depends
      on nothing else. With it the default of `net.ipv4.tcp_syncookies` is 1, so no sysctl is
      needed. Each `.config` changes in that one line.

      ```diff
      +# The KVM and Mac guest kernels from the fingerprint epoch 10 (item 295): a listener with a
      +# backlog of 0 (RabbitMQ's stream replicas) gets its connections through SYN cookies.
      +CONFIG_SYN_COOKIES=y
      ```

    - KVM: put the lines into `hv/kvm/linux/hydo-kvm-syncookies.config`. Write
      `hv/kvm/linux/kernel-syncookies.nix`, which takes `kernel-procio.nix`'s list and appends
      the file, as `kernel-procio.nix` does with its own. Give `build-kernel.sh` the variable
      `SYNCOOKIES=1`. Build the four kernels `bzImage-kvm-io-sc`, `bzImage-kvm-smp-io-sc`,
      `bzImage-kvm-containers-io-sc` and `bzImage-kvm-smp-containers-io-sc`, and their symbol
      files with `SYMBOLS=1`. Pin each on two GitHub runners with a sandboxed Nix, `nix-build`
      and then `nix-build --check`.
    - Mac: put the same lines into `hv/hvm/explore/hvm-syncookies.config`. Give
      `build-guest-cg.sh` and `build-guest-containers.sh` the variable `SYNCOOKIES=1`, which
      appends the file after `hvm-procio.config`. Build `Image-explore-io-sc`,
      `Image-explore-netns-io-sc` and `Image-explore-containers-io-sc`, each twice in two
      directories on the bare-metal machine, with the same bytes, and their symbol files.
    - The pins: new twins in `hydo/crates/hydo-kvm/src/kernel.rs` with the epochs from 10, and
      the twins of epoch 7 ending at 9. New entries in `hydo/crates/hydo-image/src/kernels.rs`,
      chosen by a new `EpochDefaults::syn_cookies` (`epoch >= 10`). The files go into both
      releases' `assets.sha256` and into `docs/BUILD-PINS.md`, in a section "The guest kernels
      with SYN cookies".
    - The proof: the RabbitMQ example's provisioning, which waits for its stream's replicas, on
      KVM and on the Mac at the epoch 10.
    - Images of the epoch 9 and before keep their kernels, so nothing recorded moves.
    - Done in Milestone 510 (tentative number): the kernels of this plan, each built twice to the
      same bytes, with the pins in docs/BUILD-PINS.md "The guest kernels with SYN cookies". The
      RabbitMQ proof passed on KVM and on the Mac with images of the epoch 10. What stays is the
      raise of the epoch to 10 and a release that ships the kernels; the release index takes their
      lines then.
    - Milestone 519 (tentative number) replaced the pins of the three Mac kernels with kernels that
      also have 48 bits of virtual address (item 299). The KVM kernels stay Milestone 510's.
    - Milestone 522 (tentative number) raised the epoch to 10. What stays is a release that
      ships the kernels; the release index takes their lines then.
    - Done by the 0.15.0 release: both tarballs ship the seven kernels and their symbol files,
      and `hydo/dist/releases.txt` has their lines.
    - The RabbitMQ example's regressions at the epoch 10 (Milestone 522, the example's
      RESULTS.md). Run 51119296978 read the guest's `RESULT` line only, so its note that
      `stream-loses-confirmed-messages-at-power-cut` ends `OK` was wrong: with the host's checks
      it still loses `s34`, on hvx and KVM. `stream-keeps-no-leader-after-backward-clock-step`
      still fails on hvx, where it was found, and passes on KVM.
    - `stream-message-lost-after-one-node-power-loss` (finding 1) has a new schedule from the
      epoch 10: `K=rabbit2@1+3 P=rabbit1@16+11 L=rabbit2@24+3`. At the epoch 10 the coordinator
      makes `rabbit2` the writer of epoch 2, so the old power loss of `rabbit3` hit a replica. On
      hvx the new schedule lost `s34` with `8e34e3cb5577facf` in three fresh runs, and it passes
      without any one of its three faults. 73 schedules were searched (the example's RESULTS.md).
      That was with the earlier test client (the next bullets).
    - A candidate from that search:
      `disk=none dseed=0 | run K=rabbit2@1+3 P=rabbit1@12+11 L=rabbit3@18+3` fails
      `[stream.after-ack]` with `09fa6abc62cba4da` in two fresh runs on hvx. The reader `r` gets
      `s2` again after it stored its offset past `s2`. 15 of the 48 aimed schedules failed the
      same claim. The trace (the example's RESULTS.md) shows a fault of the test client, not of
      RabbitMQ. During `rabbit1`'s pause the stream had no running writer, and the offset query
      waited more than the Go client's 5 s on an `rpc:call` to the paused node. `readerStart` in
      `client/main.go` then started at the first offset, as it does after any error. The server
      kept the stored offset. Without the power loss the run failed the same way
      (`247cfc8e9c810dcc`), so nothing goes to RabbitMQ.
    - Done: `readerStart` starts at the first offset only on `stream.OffsetNotFoundError`. After
      another error it asks again for 12 s, and then `sread` fails. With it the pause alone passes
      (`b2cad797e3dd147a` on hvx, `bebf66bf3ed53298` on KVM), and so does the schedule of
      `09fa6abc62cba4da` on hvx. The drain's group `all` does not use `readerStart`, and it read
      every confirmed message in the hvx runs but the one that finding 1 lost.
    - The fixed client moved finding 1 again. `K=rabbit2@1+3 P=rabbit1@16+11 L=rabbit2@24+3`
      passes with it on hvx and KVM. A second search on hvx aimed the power loss at `rabbit2`, the
      writer of epoch 2. Its tenth schedule, `K=rabbit2@1+3 P=rabbit1@12+11 L=rabbit2@19+3`, lost
      `s25` with `60ea4379b6fd07c0` in three fresh runs, and the regression file has it now.
    - On KVM that schedule passes (`cee094f9f1b9d8e0`, four runs), because `rabbit3`, not
      `rabbit2`, is the writer of epoch 2 there. Finding 1 shows on KVM with two other schedules,
      the same values on Intel and AMD hosts: the schedule before the epoch 10 loses `s30`
      (`b5b374e5551c8576`), and `K=rabbit2@1+3 P=rabbit1@12+11 L=rabbit3@18+3` loses `s20`
      (`e3c00558c29c50f3`, verdict `[stream.order]`, with `fan_out` failed too).
    - Left: one schedule of finding 1 that fails on both engines, and why the coordinator chooses
      `rabbit2` on hvx and `rabbit3` on KVM.

296. What Milestones 513, 518 and 526 (tentative numbers) left of restarts while a service they
    need is unavailable. The numbers may change at the merge.
    - In a manifest without `depends_on:`, hydo reads the names of other services only from a
      service's `cmd:`, `setup:`, `ready:`, `command:`, `entrypoint:` and `env:`. A name inside a
      file of the image or in the manifest's top-level `env:` is not seen, so such a service waits
      for every service before it, as before Milestone 526.
    - Done in Milestone 529 (tentative number): a check that a window could explain gets 10 s at
      first. A restart by a service's own restart policy waits for the windows of the services
      it needs. A down service does not shorten the check, because the same `K=` or a
      policy may start it within the step. Such a check still uses its whole `ready_timeout`
      first.
    - The delay rule of Milestone 529 is one number for every program: 500 round trips of the
      delay, at most 600 s more. A start that makes more round trips still fails under a long
      delay, and the verdict names the delay. A delay on its own port longer than a check's own
      time limit (`timeout 2` in a Compose healthcheck) fails every try, whatever hydo waits.
    - A restart whose needed service stays down after the heal (`restart_may_fail: true`) is not
      checked at all. The verdict line names the service that stayed down, and only the run's
      warning names the restart.
    - The Mac engine and hvx did not run the proof of Milestone 526; it ran on a KVM runner.

297. What Milestone 512 (tentative number) left of a container's setup in the guest. The number
    may change at the merge.
    - The epoch-10 defaults `guest.container_sysctls` and `guest.hostname_env` wait for the
      next fingerprint epoch. Until then a manifest needs the keys. `hydo compose` writes
      `guest.container_sysctls: true` only for a service whose user is not root and whose port
      is below 1024.
    - The open-files limit is not Docker's. The guest gives a service the kernel's 1024 soft and
      4096 hard limit. Docker 25 and later gives 1024 and 524288, and older Docker 1048576. Redis
      in the Medusa example logs `You requested maxclients of 10000 requiring at least 10032 max
      file descriptors` and goes on. No program has stopped for it, so no default was set. `ulimits:` sets a service's limit.
    - Compose's `init: true` stays a warning. Since the fingerprint epoch 8 an image service's
      program has a parent of its own (`own_parent`), and the guest's process 1 reaps orphans,
      but no onboarding has needed tini's own behaviour.
    - Docker's masks of `/proc` and `/sys` and its dropped capabilities are not modelled. A
      service of root has every capability in the guest. No program has failed for it.
    - `hydo k8s` does not read a pod's `securityContext.sysctls`.

298. What Milestone 514 (tentative number) left of the loop clock (`loop=`,
    `docs/design/exit-free-loops.md`, "The loop clock").
    - Each loop cost one run up to its SPIN. Since Milestone 517 (tentative number) one run
      names every loop. With `norandmaps`, from the epoch 10, Pulsar's boot on KVM needs two
      runs.
    - The SPIN is decided after 10 s of the guest's own running without an exit. On a slow host a
      stretch that ends by itself can pass that limit, and the engine names its loop. Then two
      hosts run the schedule with different `loop=` and give different values. On an Intel Xeon
      Platinum 8370C, three runs of the example `rocketchat` named three addresses (Milestone 514, run
      51118245498). RocketMQ's boot was a SPIN only on AMD EPYC 7763 hosts.
    - Since Milestone 517 the Mac engine chooses among more than two addresses. A worker runs a
      schedule that spins after S1 again from a fresh boot.
    - Done at the merge of batch 9: the goldens of `hydo-explore` (`identity-quick.txt`,
      `identity-full.txt` and the corpora) and of `hydo-control` read `ledger-loop` now.

299. What Milestone 519 (tentative number) left of MongoDB 8.0 on the Mac engine. The number may
    change.
    - `mongo:8.0` runs on the Mac only in an image of the fingerprint epoch 10, whose kernels have
      48 bits of virtual address. Until a release raises the epoch, the way around on the Mac is
      `mongo:7.0`, and the diagnosis says so.
    - An image whose manifest says `guest.proc_io: false` keeps the kernels of the epoch 6 at
      every epoch, with 39 bits. MongoDB 8.0 aborts there too.

300. What Milestone 509 (tentative number) left of the skill route's measurement.
    - The measurement ran 20 of its 36 apps, and 14 sessions ended by themselves. The Mac's disk
      fell to between 0 and 12 GB free for hours while other sessions used it. The disk guard
      stopped every session of six apps. They are GrowthBook, Flowise, Hi Events, Linkwarden,
      Healthchecks, and Ghostfolio. The other 16 apps did not run. They are Audiobookshelf,
      Rallly, Documenso, Wekan, and the 12 apps of Milestone 503's held-out set. A session needs 1 GB to 10 GB of disk for its
      images and its local builds. The harness runs them again, one at a time, when 12 GB are
      free.
    - Three changes did not meet their case in the sessions with the branch's hydo. They are the
      quoted provisioning output, the page count of a root, and `--auto`'s commands for a kept
      folder.
    - The stalls name gaps of `--auto`'s plan:
      - a resource on a one-shot migration job instead of the server (Flagsmith);
      - a token header with a prefix, such as `Token `;
      - routes that the scan does not read: a route group's prefix (Answer's `/answer/api/v1`),
        PHP files (Wallos's `api/**/*.php`), and JSON-RPC (Leantime's `/api/jsonrpc`);
      - an install step that an app needs before its API answers (Answer's `AUTO_INSTALL`);
      - a write that answers `200` with `"success": false` (Wallos), which hydo-drive counts as
        acknowledged;
      - a retry with `writable: overlay` after a log that named its cause (DocuSeal's Caddy,
        `--to is required`, from an empty `${HOST}`).
    - The build's warnings named failures that did not come. A PostgreSQL or MySQL folder
      "would fail at its first write" (Fider, Joplin Server, Snipe-IT). A root would not fit at
      a size where it booted (changedetection.io, Leantime).
    - Error logs as findings missed zerolog's colored `ERR` lines (Homebox).
    - MongoDB 8 (`mongo:latest`) aborts in the arm64 guest of the Mac engine at its allocator's
      first mapping (`MmapAligned() failed - unable to allocate with tag`). The cause in the
      guest was not looked into; `mongo:7.0` was the agent's way around it.
    - Done in Milestone 519 (tentative number): the cause is the Mac kernels' 39 bits of virtual
      address. The Mac kernels of the epoch 10 have 48, and the diagnosis names the cause (item
      299).
    - Done in Milestone 523 (tentative number): the resource on a one-shot job, a route group's
      prefix, the install step, the `200` answer with `"success": false`, the build's false
      warnings, and zerolog's colored lines. Item 303 has the gaps of one app each, which are PHP
      files, JSON-RPC, and a token header with a prefix.

301. What Milestone 517 (tentative number) left of the loop search (`docs/design/exit-free-loops.md`,
    "One run finds every loop").
    - A worker whose runs spin after S1 paid for each such schedule the search, up to its SPINs,
      and a fresh boot with `loop=`. Since Milestone 524 (tentative number) the pool keeps the
      loops, each worker boots again once with them, and the explorer reports each schedule with
      the boot's loops in `loop=`.
    - At the epoch 9 a process that starts after a search run's first loop can get other
      addresses in the run again. Pulsar's boot on KVM needed four search runs then. Each went
      on to the end of the run, so a command took 2,358 s to 2,472 s against Milestone 514's
      1,067 s to 1,114 s. The epoch 10's `norandmaps` removed the cause for Pulsar. Since
      Milestone 524 a search run ends at the end of the phase in which it found its loops.
    - Since Milestone 524 a run of the state search and a shrink's run that spin at a new loop
      run again as a worker's plain run does. The state search's case ran on KVM. No real shrink
      run met a new loop: the workers had the pool's loops before the shrinks started.
    - With the epoch 9's layout Pulsar's command still made five search rounds, 3,404 s on an
      Intel Xeon 6975P-C (Milestone 524).
    - Two hosts that run a schedule without `loop=` can still name different loops and give
      different values. Since Milestone 524 every recorded schedule carries its `loop=`, so its
      replay counts at the same addresses.
    - At a SPIN at an address that the loop clock has already, the search ends the run: a
      process whose loop the choice missed stays a SPIN. No run of the final code showed one.
    - Done in Milestone 536 (tentative number): a failure's run again in the explorer repeats
      its first run. Pulsar's runs again ran on 1 worker only: two workers with 5 GiB guests do
      not fit a runner's 16 GB. Each worker's first boot of a system whose boot spins at a loop
      costs one more boot, with the loop in `loop=`, until the pool knows the loop.
    - A run again of a schedule without `loop=` on a worker whose boot counts at loops runs from
      a fresh boot (Milestone 536). An exploration whose first runs came before its pool knew a
      loop pays one fresh boot for each such failure.

302. What Milestone 521 (tentative number) left of campaign T's false results. The number may
    change at the merge.
    - The new `hydo-drive` build is pinned at the 0.15.0 release commit, as Milestone 503's. Until
      then hydo stages 0.14.0's program, whose kept names a power cut loses without
      `test.first_records`. The Mac has not built the two programs; two Linux hosts built both to
      the same bytes. The build to pin is the merge of Milestones 521 and 523 (docs/BUILD-PINS.md,
      "hydo-drive").
    - `hydo explore` still draws pauses, clock jumps and one-way faults with the strategies
      `random` and `swarm` only with `--new-faults`; it warns now. A default that draws them
      would have to be keyed to a later fingerprint epoch, and the explorer's identity and
      corpus goldens would move with it. Milestone 530 makes that the default from the epoch 10
      (open item 305).
    - hydo does not record the Dockerfile of an image that `--from-docker` saved. A Docker image
      keeps neither its Dockerfile nor its build context, so the person writes `build:`.

303. What Milestone 523 (tentative number) left of the plan gaps of Milestone 509's sessions and
    bug campaigns S and T. The number may change at the merge. Each gap showed in one app only.
    The user's rule of 2026-12-22 keeps each one open until a third app shows it.
    - The route scan does not read PHP files that are routes (Wallos's
      `api/subscriptions/set_subscriptions.php`).
    - The plan cannot write a JSON-RPC API (Leantime's `/api/jsonrpc`).
    - The plan cannot send a session token with a prefix of its own (Flagsmith's `Authorization:
      Token <key>`, the default of Django REST framework). Pingvin Share's `403` after its sign-in could be a
      token sent in the wrong form, but its run does not show that.

304. What Milestone 527 (tentative number) left of hvx's disks read from the image file. The
    number may change at the merge.
    - The main module on the bare-metal machine has `HVX_SET_DISK_BASE` since its reload on
      2026-12-23. The next release ships that module source in `module/`. Until then a user of
      the 0.14.0 module gets the copy of the image in each VM, as before.
    - The safety net ran the branch's module on a Xeon 6975P-C runner without a splat or a leak
      (run 51241073717). syzkaller did not run with the new request.
    - Each VM reads its own copy of the pages the guest touches. VMs of one image could share the
      file's pages of the page cache instead; a write would then copy the page first.
    - At the epoch 10 only a disk larger than 4 GiB gets a base file. A smaller disk would gain the
      same: no copy of the root into each fresh VM. It needs its own measure of the time of the
      extra exits against the time of the copy.
    - `hydo explore` sizes its workers by the data partition already, but its estimate does not
      count the pages of the root that a run reads.

305. What Milestone 530 (tentative number) left of the default draw of the epoch 10.
    - The epoch-10 pass re-records the quickstart's explorations with the new draw: `hydo explore
      --seeds 1-20 --strategy swarm` on hvx, KVM and the Mac, and the pages that quote its counts.

307. What Milestone 528 (tentative number) left of the files after a power cut. The number may
    change at the merge.
    - A reboot that the guest asks for (`guest.reboot`) does not carry the files yet. It also
      resumes the snapshot before provisioning, so a workload step after such a reboot finds
      `/tmp/hydo` without them.
    - Only names that the test writes out count. A name built at run time (`/tmp/hydo/resp.$i`,
      `'/tmp/hydo/' + name`) is not carried, and a path built from a variable such as
      `$(dirname $HYDO_ACKED)/x` is not found either. A folder whose name is written out is
      carried whole.
    - At most 64 KiB of UTF-8 text is carried at one cut. A binary file or a file beyond that is
      named in the run's log and not carried.
    - The carried files are written back as root with the mode 0644. A check that runs as another
      user and writes such a file may need other rights.
    - hydo's own clients keep their state in `/tmp/hydo-drive` and `/tmp/hydo/grpc`, which this
      rule leaves out. `hydo-drive` carries its kept values through `$HYDO_OUTCOMES` (Milestone
      521).

308. What Milestone 535 (tentative number) left of bug campaign U's Novu example and its two gaps
    of hydo. The number may change at the merge.
    - The Novu candidate is not posted: an acknowledged trigger is lost when the API or MongoDB
      restarts while its in-app step runs. Its draft waits for the merge of this example and for
      the release of 0.15.0. Its fingerprints are to be recorded again with that release.
    - The KVM values of the example come from programs with `EPOCH = 10` on a temporary branch,
      as campaign U ran them. At the epoch 9 of `main` they are not recorded, and
      `hydo/onboard/recorded.json` has no Novu entry. The epoch 10 pass can add them.
    - `trigger-lost-on-mongodb-restart.schedule` loses triggers on hvx only. On KVM the API
      answers again within the bridge request's retries, so that regression passes there.
    - A Linux machine with neither the hvx device nor a usable `/dev/kvm`, such as a machine that
      only builds images, takes hvx's limit of 4,096 MiB. No hvx module there says more.
      The hvx module of 0.14.0 and later maps 32 GiB, so such a build could take 32 GiB with a
      warning.
    - Without `--use-env`, a `.env` value does not take a variable that only the shell sets,
      where Compose takes it. This is hydo's rule that an import must not depend on who runs it;
      the import warns.

309. What Milestone 540 (tentative number) left of `--auto`'s first run on the 36 apps of
    Milestones 499 to 505. The number may change at the merge, because batch 12 adds items too.
    The sweep of Milestone 540 ran origin/main's `--auto` on each app. Each gap below showed in
    fewer than 3 apps that still fail, so the user's rule of 2026-12-22 keeps it open.
    - Milestone 543 (tentative number) fixed the two causes of 3 or more apps. The first is a
      Compose variable that nothing sets and that a service needs (DocuSeal, Formbricks). The
      second is a writable folder that hides the image's files (Flagsmith, Joplin Server). The import
      finds a needed variable only where the Compose file shows the need. A program that
      refuses an empty value that the file passes through plainly still stops once. `--auto`'s
      repair then gives the value to every service with the same key.
    - The overlay of Milestone 543 needs overlayfs in the guest kernel. Both launcher changes
      wait for the fingerprint epoch 10. From the epoch 11 Milestone 547 (tentative number)
      gives every engine overlayfs for such a tmpfs. hvx's image carries the module, and the
      Mac and KVM engines boot their kernels for containers. On hvx Joplin Server's home is
      writable then. No run proved the loopback case on the Mac or KVM; a unit test checks the
      kernel's choice. With `guest.kernel: default` the Mac and KVM engines still copy, and a
      folder larger than the tmpfs stops the start with a message.
    - The import or the fetch of the images stops before the build, each for a cause of its
      own. Fider's Compose file is for development, and the registry refuses its old `minio`
      tag. wallabag's local build does not give the pinned image again. Leantime's `.env` in
      a subfolder has no example.
    - Causes of one app each. Wekan's FerretDB installs packages at its start, and the guest
      has no network. Shiori's read-only fix wrote a mount path that ends in `\n`, which the
      build refuses. Flowise's log says `flowise: not found`, and the cause was not read.
      After Milestone 543, Formbricks stops at a tmpfs that `--auto` gives the file
      `/home/nextjs/start.sh` (`Not a directory`). Joplin Server stops at its check of the
      clock against `pool.ntp.org`, which the guest cannot reach.
    - An app whose plan has no resource that it accepts now passes its first run without a
      workload (Milestone 540). Its writes are not tested until a person adds a `resource`
      that the app accepts: an install step, an API key, or a sign-in route that the scan
      places wrong.

311. What Milestone 546 (tentative number) left of one loop per round of the loop clock. The
    number may change at the merge.
    - Done: the Mac engine has the same rule. On the Mac, `ledger-loop`'s three rounds ended with
      the search's `loop=` and its values, for two schedules (docs/HISTORY.md, Milestone 546).
    - The SPIN limit still depends on the host. A stretch that ends by itself after more than
      10 s of host time is a SPIN on a slow host only (open item 298).
    - At the epoch 10 Pulsar's seed-13 schedule gave `01da156a8413be1c` on AMD hosts and
      `52e5029ba4cf29e9` on an Intel Xeon Platinum 8370C, with the same `ctl` value and the same
      593,926 stops. This milestone did not change that difference.

312. What Milestone 545 (tentative number) left of bug campaign V's three problems. The number
    may change at the merge.
    - Done in Milestone 553 (tentative number): hydo-drive is re-pinned with the fix of its reads
      (H3), `d2172da5…` (docs/BUILD-PINS.md). Zipline's power cuts now end as `VIOLATION`
      (hydo/onboard/examples/zipline/RESULTS.md).
    - `services_answer` asks a port with `nc -z`, so a server that takes the connection and
      answers every request with `500` passes it. Hi Events with plain base64 in `APP_KEY` (H2)
      was such a server. An HTTP probe needs hydo-drive in every image, which a folder without a
      plan does not stage.
    - The import takes a port from the image's `EXPOSE` when the Compose file names none. A
      program that does not listen on that port now fails `--auto`'s first run, with a line that
      names the service and the port. No app of the proof showed it.

313. What Milestone 550 (tentative number) left of bug campaign W's problems. The number may
    change at the merge.
    - Done in Milestone 553 (tentative number): hydo-drive is re-pinned with the session header
      (W2), and the fingerprint epoch 11 turns on the unread rule (W6). An image of the epoch 10
      or before keeps the old rule, so a run with an acknowledged item that the read-back could
      not read can still pass there.
    - SFTPGo's `POST /api/v2/folders` needs an absolute `mapped_path`, and the plan gives `{v}`.
      A body field that a description calls a path gets no path yet.
    - SilverBullet signs in with the form `POST /.auth` (`username`, `password`), which the scan
      does not take for a sign-in route. The plan took `POST /api/login` of the dashboard, which
      answers `404` in a server with one space.
    - Etherpad's API is a table of functions (`createPad`, `getText`) behind `/api/:version/:func`,
      which the route scan does not read, so its write stays the guessed `POST /jserror`. An
      API key file that the Compose file does not bind is only named: the plan cannot know the
      random key that the app writes at its first start.

314. What Milestone 551 (tentative number) left of bug campaign X's problems of `--auto`. The
    number may change at the merge, because Milestone 550 uses 312.
    - `Easy!Appointments`' and Wakapi's first runs still write through hydo-sql only. Their last
      line now says so. `Easy!Appointments`' OpenAPI `POST /customers` may need a sign-in that
      the plan lacks, and hydo-build's warning that `/var/www/html` needs a writable mount is not
      acted on. Wakapi's guessed `POST /checkout` stays a comment.
    - An app without a Compose healthcheck keeps the readiness check `nc -z`, which passes as
      soon as the port opens. `--auto` names it in the last line and does not replace it.
    - The guide's examples give only `POST` and `PUT` writes. A body from a file (`-d @x.json`)
      becomes hydo-drive's own JSON text, and examples of HTTPie or of a client library are not read.
    - Campaign X's Grist problem stays: `--auto` guessed the browser's log route, and missed the
      records API and the sign-in by `GET /login`. Faktory's work protocol has no driver.

315. What Milestone 552 (tentative number) left of bug campaign Y's three problems. The number
    may change at the merge.
    - Until the fingerprint epoch 11 is the default, an image of the epoch 10 still gives its
      services a `/etc/resolv.conf` without a nameserver. PgBouncer's image then stops at its
      start, and `--auto`'s answer for an exit without a named cause (`writable: overlay`) does
      not help. The way round is campaign Y's: a `root.text` `/etc/resolv.conf` with
      `nameserver 127.0.0.1`, mounted into the service.
    - The token rule of `--auto` (`*_TOKEN`, `*_API_KEY` with `AUTH` or `API` in the name) has
      unit tests only. No onboarded app has set the token of its own API in its Compose file
      yet.
    - The switch between a `login` line and basic authentication reads the app's answer for
      `not enabled` or `disabled`. An app that names a sign-in that is off with other words still
      loses its resource as before.

316. What Milestone 554 (tentative number) left of the zero bytes at an appended file's end. The
    number may change at the merge, because other branches add items too.
    - An exploration of a project with Redis's append-only file, beside a database on the same
      data disk, ends almost every power cut with `service cannot recover (redis)`. That is real
      (redis/redis#5177), but it hides the other findings of those cuts. Since Milestone 555 the
      diagnosis names the zero bytes at the file's end and suggests `data.mount:
      "rw,data=journal"` (open item 317). The user still sets the mount by hand, and the
      exploration still counts each such cut as a failure.
    - Redis with `appendfsync always` was not run. The same commit can come between its write and
      its `fdatasync()`, so it can stop at a zero tail too, without a lost acknowledged write.

317. What Milestone 555 (tentative number) left of open item 316 and of the problems Y4 and Y5
    that bug campaign Y found. The number may change at the merge, because other branches add
    items too.
    - `errors:` makes hydo scan each service's whole log. Each request through the agent reads
      3,000 bytes. A service that writes 660 MiB of one error kept BullMQ's check phase busy for
      about 30 minutes on KVM. A bound on the bytes read changes the transcript of every run with
      a larger log, so it waits for a fingerprint epoch.
    - `--auto` gives `--run-limit 900` to its whole first exploration as well, because an
      engine's worker reads the limit once for all its runs.
    - The loop rule needs a kept log in which one line makes at least half of the kept lines. A
      service that loops through several different lines, or loops in silence, is not named, and
      `--auto` then raises guest RAM after an exit budget as before. The other way round, take a
      service that logs one harmless line often, in a guest short of memory that nothing shows.
      It is named as a loop, and `--auto` stops without raising the RAM.
    - The zero-tail rule needs the failing service's log that the run kept (`guest.violation_logs`,
      from the epoch 8) with a damaged file's name in it, and looks for the file under `/data`
      only. It reads the last 4 KiB of each file.

318. What Milestone 556 (tentative number) left of the five problems that bug campaign Z found.
    The number may change at the merge, because other branches add items too.
    - `hydo compose` reads only an image's settings, not its files, so it cannot know that a
      program writes to the read-only root. The run's diagnosis names `writable: overlay` once
      the service's log says so, and `--auto` gives such a folder a tmpfs. A person who runs
      `hydo compose`, `hydo build` and `hydo run` still needs one failed run.
    - Until the fingerprint epoch 12 is the default, a client tree that does not fit the old size
      runs mke2fs up to three times. The tries are the old size, the old size with an inode
      count, and the new size. Each failed try prints mke2fs's own error before hydo's line.
    - The rule that starts a cluster's nodes together waits for the fingerprint epoch 12. Until
      then `hydo compose` starts Dkron's servers one at a time with a port check, which passes.
      A readiness check that needs the cluster (Dkron's HTTP API) then never passes. The 2 s
      between two nodes is the gap of the passing sequential start, not a measured bound.
    - The rule needs nodes that name each other in their environment or command and are next to
      each other in the start order. Nodes that find each
      other by DNS or through a service they do not name start one at a time as before. The heal's
      restart pass still restarts dead nodes one at a time, unless a group says `restart:
      together`. `hydo compose` writes no group for Dkron's servers, whose commands differ.
    - The import knows the preallocated files of KurrentDB only. Another program that allocates
      large files whole finds the data disk full, and the diagnosis names `data.size_mib` after
      the run.
    - The diagnosis quotes a cause line by its words: an error in the environment or a fatal
      level. A program that names its cause with other words is quoted only through the log's
      last lines.

319. What Milestone 557 (tentative number) left of the two problems that bug campaign AA found.
    The number may change at the merge, because other branches add items too.
    - Until the fingerprint epoch 12 is the default, the KVM engine counts at two addresses of
      `loop=` per process. A process with three loops, such as Kestra's Java virtual machine on
      4 vCPUs with turns, still ends as a SPIN, and `HYDO_KVM_LOOP_ROOM=1` is the way round it.
    - With the room, a process that maps three addresses takes the context switch's debug
      register. A process that the kernel switches to then counts at the outgoing process's
      addresses until its next exit or system call. A loop that it enters before either goes
      uncounted and ends as a SPIN.
    - A process with four or more loops gets three addresses with the system-call clock. Its
      fourth loop still ends as a SPIN, and the engine's log names it.
    - The Kestra image of the epoch 12 ran the campaign's schedule without a SPIN, so no run yet
      shows the room at work on an image of that epoch.
    - `hydo compose` no longer takes a published image of a `build:` service's tag unless the lock
      file pins it. A Compose file that builds and pulls the same image gets the local build.

320. What Milestone 558 (tentative number) left of the four problems that bug campaign AB found.
    The number may change at the merge, because other branches add items too.
    - `hydo compose` reads only an image's settings, so it sets `pid_namespace: true` only for a
      start whose command it sees. An entrypoint script that runs `service ... start` is found by
      `hydo build --check`, which reads the image's layers. A person who runs `hydo compose`,
      `hydo build` and `hydo run` without `--check` needs one failed run, whose diagnosis names
      the key.
    - `hydo build --check` follows the entrypoint to two levels of scripts, as for the user
      switch of Milestone 496. A start deeper than that, or one that a supervisor's own
      configuration names (supervisord's `.conf` files), is found only by its log line, which
      `--auto` reads after its run without faults.
    - The rule matches the commands by their words and does not look for `/run/systemd/system`
      in the image. An image without systemd whose start runs `service x start` gets the key
      too. It then boots the kernels for containers, as under Docker it would run in its own
      PID namespace.
    - Until the fingerprint epoch 12 is the default, a failed run keeps only the end of a long
      service log, unless the error-log scan read the whole log. The error lines are found by
      words, and only the first 3,000 bytes of them are kept.
    - The verdict line still quotes the check's last line. The check's earlier lines are in the
      diagnosis's summary, which `hydo run` prints, not in the verdict, because recorded verdicts
      are compared across epochs. `hydo explore`'s lists of failures show the verdict only.
    - The import's reasons that quote the Compose file's words (`its environment names
      api-worker`) keep the Compose name as the file writes it.

321. What Milestone 559 (tentative number), the race finder, left (docs/design/race-finder.md).
    The number may change at the merge, because other branches add items too.
    - A schedule names the slots and the commands, not the statements. A readable list of which
      request's statement ran when needs a proxy that reads the database's protocol, or a trace
      of the store's own log.
    - A race between two threads of one process, which share memory without the network, needs
      thread timing (`--preempt`, `--timing`, or `--turns` on several vCPUs). Milestone 565
      measured the two together on the example `seats` (item 324).
    - A database inside the front's own container has no port of its own, as in QloApps' image.
      The slots there align the requests only.
    - The strategy did not run on the Mac engine. Its slots ran on KVM and on hvx.
    - The composition is the larger part of the gain: for Kimai and QloApps the races' composition
      alone hit the race as often as with slots. The composer's usual draw (`p` and `q` from 1 up)
      stays as it was. Milestone 565 instead makes every fourth seed of the default strategy a
      seed of races from the fingerprint epoch 12 (item 324).

322. What Milestone 560 (tentative number, promise mining) left open. The number may change at
    the merge, because other branches add items too.
    - A promise across a second table is not proposed. QloApps' bookings of one night against
      the rooms of a room type, and Pretix's quota against its items' order positions, need a
      join through a second table.
    - A count kept in an array column is not read, such as Misskey's `poll.votes`.
    - One order per idempotency key needs a workload that retries a request with the same key,
      not a check alone. The API source of the design (documented keys and status codes) gives
      only evidence so far.
    - The scan does not read Doctrine attributes, TypeORM, Drizzle, or Prisma schemas without SQL
      migrations, Rails' `schema.rb`, CodeIgniter's arrays, GORM's struct tags, or Ecto.
      `Easy!Appointments`' double booking is missed for that reason.
    - A limit that the app shows but does not enforce looks like one that it enforces, such as
      Kanboard's limit of tasks in a column. It stays `low` only because no code outside the
      templates compares it.
    - A proposal whose table or column is not in the database holds with a message. Only
      `hydo rules check` reports it as unevaluated.
    - A SQLite file is no database that hydo-sql reaches, so Papra's proposal is listed but not
      written as a check.
    - `hydo rules check --mutate` has not run on the proposals.
    - A medium proposal that is wrong fails `--auto`'s first run until a person drops it.
    - Milestone 562 (tentative number) closed five of these items. A second table has the rules
      `group_limit` and `pool_limit`, and an array column has the rule `array_count`. Eleven more
      front ends read the frameworks that the scan missed. A SQLite file is checked through the
      app's image, and `--mutate` has a planted change for every rule. Item 323 has what it left
      open.

323. What Milestone 562 (tentative number, promise mining across tables and frameworks) left open.
    The number may change at the merge, because other branches add items too.
    - One order per idempotency key (Pretix) still needs a workload that retries a request with
      the same key. It is the one hand-written check of the ten examples that the scan misses.
      Milestone 566 (tentative number) adds such a workload, the retry tester (item 325).
    - A counter beside a maximum that is no use of it reads as a use. The scan proposes Lago's
      `cached_aggregations.current_aggregation` beside `max_aggregation` as `medium`.
    - A quantity that the app counts sales against but never decrements reads as stock. Hi
      Events' `quantity_available` of `product_prices` is noise, and its check holds.
    - A count kept in a JSON object, not an array, is not read, nor counts in MySQL's JSON.
    - A front end reads the common forms of its framework. A schema that the framework's code
      builds at run time is not read: n8n's own migration builder, Payload's collections. A
      table name built from a variable in a loop (`Easy!Appointments`' timestamp migration) is not
      read either.
    - A SQLite check needs `sqlite3`, `python3`, or `node` in the service's image. Without one the
      check says so and holds, so it judges nothing. No run checked an image without one.
    - A front end's table prefix comes from the code's default literal; n8n's scan took `test_`
      from a test helper's default. It proposed nothing there, but a check would name the wrong
      tables.
    - A file check whose folders hold no file of any row holds with a message. A power cut
      that loses every file of the app is then no failure of it; one that loses some is.
    - A database name that only the app's own configuration gives (Rails' `database.yml`
      default `chatwoot_production`) is not read. Chatwoot's check then queries the database
      service's own database, and it holds with the message that it does not fit.
    - Most checks of the apps without hand-written promise checks judged no case in their runs,
      because the examples' workloads upload no file and use no invite or quota. Explorations of
      seeds 1 to 6 found no failure of a promise check in them.

324. What Milestone 565 (tentative number), the race finder's second part, left
    (docs/design/race-finder.md, "Races in the default exploration" and "Races between threads
    of one process"). The number may change at the merge, because other branches add items too.
    - The share of seeds of races, every fourth seed, comes from seeds 1 to 40 of eight examples.
      The two kinds of failure that it lost were found by one seed each. A longer exploration of
      more fault examples would show whether 4 is the right share.
    - The seeds of races draw no thread timing by themselves. On the example `seats` the strategy
      failed in 3 of 40 seeds with `--preempt` on hvx and in 4 of 40 with `--turns` on 4 vCPUs of
      KVM. Without them it failed in at most 2 of 40. Whether a seed of races should draw them,
      and with which share, was not measured.
    - KVM's forced preemption points (`pct=`) come at VM exits. They did not land in the window of
      `seats`, which holds one exit. A preemption point counted in instructions needs the PMU,
      which only hvx uses.
    - No example of a real app with a race between threads of one server was found, so
      `seats` is a purpose-built example.
    - A statement-level account of a shrunk race, from the database's own log, was not built. A log
      turned on for the account changes the guest's run, so the race may not repeat with it.
    - The seeds of races did not run on the Mac engine.
    - The measurement showed one more gap, which this milestone did not cause. Kimai's runs with
      faults gave other fingerprints on an AMD EPYC 7763 runner than on an Intel Xeon 6975P-C
      runner. Their schedules, verdicts and `ctl` values were the same. This held for 14 of the 15
      seeds of faults among seeds 1 to 20 (the workflow runs `52689751754` and `52694604281`).
      QloApps' and Redis's runs gave one fingerprint on both vendors. The KVM fingerprints are
      meant to be the same on both since the epoch 9.

325. What Milestone 566 (tentative number), the retry tester, leaves open
    (`docs/design/retry-tester.md`).
    - `hydo onboard --auto` reaches neither Pretix's nor Svix's API by itself. Pretix's API
      takes a team token that only its web UI or its database makes, and Svix's takes a JWT that
      the server's secret signs. The variants `examples/pretix/retries` and
      `examples/svix/retries` have resources written by hand, with the generator's retry lines.
    - `--auto --retries` in a fresh clone of Pretix v2026.10.2 stopped after 1,795 s. Its nginx
      wrote to four folders of the read-only root (`/var/lib/nginx/body`, `proxy`, `fastcgi`,
      `uwsgi`), and `--auto` adds one tmpfs per run without faults, with 3 tries. The example
      sets `writable: overlay` for the service.
    - The generator writes no `effects` line. Without one, an item's count is 1 or 0 from its
      read, which cannot see a second record of a key whose read goes by the system id. The
      variants of Pretix and Formance Ledger have `effects` lines written by hand.
    - A 409 means "still in progress" for a header key and "already there" for a body key
      (`dup 409`). An API that answers a duplicate with another status, without the word
      `already` or `duplicate`, needs its own `dup` line.
    - An API that replays a 5xx for a key by design, as Stripe documents, is reported as a key
      that fails for good.
    - The retries run once the faults end, in the read-back. The tester does not model a client
      that retries during the faults with a back-off. It does not model a client that gives up
      and sends again with a new key, as Svix's SDKs do, either.
    - Faktory's and Dkron's losses need resources that hydo-drive does not have. Faktory speaks
      its own protocol, and no plan drives Dkron's job API.
    - The default at the epoch 12 (`EpochDefaults::drive_retries`) and hydo-drive's re-pin wait
      for the lead's pass.

326. What Milestone 567 (tentative number), the account of a failure, leaves open.
    The number may change at the merge, because other branches add items too.
    - The likely cause is a rule over the type of fault and the broken promise. hydo does not read
      the app's code, so the account names a place in the code only when a log line or a stack
      names one. In the nine measured examples, only InvoiceShelf's log named one, and it was in
      a library.
    - The account compares the run with no passing run. The facts that the upstream reports
      took from a contrast run are not in it. Examples are the kill of Zipline that loses nothing,
      the graceful stop of OpnForm, and the serial runs of EverShop and Kimai. `hydo explain --why` makes such runs, at
      their cost.
    - An exploration keeps no services' logs, so a problem's account in `hydo report` of an
      exploration quotes no log lines. Its run directory (`hydo inspect diagnose --problem N`)
      has them.
    - A run without history records (`HYDO-HIST`) gives no times, and the ids are ordered by the
      confirmed list only. A check whose output names ids that no history record holds gives
      no "when" sentence (EverShop's orders, Kimai's timers).
    - The system's name is the manifest's `name:` when no README spells it (`Opnform-dur`, and
      `Production` for InvoiceShelf's import).
    - The goldens `hydo/crates/hydo-cli/tests/golden/report/run.html`, `run.txt`,
      `exploration.html` and `exploration.txt` hold the pages and texts before the account. They
      need `HYDO_BLESS=1` at the merge.

327. What Milestone 570 (tentative number), the contrast runs, leaves open.
    The number may change at the merge, because other branches add items too.
    - A test command that sends its requests at once by itself gets no serial contrast. hydo
      changes only how many commands run at once, so EverShop's race (four checkouts in one
      command) has no contrast. A workload setting that tells a command to send one at a time
      would close it.
    - A check that also fails for a second reason hides the contrasts. PhotoPrism's check of
      album pairs fails after a clock step with `404 Album not found`. Without a step, and with
      every smaller step, it fails with edits lost in a race (the example's finding 1), so each
      clock contrast fails another way. The account then says only that the check also breaks
      for another reason.
    - A power cut after a kill (InvoiceShelf's `K=webapp@3+4 C=20`) gets no kill contrast,
      because a schedule has one `K=` token. A list of both kills in one token would need its
      own restart step for each service.
    - The kill in place of a pause also loses what the paused service held in memory. For Svix,
      the kill of Redis that loses the messages too does not tell an unreachable Redis from a
      Redis that lost its queue.
    - On a link (`N=a-b`, `N=a-*`) each direction carries requests and answers. The account
      names the packets of each direction, and it says that only the answers were lost for a
      service's port only.
    - Each contrast is one run. hydo tries the moved fault at two steps from it, and does not
      search for the edges of the window.
    - `hydo explore --contrast` runs the contrasts after the exploration, outside its pool of
      workers. `hydo ci run` has no `--contrast`.

328. What Milestone 568 (tentative number, the leak finder) left open. The number may change at
    the merge, because other branches add items too.
    - Every run of the proof ran on hvx. The KVM and Mac engines read the account with the same
      code (`RESOURCES`), so they read the sockets, the anonymous memory, and the parents too,
      but no run on them used `--leaks`.
    - The readings come at the ends of the composer's commands. A manifest's `workload.run`
      gives none, and the run says that the test judged nothing.
    - The test judges the second half of the readings. A leak that starts late in a run, such as
      after a fault in its last rounds, can rise in too few windows to fail it.
    - Memory fails a run only from 64 KiB per command over at least 64 readings, a limit from
      six examples. A slower memory leak is reported, and a soak run with more commands shows
      whether it keeps its rate.
    - A file system's growth is reported only. A file left behind per request on the data disk
      looks like a store's data.
    - Rows of a table that should be cleaned up are not counted. A count from a database needs a
      command in the guest, which changes the run.
    - One run holds at most 65,536 messages (`hydo_engine_proto::MAX_SENDS`), about 9,000
      commands. A soak of hours needs runs that continue each other.
    - A recovery boot after a power cut runs no command, so it gives no reading.

329. What Milestone 571 (tentative number, the API consistency check) left open. The number may
    change at the merge, because other branches add items too.
    - The check claims that each object behaves as one copy. An app that documents a lag of its
      read replicas has no `lag` setting yet, so a read within the lag would be reported.
    - The list is one page. `list-agrees` cannot tell a page that leaves an object out from a lost
      object, so the plan's `list` line must ask for a page that holds every object.
    - `hydo-drive init` checks that the list shows its trial write at once, as a whole word of
      the answer's JSON. A list that a worker fills later, or that shows the value inside HTML
      (Mastodon's statuses, `<p>value</p>`), fails the init, so Mastodon's plan has no list.
    - The workload is opt-in. Its records fill hvx's 64 KiB console after about six sessions, so a
      default on every `--auto` folder waits for shorter records or a larger buffer.
    - hydo-drive's new commands are in its next pin, at the epoch 12. Until then a folder that uses
      them needs hydo-drive built from the repository (`HYDO_DRIVE_BIN`).
    - Karakeep's plan signs in with an API key of a fixed name, which Karakeep refuses a second
      time. A recovery boot has no saved session, so the read-back after a power cut is an ERROR.
    - The four apps' plans claim no versions, so no lost update of a real app was judged.

330. What the plan language of hydo-drive cannot say for a recorded session (Milestone 573,
    tentative number, workloads from recorded traffic). Milestone 575 (tentative number) built
    the five steps that this item named first. They are a `firstuser` request that answers with a
    redirect, `token json <path> as <Header> <Scheme>`, and a header whose value is a kept name.
    They also are the `csrf` line with `{csrf}`, and multipart bodies on `login`, `firstuser` and
    `setup` lines.
    The number may change at the merge, because other branches add items too. What stays:
    - The lines of Milestone 575 need its build of hydo-drive. The pinned build of the
      fingerprint epoch 11 refuses them, so a plan with them runs with `HYDO_DRIVE_BIN` until the
      epoch 12's re-pin. The converter writes them already.
    - One account per client: all clients share the recording's account.
    - `{csrf}` is put into headers, the sign-in's request, and the bodies of `write`, `patch` and
      `job`. A `setup` body or a read's body sends it as the text `{csrf}`.
    - A kept name in a `form` body is sent as it is, not URL-encoded. Only `{csrf}` is encoded.
    - A write whose body holds `{csrf}` reads the session file twice: once for its headers, and
      once for the token in its body. When another command signs in between the two reads, the
      write sends one session's cookie with the other session's token. The app then refuses
      the write, and it counts as failed, not lost.

331. What Milestone 573 (tentative number, workloads from recorded traffic) left open.
    - The access log is designed (`docs/design/traffic-workloads.md`) and not built.
    - hydo ships no recording proxy. The proof recorded curl sessions with a proxy of its own,
      outside the repository, and browser sessions with Playwright's `recordHar`.
    - All clients share the recording's account. A session per client, or a sign-up per client,
      is not made.
    - A recording's updates and deletes (`PUT`, `PATCH`, `DELETE` of an item) do not become
      `patch` lines or checks of their own. Only the creates and their reads do.
    - A list read keeps the recording's page size unless its query names `limit`, `per_page`,
      `size` or a similar parameter. A run that writes more items than one page holds reads
      some back as lost. The proof's runs wrote fewer.
    - A recorded `Idempotency-Key` header becomes the retry lines of Milestone 566 since
      Milestone 575 (tentative number). No recorded app sent one, so only unit tests cover it.
    - `--from-postman` has unit tests and no proof on a real collection.
    - ntfy 2.38.4 lost its last acknowledged message after a power cut in the recorded workload,
      also with `pragma synchronous = full`. It lost it in `disk=none | run C=20` and in 4 of 20
      seeds, and in 5 of 20 with Milestone 575's hydo-drive. The message is not in the cache file
      after the cut. The hand-written client lost none in 51 power cuts. The cause is not known, and no native reproduction ran: a candidate, not
      posted.

332. An acknowledged write just before a power cut can lack its outcomes line (Milestone 578,
    tentative number). At the epoch 12 with the re-pinned hydo-drive, SFTPGo's `disk=cut | run
    C=10` and Shiori's seed 42 each end as `ERROR check writes.acked-outcome could not be
    evaluated`. The last write before the cut (`r0-15`, `r0-10`) is in the recovery boot's
    `/tmp/hydo/acked`, but `/tmp/hydo/outcomes` has no line for it. So the read-back skips it, and
    the claim stays undecided (Milestone 550). hydo-drive appends the outcome before it prints
    `acknowledged`, so the line is missing from what the host carries across the cut, not from
    what the drive wrote. Every other write was read back. Two questions were not investigated
    further. Which copy of the outcomes file does the host carry? Should it take the outcome from
    the run's history, as it takes the acknowledgement?

333. The window of the Qdrant example's `pause-check.sh` at the epoch 12 (Milestone 578,
    tentative number). The debug copy's uptime lines put the test's reload at 240 ms after the
    workload's start. On KVM the failing starts of the pause are 60, 130, and 194 ms, though. The
    default window (from 30 ms before the reload to 20 ms after it) found none, and the pass found
    them with `PRE=240 POST=600`. The debug copy's extra output moves the test's timing, so its
    clock is no guide to the buggy copy's. A search over the whole test, or a window taken from
    the buggy copy's own events, would find them without the wider settings.
