# Determinism and environment hazards

The guest is one Linux virtual machine. It has:

- one virtual CPU by default, and `guest.ram_mib` of RAM (default 1024 MiB);
- no network outside the guest: loopback, or with `network: bridge` one bridge between the
  services' own namespaces;
- a read-only root (an image service can have a writable one, `writable: true`), and one data
  disk on `/data`;
- a clock and a random generator that hydo makes deterministic.

Check each item and report what you found.

## Handled by hydo (nothing to do)

- The random generator is seeded deterministically, so `getrandom()` and `/dev/urandom` do not
  block.
- Loopback is up; the realtime clock starts at `guest.clock_start`. The format's default is
  2026-01-01; `hydo init` and `hydo compose` write the day they ran. Software built after the
  clock start sees its own files and catalogs in the future, so keep `clock_start` after the
  newest release in the image.
- Services start in dependency order with readiness waits (`start_after: started` for a cluster
  whose readiness needs its peers, `hydo guide services`); killed services are restarted; the
  recovery boot after a power cut is automatic. A service that crashes by itself is started again
  only at the heal, unless it has a `restart:` policy such as `always` or `on-failure`. The policy
  is in force from the service's start, also when hydo starts it again after a fault
  (MANIFEST.md, section `Restart policies`). A service that
  does not come back at the heal ends the run in ERROR,
  unless it has `restart_may_fail: true` (MANIFEST.md "A restart after the faults that may fail").
- Faults (kill, pause, the freeze of a power cut) reach a service's whole process tree.

## Must be checked per project

- **Network access.** Anything that downloads, resolves external names, sends telemetry, checks
  for updates or contacts a license server at start fails. Turn it off in the configuration, or
  report it as a blocker. Outside services that the system calls become fakes
  (`hydo guide outside-services`).
- **Programs that need their vendor.** Some programs refuse work when they cannot reach their
  vendor's cloud. `Rocket.Chat` 7 and later restrict a workspace without a license whose
  statistics never reached the cloud, and the restriction starts with the first start. Every
  message is then answered `HTTP 400 {"success":false,"error":"restricted-workspace"}`. The
  diagnosis names this when a log or a command's output says `restricted-workspace`. A test
  needs a license, or a changed copy of the file that decides it: put the copy into the root
  with `root.files` and mount it over the image's file with `mounts:`. The example
  `hydo/onboard/examples/rocketchat` does this (`hydo/airgap/`).
- **The guest's own host name.** Every service shares the guest's host name: `hvm` on the Mac
  engine, `(none)` on hvx and KVM. A program that looks it up stops at its start when
  `/etc/hosts` lacks it, as Kafka's broker does with `java.net.UnknownHostException: hvm` for a
  listener without an address. `hydo compose` writes `127.0.1.1 hvm (none)` into the manifest's
  `/etc/hosts`. Add that line to a hand-written `root.text` `/etc/hosts`, or set
  `guest.hosts_own_name: true` (MANIFEST.md, "The guest's own host name"). `hydo build --check`
  warns when the line is missing.
- **Members that advertise their own host name.** Without `guest.service_hostnames`, every
  service has the guest's one host name, which resolves to a loopback address. A cluster member
  that sends its peers its own host name then sends one that they cannot reach. Every Kafka
  broker without an advertised listener advertises `hvm`, and an Erlang node is `rabbit@hvm` in
  every service. With `network: bridge`, set `guest.service_hostnames: true` (the default from the
  fingerprint epoch 9). Each service then has its `hostname:` or its name, at its own address
  (MANIFEST.md, "Each service's own host name").
- **Listening address.** On one shared loopback network, bind every service to 127.0.0.1 (or to
  its `addr:`). With `network: bridge`, a service that others call must listen on `0.0.0.0` or on
  its `addr:`. Inside its namespace, 127.0.0.1 is reachable only from the service itself, as in a
  container. Its peers, the workload, and the checks connect from outside it; the workload and
  the checks connect from 10.89.0.1. External addresses do not exist.
- **Writable paths.** Only `/data` (persistent, the fault target) and `/tmp` (lost at a power
  cut) are writable. Point data, logs, sockets, and PID files there. An image service also gets
  the writable paths of its `mounts:`. Since the fingerprint epoch 5 an image service's `/tmp` is
  its own, as a container's is. The workload and the checks find its files under
  `/tmp/oci/<service>/`, and a socket there is not reachable at its `/tmp` path from outside.
- **CPU features.** The guest CPU is x86-64-v2 by default (SSE4.2, POPCNT). It has no AVX and
  no AVX2. Binaries built for x86-64-v3, or that need AVX at start, stop with one of these
  messages: `illegal instruction`, `invalid opcode`, `CPU ISA level is lower than required`. Set `guest.cpu: v3` (x86_64 only;
  AVX/AVX2, FMA, BMI1/2; no AVX-512), or use a build for the baseline. On the Mac the guest is
  arm64: images and binaries must be built for linux/arm64.
- **CPU caches.** The guest's CPUID describes a fixed cache hierarchy by default (x86_64,
  `guest.cpu_cache`, since fingerprint epoch 2). With `guest.cpu_cache: false` it describes no
  caches, and the glibc 2.28 of Red Hat Enterprise Linux 8 and its rebuilds (AlmaLinux 8, Rocky
  Linux 8, UBI 8) then crashes in `memcpy` at `guest.cpu: v3`. The programs of such an image end
  with a segfault in `libc-2.28.so`. `hydo build` warns when an image needs the key.
- **Memory.** Every service together must fit in `guest.ram_mib` (at most 8192 MiB). Cap heaps
  and caches explicitly (JVM `-Xmx`, database buffer pools, Redis `maxmemory`). The host needs
  that much free memory for every guest that runs at once. `hydo run` refuses a guest that does
  not fit, and `hydo explore` sizes its pool from the guest's RAM: one 8 GiB worker on a 16 GiB
  machine.
  A service that is killed needs its room again when it starts again. `hydo onboard --auto`
  reads the services' resident memory after its run without faults (`resources.json` in the run
  directory) and raises `guest.ram_mib` when they took more than the import's guess. Twenty's
  server and worker took about 2,000 MiB beside a guess of 1,280 MiB. The run without faults
  passed, but every restart of the server then waited for minutes in a guest out of memory.
- **One CPU.** Set worker and thread counts to 1 or 2 where the program sizes them from the CPU
  count (Go: `GOMAXPROCS=1`; JVM: `-XX:ActiveProcessorCount=1`; database I/O threads).
- **JVM services.** Use deterministic-friendly flags: one synchronous C1 compiler
  (`-XX:TieredStopAtLevel=1 -XX:CICompilerCount=1 -XX:-BackgroundCompilation`), Serial GC
  (`-XX:+UseSerialGC`), a fixed heap (`-Xms` = `-Xmx`), `-XX:-UsePerfData`,
  `-XX:-UseContainerSupport`, `-Xshare:off`, and a fixed time zone and locale
  (`-Duser.timezone=UTC`).
- **Python services and tests.** An image gives every file one fixed time, so Python's bytecode
  caches (`__pycache__/*.pyc`) look stale and Python compiles every module again in every run.
  That costs guest time and can print a warning, which a test suite with warnings as errors
  turns into failures. `root.fix_pyc` (on by default since fingerprint epoch 2) rewrites the
  caches to match (`hydo guide manifest`, section `Python bytecode`).
- **Wall clock in data.** Timestamps in payloads or keys make runs differ when the clock is
  stepped; derive values from `$HYDO_CMD_ID` or `$HYDO_SEED` instead. Expiry, TTL, or lease
  logic is affected by clock-jump faults on purpose: note it as a target, not as a hazard. If a
  check compares times from before and after a power cut, set `guest.clock_after_cut`. Set it
  too when the system stores times and checks them when it starts (hybrid clocks, leases).
  Without it the recovery boot's clock starts at `clock_start` again (`hydo guide faults`).
- **Programs that gather entropy from the clock.** Some crypto libraries time short pieces of
  work with the clock when they start, and test that the times vary. Each read of the guest's
  clock moves it by the same step, so the times repeat and the test fails. Set
  `guest.clock_jitter: true`: each read then also moves the clock by a seeded amount, the same in
  every run (MANIFEST.md, "Programs that time their own work"). The key works on all three
  engines: on hvx with a module built from this hydo (`hydo module install`), on KVM, and on the
  Mac engine. Three cases are known:
  - Recent AWS-LC seeds its random generator from CPU jitter at its first use, also outside FIPS
    mode. Rust programs get it through rustls' default crypto provider `aws-lc-rs` (aws-lc-sys
    0.48 has it). Without the key the program stops with SIGABRT (exit status 134) and prints
    nothing. The example `rustls-entropy` shows it.
  - AWS-LC in FIPS mode, as Rust's `aws-lc-rs` builds it with its `fips` feature, stops with
    `AWS-LC FIPS failure caused by: CPU Jitter entropy RNG initialization failed` (exit status
    134). Set the key, run a build without FIPS mode, or run the programs that the entrypoint
    starts (the authentik example runs authentik's Python programs instead of its Rust
    entrypoint `ak`).
  - Go's FIPS mode (`GODEBUG=fips140=on`, or a program built with `GOFIPS140`) stops with
    `panic: fips140/drbg: failed to obtain initial entropy` from Go 1.26 on. Set the key, or turn
    the mode off. When an image's entrypoint sets the variable itself, run the program directly
    with `entrypoint:` (the SeaweedFS example).

  `hydo build --check` finds such programs before the first run. It reads the programs of
  `root.files` and each image service's program in its image. It names each one that carries
  AWS-LC's jitter functions (`jent_`) or AWS-LC's source paths. It also names a Go program whose
  build information or environment turns on FIPS mode. The check only warns about a manifest that has no key, because
  the key changes the clock of every run, and with it the fingerprints of the runs recorded
  before. `hydo onboard --auto` and `hydo compose` set the key in a manifest that they write, with
  a comment that names the program.

  `hydo inspect diagnose` and `hydo run` name the cause when a service's log has either message.
  When a service or a workload command stops with SIGABRT (exit status 134) and its log names no
  cause, they look at its program in the image's root tree. For a workload command, the programs
  are those that its script names. For a program with AWS-LC's jitter functions, the line
  says that AWS-LC's jitter entropy failed in the deterministic guest, and names the key to set.
- **Programs that measure themselves for a fixed time.** The Mac and KVM engines move the guest's
  clock only at VM exits, a few microseconds each. A program that computes for a fixed time of
  its own clock between few exits then takes far longer in host time. Syncthing measures its
  hashing speed at every start, three times for 150 ms of its clock. That took about an hour on
  KVM, where the guest has no SHA instructions. Turn such a measurement off where the program
  has a setting for it. Syncthing has none: its log level `WARN` did not stop it. Run such an
  image on the Mac engine, whose guest has SHA instructions, or on hvx. The KVM and Mac engines
  end such a run as a SPIN after 300 s of host time with a crawling clock, and name the cause in
  the engine's log. `HYDO_KVM_CRAWL_SECS` and `HVM_CRAWL_SECS` set the time, and 0 turns it off.
  hvx counts the guest's branches and has no such limit. A loop that unmaps memory can fill the
  guest's RAM first, as a shell loop did on the Mac. The guest kernel frees its records of each unmapped
  region only after a timer tick, which needs guest time. The run then ends as a SPIN in the kernel's
  memory reclaim, and the engine's line names the crawl before it.
- **Threads that spin in user code.** A thread that waits for another thread in a loop without a
  system call gives the Mac and KVM engines no point where the guest's clock moves. Such a run
  ends as a SPIN in user code, and the engine names the loop's address. The loop clock is on with
  `HYDO_LOOP_CLOCK=1`, and by default from the fingerprint epoch 10. Then hydo runs the schedule
  again with the address in the schedule's `loop=`. An exploration runs every later schedule with
  it too. The schedule that `hydo run` records and that `hydo explore` reports carries that `loop=`,
  so a replay on any host counts at the same addresses. Which loops a run names still depends on
  the host. A wait without an exit that ends by itself after 10 s of host time is a SPIN on a slow
  host, and not on a fast one. So a schedule without `loop=` can get another `loop=`, and
  another value, on another host. Replay the recorded schedule, or set `HYDO_KVM_SPIN_SECS`
  (KVM) or `HVM_SPIN_SECS` (the Mac) higher on a slow host. Pulsar's values on KVM also differ
  between AMD and Intel hosts. hvx counts the guest's branches and needs no `loop=`.
- **Programs that signal their parent.** Some programs send their parent a signal when they are
  ready: gunicorn's `when_ready` hook in authentik sends SIGUSR1, and authentik's worker sends
  SIGUSR2. In a container the parent is the container's process 1, which takes the signal. In the
  guest the parent of an image service's program is hydo's agent. A program that runs as another
  user may not signal it, and gunicorn stops with `PermissionError: [Errno 1] Operation not
  permitted`. Give the service `own_parent: true` (MANIFEST.md, "The parent of an image service's
  program"). An image built at the fingerprint epoch 8 or later has it by default.
- **Background timers.** Periodic timers of 100 ms or less (a server `hz` of 10 or more) cost
  guest time; lower them where the project allows (`hz 1` for Redis).
- **Services that refuse to run as root** (PostgreSQL and others). Everything in the guest runs
  as root. Add the user to `/etc/passwd` and `/etc/group` under `root.text`, `chown` its data
  directory in `setup`, and start it with `su <user> -s /bin/sh -c "exec ..."` so that the
  service keeps the process id that kills and pauses target. Image services take `user:`.
- **Processes that leave the tree.** A process that double-forks or calls `setsid` into a new
  parent is not reached by kills and pauses. Check `ps` in the guest for such services.
- **Daemonizing and PID files.** Services must stay in the foreground.
- **Containers inside the guest.** Docker and cgroup sandboxes are not available; run the
  binary directly or as an image service. An image service's root can be an overlay file system
  (`writable: overlay`), which hydo mounts itself.
- **Kernel modules.** The guest kernel is a fixed Linux 6.6 build; a program that needs a module
  the image does not load (FUSE, special filesystems) is a blocker to report.
- **`/proc/<pid>/io`.** An image built at the fingerprint epoch 7 or later has the file
  `/proc/<pid>/io` on every engine. An image built before boots the Mac and KVM guest kernels of
  its own epoch. They have no I/O accounting, so the file does not exist there. hvx's kernel has
  always had it. A program that needs the file at start does not start on such an image. Typesense
  30.2 stops with SIGSEGV at every start: its bundled brpc reads `/proc/self/io` in a static
  initializer and logs the failure before its logger is set up. Rebuild the image with a hydo of
  epoch 7 (`hydo build`). Without the file VictoriaMetrics logs one `ERROR` line, which the
  `errors:` scan reports. `guest.proc_io: false` boots the kernels of epoch 6 again, for a
  project that compares fingerprints with runs from before (MANIFEST.md, "I/O accounting").
- **busybox tools in checks.** Checks run busybox: `grep -v -x -F -f FILE` with an EMPTY `FILE`
  matches every line (GNU grep matches none), so "acknowledged ids that were not read back" comes
  out empty exactly when nothing was read back. Compare sets with `awk` keyed on `FILENAME`, or
  with `hydo-check`.
- **Console size.** The guest console holds 64 KiB per VM on hvx and 32 MiB on the KVM engine
  and the Mac. When an hvx run fills it, the run's console ends with a `HYDO-CONSOLE-CUT` line,
  and `hydo run`, `result.json` and `hydo report` warn that the console was cut. A messages check
  that the missing records break is then an ERROR that names the cut, not a loss. Print short
  lines; do not print every acknowledged id, and record one history operation per batch. A long
  history (thousands of operations) fits on the KVM engine or the Mac.
