# hydo.yaml — the project manifest

A project is onboarded by writing ONE file, `hydo.yaml`. `hydo build` (or the `hydo-build` program) compiles it
into a guest image whose first process is the small guest agent `hydo-agent`; the host
controller (`hydo-control`, inside `hydo`) drives any manifest through it: it starts the
services, runs the workload under the explorer's faults and checks the invariants. No
per-project build script or boot script is written by hand. (Until Milestone 136 a generic shell
init, `hydo-init.sh` with extensions spliced in per manifest, did this inside the guest; images
built then still run.)

This file explains the project format to people and to tools that generate manifests; the
authority is the schema generated from the format's types and the permanent example documents
("The project format" below). The onboarding skill (`plugin/skills/onboard/`, an Agent Skills
folder that any AI tool can follow; `hydo guide skill` prints it) reads a repository and writes
its `hydo/` folder, taking every fact from the installed hydo: `hydo guide` (the topics in
`hydo/guide/`), `hydo guide manifest` (this file) and `hydo guide schema` (the schema). Complete
examples: `examples/redis/hydo.yaml` (one service, about 60 lines),
`examples/stack/hydo.yaml` (MySQL + Kafka + Redis + a gRPC front door),
`examples/redis-oci/hydo.yaml` (Redis from the official Docker image, no file list),
`examples/etcd/hydo.yaml` (a replicated system: a three-member etcd cluster, with link faults
between members), `examples/stack/hydo-read.yaml` (the stack's invariants written with the
ready-made store readers, see "Reading the stores"), and
`hydo/knownbugs/sqlite/hydo.yaml` (no service: a multi-threaded program using SQLite; one
manifest, two versions via `params:`).

## The project format (one model, `format: 1`)

A project is one document, however it is written: a `hydo.yaml`, a JSON plan (what an SDK
writes), the plan's `test:` section, and the `hydo/` folder are spellings of ONE model. The model
is the Rust types in `hydo/crates/hydo-manifest/src/model.rs`. The authority for what is valid is
not this file but the JSON Schema generated from those types, **`hydo/schema/project-v1.json`**,
and the permanent example documents in **`hydo/schema/examples/project/v1/`** (one case per
directory, each with `model.json`, the model it reads into; `INDEX` lists them). The format is
**experimental until hydo 1.0**, and it already follows these rules:

- **A version in every document.** `format: 1`. A document without `format:` is read as format
  1 (every file written before it existed). A hydo that sees a newer format refuses the file
  before it reads any other key, and names the format it needs: `format: this file is written in
  project format 2, and this hydo (0.16.0) reads project format 1 only; install a newer hydo, one
  that reads format 2`. `hydo_version:` is a different, optional pin: the hydo release the
  project was made for (what runs in the guest), checked against `hydo/VERSION`. A plan that
  says `"0.3"` builds on hydo 0.3 and on every newer release of the same major, such as 0.4 or
  0.9, so a project keeps its pin across releases. An older hydo refuses it and names the
  release it needs. A document that uses a key added in a later release should pin that release
  (`hydo_version: "0.4"`), so an older hydo says which release it needs instead of "unknown
  field".
- **Additions only within a version.** New optional keys and new values may be added; renaming,
  removing or changing the meaning of a key is not. Unknown keys are errors (typos are caught).
  A test compares the schema with the schema of the last release
  (`hydo/schema/released/project-v1.json`) and fails on any change that is not an addition; a
  second test fails when an example document reads into another model than its `model.json`.
- **Breaking changes only as a new format version,** read beside the old one for a long
  transition. **`hydo migrate [hydo.yaml] [--check] [--out FILE | --stdout]`** rewrites a file
  in the canonical spelling of the current format: it adds `format: 1` and replaces retired
  spellings, and before writing it checks that the new file means exactly the same (the same
  validated data and plan). A file with a retired spelling is written anew from its data
  (comments are not kept); otherwise only the `format: 1` line is added.
- The schema fixes the keys, their nesting and their kinds of value. Value rules (name patterns,
  ranges, references between keys) are checked by `hydo build` after `params:` are replaced;
  any string may hold a `{{param}}` reference, also where a fixed set of values is expected.

**Top-level keys:** `format`, `hydo_version`, `name` (required), `description`, `guest`,
`network`, `root`, `data`, `env`, `shell`, `params`, `services`, `provision`, `workload`,
`knobs`, `invariants`, `checks`, `faults`, `freeze_match`, `fakes`, `proxies`, `emulators`,
`errors`, `buggify`, `test`.

**The `hydo/` folder is not a second format.** It is a directory convention: files next to the
manifest (`hydo/hydo.yaml`, or any manifest whose directory has them) fill parts of the same
model, exactly as these entries written in the file would:

| file | the model entry it is |
|---|---|
| `workload/<kind>_<name>` | `test.commands[]`: `{name, kind, run: [/hydo/workload/<file>], content: <first 16 hex digits of the file's SHA-256>}`; a `# hydo: timeout=N` header gives `timeout` |
| `checks/final_<name>`, `checks/always_<name>`, `checks/eventually_<name>` | `test.checks[]`: `{name, kind, run: [/hydo/checks/<file>]}`; the header gives `every` / `within`, `after`, `poll`, and `# hydo-msg:` gives `msg` |
| `checks/final_<name>.sql`, `checks/always_<name>.sql`, `checks/eventually_<name>.sql`, not executable | `test.checks[]`: `{name, kind, run: [hydo-sql, none, --file, /hydo/checks/<file>, --on, <store>]}`: a query that must return no rows; the header (`--` comments) `-- hydo: store=<endpoint> every=N within=N after=... poll=N` and `-- hydo-msg:` (Milestone 182; an executable `.sql` file is an ordinary check, as before) |
| `checks/linearizable_<name>`, `checks/list_append_<name>` | top-level `checks[]`: `{id: <name>, type: linearizable or list-append, history, msg, final: "exec '/hydo/checks/<file>'"}`; the header gives `history`, `model`, `initial`, `consistency` |
| `regressions/<name>.schedule` | `test.regressions[]`: `{name, schedule, expect}` and, from its comment lines, `commands`, `compose`, `contents` |

Kinds are the file name's prefix (the longest that matches); a `helper_*` or dot file is no
entry; a name in both the file and the folder is an error; a header is read from the first 4 KiB.
Each directory is copied whole to `/hydo/<dir>/` on the read-only root. Example:
`hydo/schema/examples/project/v1/examples-redis-composed-hist-folder/` and its `model.json`.

**Retired spellings** (format 1 still reads them, `hydo migrate` rewrites them): a history check
written in `test.checks` (`kind: linearizable`, `list_append` or `list-append`) is the same thing
as a top-level `checks:` entry, so the model has it once, in `checks:` (the entry the expansion
always made from it: `id` = the name, `msg` = the msg or the name, `final` = the `run` as a shell
command). The Rust test SDK (`hydo-test`) still writes the old spelling; it is read the same.
Example pair: `retired-history-check-in-test` and `retired-history-check-in-test-migrated`.

**Kept apart on purpose:** `invariants:` and `test.checks` are both properties, but different
runners run them: hydo runs an invariant's shell command as it is; the composer runs a check
(argv or shell) under `test.command_timeout`, with the prelude and `HYDO_CHECK` set, a timeout
counting as "could not be evaluated". Likewise `workload.run` (numbered steps) and
`test.commands` (composed commands) are two ways to drive the system, and a plan with test
commands may not also have `workload.run`. Merging either pair would change what runs in the
guest.

## What the user writes, and what is automatic

You write: which files make up the guest (store paths, host files, or a Docker/OCI image per
service), how each service
starts and how to tell it is ready, a workload split into numbered steps, the invariants as
shell commands, and optionally the durability settings the explorer may relax.

Automatic, for every project: the read-only ext4 root and the journaled ext4 data disk
(byte-reproducible), busybox, the deterministic CRNG seed, loopback networking, a fixed
start date for the clock, starting services in dependency order with readiness waits, the
explorer protocol (snapshot points S0/S1, one command per stop), every fault kind — kill,
pause, network loss, one-way loss, power cut, clock jump, disk faults — applied by service
name, restarting crashed services, HYDO-ASSERT records for every invariant, and the
HYDO-ORACLE verdict line the explorer reads.

## How a run goes

1. Boot. The init mounts `/proc`, `/sys`, `/dev`, `/tmp`, seeds the CRNG, brings `lo` up.
2. **S0** (snapshot point). The clock is set to `guest.clock_start`.
3. Provision: mount the data disk on `/data`, create `data.dirs`, start every service (in
   order), run `provision`, `sync` (provisioning is never part of the window under test).
4. **S1** (snapshot point). The explorer types one schedule, e.g. `run K=redis@5+3 C=12`.
5. Workload: steps `0 .. steps-1` run in ranges; between ranges the faults of the schedule
   are applied at their step numbers. `every:` invariants run in the background.
6. Without a power cut: faults are healed, dead services restarted, `workload.retry` runs,
   then every `final` invariant is checked and ONE verdict line is printed.
   With a power cut: everything freezes; only data that reached the disk survives; a fresh
   VM from S0 mounts that disk, starts the services (crash recovery; services with
   `recovery: false` are skipped) and checks the `final` invariants.

Without `hydo_phase=serve` on the kernel command line the image runs the same steps once, with
no faults ("solo").

## Schema

All keys are optional unless marked **required**. Unknown keys are errors (typos do not
silently do nothing). This is a commented tour; the complete list of keys and kinds of value is
the schema, `hydo/schema/project-v1.json` ("The project format" above).

```yaml
format: 1                      # the project format (a file without it is read as format 1)
name: myapp                    # required. lowercase letters, digits, '-'
description: one line          # free text, anywhere below too

guest:
  ram_mib: 1024                # guest RAM in MiB (default 1024): 256..8192
  clock_start: 1794096000      # unix seconds the realtime clock starts at (default 2026-01-01;
                               #   hydo init and hydo compose write the day they ran)
  clock_after_cut: 60          # optional: after a power cut the recovery boot's clock continues from the cut, + 60 s
                               #   (without it the recovery boot's clock starts at clock_start again)
  outcomes_after_cut: false    # optional: after a power cut the recovery boot's $HYDO_OUTCOMES holds the first boot's last outcomes
                               #   (default true since fingerprint epoch 6); see "Outcomes after a power cut"
  files_after_cut: true        # optional: after a power cut the recovery boot has the files of /tmp/hydo that the test names
                               #   (default true from fingerprint epoch 10); see "Files after a power cut"
  faults_file: true            # optional: every command gets $HYDO_FAULTS, the faults of the run so far; see "The run's faults"
  violation_logs: true         # optional: a run that fails keeps the end of each service's log in logs/
                               #   (default true from fingerprint epoch 8); see "Service logs of a failed run"
  resolv_conf: true            # optional: a lookup of a name that /etc/hosts lacks fails at once
                               #   (default true from fingerprint epoch 8); see "Name lookups"
  ready_as_user: true          # optional: a readiness check's hydo-oci runs as the service's user
                               #   (default true from fingerprint epoch 8); see "Readiness checks as the service's user"
  hosts_own_name: true         # optional: hydo's /etc/hosts names the guest's own host name
                               #   (default true from fingerprint epoch 9); see "The guest's own host name"
  service_hostnames: true      # optional (network: bridge): each service has its own host name
                               #   (default true from fingerprint epoch 9); see "Each service's own host name"
  container_sysctls: true      # optional: Docker's network settings in each service's network (ports below
                               #   1024 for every user; default true from fingerprint epoch 10); see "Kernel settings"
  hostname_env: true           # optional: each image service gets the variable HOSTNAME, as Docker gives it
                               #   (default true from fingerprint epoch 10); see "The host name variable"
  reboot: true                 # optional: a guest program may ask for a reboot (console line HYDO-REBOOT); see "Reboots"
  disks:                       # optional (the Mac and KVM engines): disks beside the main one; see "Added disks"
    - {name: emmc, size_mib: 64, cache: volatile}
  cpu: v3                      # guest CPU level (x86_64 only): v2 (default) = x86-64-v2, no AVX;
                               # v3 = adds AVX/AVX2, FMA, BMI1/2, F16C, LZCNT, MOVBE, XSAVE
  cpu_cache: false             # optional (x86_64): CPUID describes the CPU's caches (default true
                               # since fingerprint epoch 2); see "The CPU's caches"
  kernel: containers           # optional: the guest kernel for containers and Kubernetes on the
                               # Mac and KVM engines; see "The guest kernel for containers"
  root: disk                   # optional (the Mac engine): the root file system on the disk, not in
                               # guest RAM (default with browser:); see "The root on the disk"
  branch_tick: true            # optional (the KVM engine on Intel): interrupt code that runs
                               # without VM exits; see "Loops without VM exits"
  clock_jitter: true           # optional: each read of the clock moves it by a seeded
                               # amount; see "Programs that time their own work"
  work_clock: true             # optional (the KVM engine on Intel): the clock also counts the
                               # guest's branches; see "Programs that time their own work"
  cgroup2: false               # optional: no cgroup2 mount on /sys/fs/cgroup at boot (default
                               # true since fingerprint epoch 4); see "The cgroup2 mount"
  exact_tick: true             # optional (hvx): the guest keeps time with its TSC (default
                               # from epoch 5); see "The guest's timer tick on hvx"
  path: false                  # optional: every command hydo starts gets PATH, so a program it
                               # starts finds hydo-oci by name (default true since fingerprint
                               # epoch 6); see "Services from a Docker/OCI image"
  proc_io: false               # optional (the Mac and KVM engines): the guest kernels of epoch 6,
                               # without /proc/<pid>/io (default true since fingerprint epoch 7);
                               # see "I/O accounting"

network: bridge                # loopback (default): one network for everything in the guest;
                               # bridge: each service in its own network namespace at its addr:
                               # (on arm64 with the second guest kernel; see "Service networks")

root:                          # what goes on the read-only root filesystem
  size_mib: 1792               # default: 1.3 x the content, rounded up to 64 MiB
  nix: [/nix/store/...-mysql-8.4.10]   # store paths; each FULL closure is copied to the
                                       # same path, so binaries run unchanged
  files:                       # host file or directory -> guest path
    - {src: build/myapp, dst: /bin/myapp, mode: "0755"}   # src relative to hydo.yaml, or ~ / absolute
  text:                        # small files written inline
    /etc/myapp.conf: |
      port 8080
  dirs: [/etc/myapp]           # empty directories to create
  share_images: true           # image services with the same image (config digest) share one
                               # unpacked tree, each on its own mount of it with its own /tmp
                               # and mounts (default false: one copy per service;
                               # `hydo compose` writes true when services share an image)
  fix_pyc: false               # Python bytecode caches (__pycache__/*.pyc that check their
                               # source's time) get the image's fixed file time, so Python uses
                               # them instead of compiling every module again in every run
                               # (default true since fingerprint epoch 2; see "Python bytecode")

data:                          # the read-write disk, mounted on /data; the fault target
  size_mib: 512                # default 512
  mount: rw                    # ext4 mount options
  dirs: [db, logs]             # created under /data on every mount

env:                           # exported to every command (services, workload, invariants)
  MYAPP_HOME: /opt/myapp

shell: |                       # shell helpers, sourced before every command
  SQL() { mysql -h127.0.0.1 -uroot -N -B "$@"; }

params:                        # build parameters: {{name}} in any string value below is replaced
  version: "3.51.2"            #   by the default here or by `hydo-build --set version=3.51.3`.
                               #   One manifest then builds several versions of a project (a
                               #   buggy and a fixed release). Values are strings; a {{name}}
                               #   that is not declared, or a --set of an undeclared name, is an
                               #   error. The values are recorded in the image as /etc/hydo/params.
                               #   hydo explore reads guest:, faults: and the checks' claims:
                               #   with them; a claim whose {{name}} is empty is left out, so
                               #   `after_ack: "{{afterack}}"` with afterack= claims nothing.
                               #   `hydo build --set` with values other than these writes its
                               #   image into params-<name>-<value>/ of the output folder
                               #   (Milestone 461); `hydo run --set` and `hydo explore --set` take it.

configs:                       # settings that `hydo explore --configs` explores (Milestone 299; see
  version:                     #   "Settings to explore"): a parameter of params:, the values to
    values: ["3.51.3"]         #   try (the default comes first), and optionally service:, doc:
                               #   and tradeoff: (value: what the documentation says it weakens)

services:                      # may be empty ([] or left out): a project that is only a
  - name: db                   #   workload program (e.g. a library under test). Started in this
                               #   order, moved only as far as depends_on requires.
    # name: required, [a-z][a-z0-9_]* -- it is also the name fault tokens use (K=db@...)
    aliases: [my-db]                      # optional: more names of the service in the default
                                          #   /etc/hosts, such as its Compose name; see "Service names"
    hostname: my-db                       # optional (network: bridge): the service's own host name
                                          #   (default: its name); see "Each service's own host name"
    cmd: /bin/mydb --data /data/db        # required. runs in the foreground; its output
                                          #   goes to $HYDO_LOG (/tmp/hydo/<name>.log)
    setup: '[ -d /data/db/x ] || /bin/mydb --init'   # run before EVERY start (incl. restarts
                                          #   after a kill and crash recovery); make it idempotent
    ready: /bin/mydb-cli ping             # required. exit 0 = ready; polled once per second
                                          #   (tcp:<port>: a connect check, see "Readiness by a
                                          #   connect")
    ready_timeout: 120                    # seconds (default 120)
    ready_while_output: 600               # seconds that the check may go on past ready_timeout
                                          #   while the service's output still grows (a first
                                          #   start's migrations), a minute at a time (default
                                          #   0; Milestone 437; the hydo-control engines only)
    port: 5432                            # the port network faults (N=, O=) act on
    addr: 127.0.0.11                      # the service's own loopback address: enables link
                                          #   faults between services (see "Link faults"); with
                                          #   network: bridge its address on the bridge, 10.89.x.y
                                          #   (see "Service networks")
    depends_on: [cache]                   # start after these
    recovery: true                        # false: not started for the power-cut recovery check
    restart: on-failure                   # what happens when its process ends by itself while the
                                          #   test runs: no (default: down until the heal), always,
                                          #   unless-stopped, on-failure[:max] (Docker Compose's
                                          #   words, see "Restart policies")
    restart_may_fail: false               # true: its restart after the faults may fail (no
                                          #   retry then; see "A restart after the faults that
                                          #   may fail")
    start_after: ready                    # ready (default): start once every service before it
                                          #   is ready; started: once each was started (see
                                          #   "Starting services together")
    logs: [/data/db/log/*.log]            # its own log files besides its output (absolute paths,
                                          #   shell patterns allowed): the diagnosis and `hydo
                                          #   inspect logs` show their last lines too
    job: false                            # true: a one-shot job that its dependents run in their
                                          #   setup:; never a fault target (see "One-shot jobs")
    version: "1.0"                        # with versions:: the name of the version cmd: runs
    versions: [{name: "2.0", cmd: ...}]   # other versions U= can switch it to (see "Versions of
                                          #   a service and upgrades")
    compare: redis-cli --scan             # prints the state it stored, for hydo compare-versions
                                          #   (see "State for comparisons")
    ulimits: {nofile: 262144}             # resource limits its process starts with, as Compose's
                                          #   ulimits: (see "Resource limits")
    sysctls: {net.core.somaxconn: 4096}   # kernel settings written before the services start, as
                                          #   Compose's sysctls: (see "Kernel settings")

  - name: cache                # a service whose files come from a Docker/OCI image (see below)
    image: images/redis.tar    # a `docker save` tar or an OCI layout directory, relative to
                               #   hydo.yaml; or {x86_64: <path>, arm64: <path>}
    image_ref: redis:7.2.4     # which image in the file: a tag or sha256:<digest> (needed only
                               #   when the file holds more than one)
    cmd: redis-server --appendonly yes   # optional: replaces the image's CMD (string = shell
                               #   words, list = argv); the ENTRYPOINT stays
    entrypoint: [/bin/sh, -c]  # optional: replaces ENTRYPOINT (and, as in Docker, drops CMD)
    env: {TZ: UTC}             # optional: added to / overriding the image's Env
    workdir: /data             # optional: default the image's WorkingDir
    user: "999:999"            # optional: default the image's User ("" = root)
    writable: true             # optional: a container's writable root, a layer on the data disk
                               #   (default false: read-only; "A writable root for image services");
                               #   overlay: only the changes, on the data disk
    drop: [/usr/include]       # optional: paths of the image left out of the root ("Paths left out
                               #   of an image")
    own_parent: true           # optional: the program starts under a parent of its own, as in a
                               #   container (default true from fingerprint epoch 8; see "The
                               #   parent of an image service's program")
    pid_namespace: true        # optional: the program is process 1 of a PID namespace of its own,
                               #   as in a container (s6-overlay's /init needs it; see "Process 1
                               #   of its own PID namespace")
    ready: hydo-oci cache redis-cli ping | grep -q PONG

provision: /bin/myapp-admin create-schema   # once, after all services are ready, before S1

workload:                      # required
  kind: system                 # system (default) or test: a test program run once (M205;
                               #   `hydo guide flaky-tests`): steps may be 1, no fault kind is
                               #   drawn unless faults: lists it, a failure is class test-failed
  steps: 30                    # required, 1..1000. Faults are placed at step numbers.
  run: /bin/loadgen $HYDO_FROM $HYDO_TO     # required. runs steps [HYDO_FROM, HYDO_TO);
                               #   called several times per run (once per fault-free range)
  retry: /bin/loadgen --retry-unacked       # after faults heal (no power cut), optional
  timeout: 300                 # seconds per run/retry call; then it is killed (default 300).
                               #   A client without its own deadline hangs on a paused service.
  process: loadgen             # pattern (pgrep -f) telling whether a request is in flight
                               #   (used by mid-request pauses); default: run's first word

knobs:                         # durability settings the explorer may relax
  - token: M                   # one capital letter, not K N C P T O Q X (built-in schedule tokens)
    name: MySQL innodb_flush_log_at_trx_commit
    default: "1"               # required. the value the image starts with (the safe one)
    set: SQL -e "SET GLOBAL innodb_flush_log_at_trx_commit=$HYDO_VALUE"   # required
    values: ["0", "1", "2"]    # documentation for generators
    safe: "1"

invariants:                    # required, at least one
  - id: orders.exactly_once    # required. [A-Za-z0-9_.-]
    msg: every acknowledged order is stored exactly once
    type: always               # always (default) | always_or_unreachable | eventually
    cmd: /bin/check-orders $HYDO_ACKED      # required. exit 0 = holds, 1 = violated,
                               #   2 = could not be evaluated now (e.g. the db is down)
    every: 2                   # also check every 2 s of guest time during the workload
    final: true                # check at the end (default: true unless every: is given)
  - id: orders.drained         # bounded liveness (see "Liveness" below)
    type: eventually
    cmd: /bin/count-pending | grep -qx 0      # exit 0 = satisfied now, anything else = not yet
    after: heal                # anchor: heal (default) | start | commands (after the
                               #   eventually commands of the test composer)
    within: 10                 # required: deadline in whole seconds of guest time (1..3600)
    poll: 1                    # seconds between checks (default 1); no every:/final: here

checks:                        # ready-made checkers for recorded histories (see "History
  - id: kv.linearizable        #   checks" below; hydo/HISTORIES.md). With checks:, invariants:
    type: linearizable         #   may be empty. linearizable | list-append
    history: kv                # required: the history the workload records (hydo_hist kv ...)
    model: register            # linearizable: register (default) | cas
    initial: nil               # linearizable: nil (default: keys start absent) | any
    final: /bin/read-all-keys  # optional: at the end (same boot / recovery boot), read the state
                               #   back into the history; exit != 0 = history incomplete (ERROR)
  - id: log.append
    type: list-append
    history: log
    consistency: strict-serializable   # list-append: the level the system claims (HISTORIES.md)

faults: [kill, pause, network, oneway, cut, clock, disk]   # which kinds make sense here (also
                               # freeze, protocol, corrupt, powerloss, term; see their sections);
                               # network/oneway also pull iproute2 into the image. An item may
                               # be a {{param}}: its value is a list of kinds split at commas and
                               # blanks, one, several or none. `hydo explore --without KIND`
                               # leaves kinds out of one exploration (Milestone 400).

errors: true                   # error logs as findings (see "Error logs as findings" below): scan
                               #   every service's log; or a mapping: level: error|warning,
                               #   max: 40 (kinds printed per boot), services: [names]

clock_points: ["@:10", "@month+10m"]   # times a clock fault may step the clock to (UTC; see
                               #   "Clock steps to a time"): hydo explore draws T=<at>:<point>
                               #   among its fixed steps

steer:                         # numbers in the console that say how close a run came to failing,
  - id: queue_len              #   for hydo explore --steer queue_len (see "Values that steer the
    match: 'length: (\d+)'     #   explorer" below); the first capture group is the number
    goal: min                  # min (default): smaller is closer to failing | max

perf:                          # a performance test (see "Performance tests (`perf:`)" below):
  steps: true                  #   each step its own workload call and measure (default true)
  threshold: 0.5               #   hydo perf compare: a smaller change in percent is no change

contracts:                     # function contracts: `// hydo:` comments in a program's sources
  - program: /bin/ledger       #   (see "Function contracts" below); a dst of root.files
    sources: [rust/src]        #   folders (or files) of its sources, relative to the manifest
# and per service, under services[]:
#   errors:
#     format: auto             # auto (default: ERROR/FATAL/level=error/panic: ...) | redis | none
#     files: [/tmp/mysqld.err] # more log files the service writes (absolute paths)
#     match: 'regex'           # also an error line (POSIX ERE); ignore: 'regex' never is
#     normalize: ['req-[a-z0-9]+']   # more parts to blank out of the template
#     off: true                # not this service
```

`buggify: true` (top level, optional) says the project's programs carry BUGGIFY fault points
from an assertion SDK (Go `hydoassert.Buggify`, Rust `hydo_assert::hydo_buggify!`, JavaScript `buggify`; see
`hydo/ASSERTIONS.md`). The init then turns the schedule token `B=<seed-hex>[,<enable-pm>[,<fire-pm>]]`
(drawn by `hydo explore --buggify`, which keeps `B=` for such a manifest and drops it for others)
into `/tmp/hydo-buggify`, the file the SDKs read at a
program's first fault-point evaluation; without `B=` the file is absent and every point stays
off. The token `B` is then reserved (no knob may use it). Opt-in: the host controller writes the
file only for a manifest that sets it.

### Services from a Docker/OCI image

A service with `image:` takes its files from an image instead of `root.nix`/`root.files`.
hydo-build never pulls: the image is a file on the build machine. Make one with any of

```sh
docker save -o redis.tar redis:7.2.4                       # Docker (classic or >= 25 format)
hydo-fetch-image docker.io/library/redis sha256:<linux/amd64 manifest digest> redis:7.2.4 redis.tar
                                                           # comes with hydo, a docker-save style tar
skopeo copy docker://docker.io/library/redis@sha256:<manifest digest> \
       docker-archive:redis.tar:redis:7.2.4                # skopeo, a docker-save style tar
skopeo copy docker://docker.io/library/redis@sha256:<digest> oci:redis-oci:redis:7.2.4
                                                           # skopeo, an OCI layout directory
```

(gzip-compressed tars and OCI layouts holding a multi-platform index work too; the build picks
the `linux/<arch>` manifest. Layers may be plain, gzip-compressed or, since Milestone 413,
zstd-compressed.) Pin by digest: `skopeo copy ...@sha256:...`,
and/or `image_ref: sha256:<manifest digest>` (OCI layout) or `sha256:<image id>` (docker save).
Every blob is checked against its digest and every layer against the config's `diff_ids`.
`examples/redis-oci/fetch-image.sh` is a complete example.

What the build does:

- **A root per service, not a merged root.** The layers are applied in order (whiteouts
  `.wh.<name>` and opaque directories `.wh..wh..opq` honoured) into `/oci/<service>` on the
  read-only root (or, with `writable: true`, into the service's writable layer: below), and the
  service runs chrooted there, as in Docker. Images with different C
  libraries can coexist, and busybox, `/sbin/init` and the rest of the hydo root are untouched.
- `/proc`, `/sys`, `/dev` and `/data` of the guest are bind-mounted into that root.
  `/data` is the data disk (the fault target): point the program's data directory there (it
  is the image's `WorkingDir` in many official images). `/etc/hosts` in the image is replaced
  by `127.0.0.1 localhost` (Docker also writes it at run time).
- **Each image service has a `/tmp` of its own**, as a container has (from the fingerprint epoch
  5, Milestone 331). It is the guest's folder `/tmp/oci/<service>`: a file the service writes to
  its `/tmp/x` is `/tmp/oci/<service>/x` for the workload, the checks and `logs:`. The guest's
  `/tmp/hydo` is bound at the service's `/tmp/hydo`, so `$HYDO_ACKED`, `$HYDO_LOG` and the other
  run files are the same files inside. The guest's own `/tmp`, which every service shares, is
  at `/.hydo/tmp`, and `$HYDO_BUGGIFY_FILE` points at its `hydo-buggify` unless the service's
  `env:` sets it. Two services of one image then never meet each other's lock files or sockets
  in `/tmp`: TiKV locks a file named after its listen address there. An image built before
  epoch 5 binds the guest's `/tmp` itself, so every image service shares it.
- **Defaults from the image config, overridable in the manifest:** `ENTRYPOINT` + `CMD`
  (Docker semantics: `cmd:` replaces `CMD`; `entrypoint:` replaces `ENTRYPOINT` and drops
  `CMD`), `Env` (`env:` adds or overrides by name; `HOME` is the user's home from the image's
  `/etc/passwd`; `PATH` defaults to Docker's), `WorkingDir` (`workdir:`), `User` (`user:`,
  name or uid[:gid], switched with busybox `chpst`). A uid without a group that the image's
  `/etc/passwd` does not name runs with the group 0, as Docker runs it (Bitnami's images run as
  1001), in an image built at the fingerprint epoch 8 or later (Milestone 447, tentative number).
  Before epoch 8 such a user got the group of its own number. The manifest's top-level `env:` and
  `shell:` are NOT exported into the image (they belong to the hydo side); the `HYDO_*`
  variables are. `hydo build --check` names the keys of the top-level `env:` that an image
  service lacks (Milestone 424).
- **`/dev/shm`:** Docker gives every container a tmpfs of 64 MiB on `/dev/shm`. An image service
  gets one when its `mounts:` has it (`- {tmpfs: true, dst: /dev/shm, size: 64m}`; `hydo compose`
  writes it). Without it, the service sees the guest's `/dev/shm`, which its user may not write:
  Celery's pool stopped with `PermissionError`. `hydo build --check` names the image services
  without one. In an image built at the fingerprint epoch 8 or later (Milestone 447, tentative
  number), the launcher mounts Docker's tmpfs for every image service without its own, and the
  check has nothing to name (Milestone 424). An image built before keeps its launcher.
- **Warnings before the build (Milestone 424):** `hydo build --check` also names a folder that an
  image declares as a volume, or that its build makes writable for every user (`chmod 1777
  /etc/postgresql` in Immich's database image), when no mount of the service covers it: the root
  is read-only, so the service fails at its first write there. It names a PostgreSQL service whose
  `storage:` has fewer MiB than `max_wal_size` (from the command, else PostgreSQL's 1 GiB).
- **Running commands inside the image:** `hydo-oci <service> <command> [args]` runs a command
  in the service's root with its working directory, as root. Use it in `ready:`, the
  workload, knobs and invariants (`hydo-oci cache redis-cli GET k`).
- **What a process inside the image gets from hydo.** The service's program and every
  `hydo-oci` command start with an empty environment, then get these variables:
  - The image's own `Env`, then the service's `env_file:` and `env:`, and a `PATH` when none of
    them sets one.
  - `HOME`, from the image's user, unless the image or the service sets it.
  - The run's variables, passed from the command that calls `hydo-oci`: `HYDO_ACKED`,
    `HYDO_OUTCOMES`, `HYDO_FAILED`, `HYDO_STEPS`, `HYDO_LOG`, `HYDO_SVC`, `HYDO_FROM`, `HYDO_TO`
    and `HYDO_VALUE`.
  - `HYDO_BUGGIFY_FILE`, in an image built at the fingerprint epoch 5 or later.

  The guest's `/tmp/hydo`, where those files are, is the same folder at `/tmp/hydo` inside the
  image, and `/data` is bound too. So a program inside the image reads and appends to
  `$HYDO_OUTCOMES` and `$HYDO_ACKED` itself: `hydo-oci app /app/check` is enough, and the
  file needs no pipe through standard input. Other variables of a command, such as
  `HYDO_CMD_ID`, `HYDO_SEED` or `HYDO_FAULTS`, do not reach the image. Pass them on the command
  line with hydo's busybox, which every image root has:
  `hydo-oci app /.hydo/busybox env HYDO_CMD_ID="$HYDO_CMD_ID" /app/op`. A static busybox is put at
  `/.hydo/busybox` in each image root for `env -i`, `cd` and the user switch, so images without
  a shell (distroless) work. The program is `/bin/hydo-oci`. A shell command finds it by name.
  `guest.path: true` gives every command that hydo starts
  `PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin`, so a program that such a
  command starts (Go's `exec.Command("hydo-oci", ...)`) finds it too. The variable is in guest
  RAM, so the key moves the image's fingerprints. It is on by default for an image built at the
  fingerprint epoch 6 or later (Milestone 353), and `guest.path: false` turns it off. An image
  built before epoch 6 gives the commands no `PATH` unless its manifest says `true`
  (Milestone 348).
- A killed, paused or frozen image service is the same process tree as any other service (the
  launcher `exec`s down to the program, or to its own parent with `own_parent:`), so every fault
  applies unchanged.

### The parent of an image service's program (`services[].own_parent`)

In a container, the program's parent is the container's process 1, which runs as the program's
user. Some programs send their parent a signal when they are ready: gunicorn's `when_ready` hook
in authentik sends SIGUSR1, and authentik's worker sends SIGUSR2. Without the key, the parent of
an image service's program is hydo's agent, which runs as root. A program that runs as another
user may not signal it: gunicorn then stops with `PermissionError: [Errno 1] Operation not
permitted`.

With `own_parent: true` the launcher starts the program under a parent process of its own. The
parent is busybox's `hush`, as the service's user, with the program's command line as its
arguments (Milestone 428). It works as a container's process 1:

- It ignores SIGHUP, SIGUSR1, SIGUSR2, SIGALRM, SIGPIPE, SIGWINCH, SIGTSTP, SIGTTIN and SIGTTOU.
- It passes SIGTERM, SIGINT, and SIGQUIT on to the program. A graceful stop (`K=...:term`) signals
  the service's main process alone, as `docker stop` does.
- It ends when the program ends, with the program's exit status, or by the same signal.

The parent is one more process in the guest, and the launcher is in the image, so the key moves
the image's fingerprints. It is on by default for an image built at the fingerprint epoch 8 or
later, and `own_parent: false` turns it off. An image built before epoch 8 starts the program as
before unless its manifest says `true`. The key is for image services only. A service of the
guest's own root starts as its `cmd:` says, and a shell there can stay the program's parent.

### Process 1 of its own PID namespace (`services[].pid_namespace`)

Docker starts every container in a PID namespace of its own, where the container's program is
process 1. hydo starts an image service's program as one more process of the guest. Some
programs refuse that. s6-overlay's `/init`, the supervisor in Karakeep's image and in every image
of linuxserver.io, stops at once with `s6-overlay-suexec: fatal: can only run as pid 1`. No
variable of s6-overlay turns that check off.

With `pid_namespace: true` the launcher starts the service as Docker does (Milestone 443,
tentative number):

- It runs `unshare -m -p` before the `chroot`. A parent process like the one of `own_parent:`
  stays in the guest's PID namespace, as root. Its first child is process 1 of the new
  namespace. That child mounts a `/proc` of the new namespace and then becomes the program,
  as the service's user.
- The new `/proc` is in a mount namespace of the service. The guest, the other services and
  `hydo-oci` keep the guest's `/proc`. The service still sees every later mount of the guest.
- The parent is the process that hydo's faults signal. A kill, a pause and a power cut reach the
  program and every process of the namespace, as before. A graceful stop (`K=...:term`) sends
  SIGTERM to the parent, which passes it on to process 1.
- As in a container, process 1 gets only the signals that it handles: a program without a
  handler for SIGTERM ends by the SIGKILL after the grace period. When process 1 ends, the
  kernel ends every other process of the namespace, so a daemon that the program started ends
  with it.

The key is for image services. The guest kernel must have PID namespaces: the image then boots
the Mac and KVM kernels for containers, and hvx's kernel has them. The parent brings its own
parent process, so `own_parent: false` cannot go with it. `hydo compose` writes the key for an
image whose entrypoint is `/init`, or whose own entrypoint runs with an `S6_` variable in its
`Env`. `hydo build --check` warns about such an image service without the key.

A start script that starts its daemons with `service <name> start`, `systemctl start`,
`invoke-rc.d` or an init script (`/etc/init.d/<name> start`, `apache2ctl start`) needs the key
too (Milestone 558, tentative number). In an image that has `/run/systemd/system` these hand
over to `systemctl`. Outside a PID namespace of its own, `systemctl` sees process 1 with another
root than the service's, prints `Running in chroot, ignoring command 'start'`, ends with status
0, and starts nothing. QloApps' image started MySQL and Apache so, and its port never opened.

- `hydo compose` writes the key when the start that Docker runs (the Compose file's or the
  image's entrypoint and command) has such a command itself, for example `sh -c "service apache2
  start && tail -f /dev/null"`.
- `hydo build --check` reads the image's entrypoint script and the scripts that it starts, and
  warns with the script and its line: ``its entrypoint script
  /usr/local/bin/qloapps_entrypoint.sh starts its daemons through systemctl (line 15: `service
  mysql start`)``.
- `hydo onboard --auto` adds the key for that warning, and for a service whose log of the run
  without faults has the `Running in chroot` line.
- The diagnosis of a run quotes that line, and the `Invoking 'systemctl start ...'` line before
  it, and names the key.

### Resource limits (`services[].ulimits`)

`ulimits:` gives the service's process the resource limits that Compose's `ulimits:` gives a
container (Milestone 428). ClickHouse's compose file in Plausible asks for 262,144 open files:

```yaml
    ulimits:
      nofile: 262144                       # the soft and the hard limit
      memlock: {soft: 1048576, hard: -1}   # each limit on its own; -1 is no limit
```

The limits are `as`, `core`, `cpu`, `data`, `fsize`, `locks`, `memlock`, `msgqueue`, `nice`,
`nofile`, `nproc`, `rss`, `rtprio`, `sigpending` and `stack`. The values are those of
`setrlimit`, as Docker passes them: sizes are in bytes. The host controller sets them with
busybox's `ulimit` before the service's process starts. Every process that the service starts
inherits them. A limit that cannot be set stops the start with exit status 125, as a container
does not start without its limits. `hydo compose` writes the key from a Compose file's
`ulimits:`, and leaves out a limit that hydo does not set (`rttime`) with a warning. A service
without the key starts as before, so no recorded value moves.

- **Reproducible:** owners, groups and modes (including setuid) come from the layer tars and
  are written into the ext4 root with the pinned `debugfs` (x86_64) or into the cpio headers
  (arm64); timestamps are normalised like every other file (fixed mtime, zeroed
  ctime/atime/crtime). Two builds from the same image file are byte-identical; the files
  under `/oci/<service>` depend only on the image's content (`image.json` also records where it
  came from). A FIFO in a layer (one that `mkfifo` made in the image's build) is a FIFO in
  the root, with its owner and mode (Milestone 316; before, it was skipped). Device nodes and
  extended attributes (file capabilities) in layers are skipped; a path containing `"`, `\` or
  a newline is refused.
- **Architecture:** the image config's `architecture` must match the build (`amd64` for the
  default x86_64 build, `arm64` for `--arch arm64`); anything else is refused with an error.
- Inside the image: `/etc/hydo/oci/<service>/run` (the launcher), `exec` (used by `hydo-oci`),
  `image.json` (digests, layers, the image config and the effective command/env/workdir/user).

### Kernel settings (`services[].sysctls`, `guest.container_sysctls`)

Docker writes two kernel settings into the network namespace of every container:

- `net.ipv4.ip_unprivileged_port_start=0`, so that a program that runs as a user that is not root
  may listen on a port below 1024.
- `net.ipv4.ping_group_range=0 2147483647`, so that every user may send ICMP echo requests.

The guest kernel keeps its own values: the port 1024, and no group. LinkAce's image runs Caddy as
`www-data` on port 80, and in the guest Caddy stopped at every start (Milestone 512, tentative
number):

```text
loading initial config: loading new config: http app module: start: listening on :80: listen tcp :80: bind: permission denied
```

With `guest.container_sysctls: true`, the host controller writes Docker's two settings before the
services start. With `network: bridge` it writes them in each service's network namespace, and
with `network: loopback` in the guest's, which the services share. The key is on by default for an
image built at the fingerprint epoch 10 or later, because the writes are commands in the guest.
`guest.container_sysctls: false` turns it off.

`sysctls:` gives a service its own settings, as Compose's `sysctls:` gives a container:

```yaml
    sysctls:
      net.core.somaxconn: 4096       # in the service's own network namespace (network: bridge)
      kernel.shmmax: 68719476736     # in the guest's, which every service shares
```

A setting whose name starts with `net.` belongs to a network namespace. With `network: bridge`
it goes into the service's own, after Docker's two settings, so a service may change them. Every
other setting goes into the guest's, because the services share one kernel. A setting that the
guest kernel lacks is left out, with a line in the run's log. A value that the kernel refuses
ends the boot with an ERROR, as a container does not start without its settings. The settings
are written at the start of every boot, before the first snapshot, so the recovery boot after a
power cut has them too.

`hydo compose` writes `sysctls:` from a Compose file's `sysctls:`, as a mapping or as a list of
`name=value`. It writes `guest.container_sysctls: true` when a service runs as a user that is not
root and listens on a port below 1024, and says so in a comment. `hydo build` warns about such a
service while the key is off.

### The host name variable (`guest.hostname_env`)

Docker gives every container's processes the variable `HOSTNAME`, the container's host name.
Appsmith's supervisord names its log file after `%(ENV_HOSTNAME)s` and stopped without it (open
item 249). With `guest.hostname_env: true`, the launcher and the `hydo-oci` helper of each image
service set `HOSTNAME` to the host name that the service runs under. With
`guest.service_hostnames` that is the service's own host name, else the guest's (`hvm` on the
Mac engine, `(none)` on hvx and KVM). A value of the image's `Env` or the service's `env:` wins,
as under Docker. The key is on by default for an image built at the fingerprint epoch 10 or
later, because the launcher is in the image. `guest.hostname_env: false` turns it off.

### A writable root for image services (`services[].writable`)

Docker gives every container a writable layer over its image, and many programs rely on it: they
write a cache into their home directory, generate files into their own install directory (Medusa
writes `~/.config` and schema snapshots into `node_modules` at start), or keep a pid file next to
their binary. On hydo an image root is read-only, and such a program fails (often with `ENOENT`
or "Read-only file system"). One line gives the service a container's writable root:

```yaml
services:
  - name: medusa
    image: {x86_64: images/medusa-shop-amd64.docker.tar}
    writable: true      # default false: the image root stays read-only, mounts: are the only writes
```

- **Where the layer lives: on the data disk**, at `/data/.hydo/layers/<service>` (the image's whole
  tree, copied there: a full copy rather than the changes only; `writable: overlay` below keeps
  only the changes). The launcher binds it over `/oci/<service>` before the first
  start of every boot (and before any `hydo-oci` call), under a lock; `mounts:` and the binds of
  `/proc`, `/sys`, `/dev`, `/tmp` and `/data` are made on top of it as before. An x86_64 image
  carries the tree on its data partition from the build (nothing is copied in the guest); an
  arm64 image copies its root (in the initramfs) to the data disk at the service's first start,
  syncs it and marks it whole (`<layer>.done`), so a power cut during the copy starts it again.
- **A kill keeps the layer**, as Docker keeps a container's layer across restarts: the restarted
  process finds what it wrote.
- **A power cut keeps the layer as far as it was flushed**, like everything else on the data disk
  (Docker's layer is on the host's disk too): the recovery boot sees the layer as the disk kept
  it. A program that relies on files it wrote into its own root without `fsync` can see them
  missing or torn after a cut, exactly as with its data directory. The data disk's faults (`disk=`
  I/O errors, lying disk, torn writes) and its request order now include reading the program's
  own files.
- **Cost:** the data disk grows by the image's size (hydo-build adds it to `data.size_mib`, rounded
  up, and prints it); x86_64 KVM and hvx map the disk image, so the layer costs disk, not guest
  RAM. The layer is visible to every service under `/data/.hydo/layers/` (a service whose own
  volume is the data disk's root, `{src: /data, ...}`, sees it there too).
- `writable:` is for image services only (refused without `image:`). A service of the hydo root
  (`root.nix`, `root.files`) keeps the read-only root: give it a directory under `/data` or `/tmp`.

#### A writable root that keeps only the changes (`writable: overlay`)

`writable: true` copies the image's whole tree onto the data disk. A large image does not fit:
Zulip's tree of 2,362 MiB, copied beside the tree in the root, is more than hvx's 4 GiB disk.
`writable: overlay` (Milestone 434) gives the service the root that Docker gives a container: the
image's tree stays in the root, read-only, and an overlay file system on top of it keeps the
changes in a layer on the data disk.

```yaml
services:
  - name: zulip
    image: {x86_64: images/zulip-server-13.5-0-amd64.docker.tar}
    writable: overlay
```

- **Where the changes live:** `/data/.hydo/overlay/<service>/upper`, with the overlay's own work
  folder beside it. The launcher mounts the overlay on `/oci/<service>` before the first start of
  every boot, and before any `hydo-oci` call, under a lock. A kill and a power cut keep the
  changes as `writable: true` keeps its layer.
- **Cost:** the data disk gets 256 MiB for each such service besides `data.size_mib`. That is room
  for what a program writes into its root, such as configuration, logs and caches. Its data
  belongs in a volume (`mounts:` from `/data`).
- **The overlay's options are fixed,** so that every engine behaves the same: no index, no inode
  numbers across layers, no redirected folders, and no copy of the metadata alone. As under
  Docker with overlayfs' defaults, renaming a folder of the image fails with `EXDEV`, and programs
  copy it instead.
- **The guest kernel:** hvx's kernel has overlayfs as a module, which the image carries and the
  launcher loads. On the Mac and KVM engines the image boots the guest kernels for containers
  (`guest.kernel: containers`), which have it built in, without that key.
- Such a service has a tree of its own: `root.share_images` does not share it.

### Paths left out of an image (`services[].drop`)

An image often carries its build's tools and caches, which the program never runs: compilers, C
headers, a package manager's downloads. `drop:` leaves paths out of the service's tree, as a later
layer that deletes them would (Milestone 434), so that the root fits the disk without a derived
image.

```yaml
services:
  - name: zulip
    image: {x86_64: images/zulip-server-13.5-0-amd64.docker.tar}
    drop: [/root/.cache, /usr/include, /usr/lib/gcc]
```

- Each entry is an absolute path in the image. The path and everything under it are left out. A
  path that the image does not have is no error.
- `hydo build --check` counts the tree without these paths.
- Two services of one image share a tree with `root.share_images` only when their `drop:` lists
  are the same.

### Python bytecode (`root.fix_pyc`)

hydo-build gives every file of an image one fixed modification time, so that two builds give the
same bytes. Python's bytecode caches (`__pycache__/<module>.cpython-<version>.pyc`) usually record
their source file's time and size, and Python compiles the source again when either differs. In
an image every such cache therefore looks stale: Python compiles each imported module again in
every run, which costs guest time, writes the cache again where the directory is writable, and
can print a warning. A test suite that turns warnings into errors then fails (Milestone 202
found it with flask's tests).

`root.fix_pyc` (Milestone 202) rewrites the header of every such cache in the image whose source
is in the image: the recorded time becomes the image's fixed file time and the recorded size the
source's size, so Python takes the cache as it is. It reaches the read-only root, the files of
image services, and the writable layers of `writable: true` services. Hash-based caches (PEP 552)
and caches without their source are left alone. It is on by default since fingerprint epoch 2
(Milestone 204); `root.fix_pyc: false` builds the image with the caches as they are, as hydo did
before. An image built before keeps the bytes it was built with.

### Restart policies (`services[].restart`)

What hydo does when a service's process ends by itself (it crashes or exits; not a hydo fault)
while a test runs, named and meant as Docker Compose's `restart:` (Milestone 134). The default
keeps the behaviour hydo always had.

| `restart:` | the service's process ends by itself |
|---|---|
| `no` (the default; a bare `no` reads as `false` in YAML, which means the same) | it stays down until the heal: the restart passes at the end of fault injection and after the disk faults are off start every dead service again (the heal's restart pass); a service that dies after them stays down, as under Compose without `restart:` |
| `always` | it is started again, whatever its exit status |
| `unless-stopped` | the same as `always` (in a test run nobody stops a service by hand) |
| `on-failure` | it is started again when its exit status is not 0 (killed by a signal counts as a failure) |
| `on-failure:<max>` | the same, at most `<max>` times in one boot (`on-failure:0`: no limit, as Docker) |

- **When.** From the service's start (Milestone 204): while hydo starts the services, at the
  boot and in the recovery boot after a power cut, a service whose process ends during its
  `ready:` check is started again as the policy says, so a service that crashes because a
  dependency is not ready yet comes up as under Docker Compose. Those restarts share the check's
  `ready_timeout`. Then from the start of the workload (a run from S1, solo mode) and, in the
  recovery boot, once the services are up, until the verdict. Not while the image is being
  provisioned after the services are up (a service that dies then fails the start-up), and not
  after a power cut (nothing is started while the machine is off). A service that does not end
  during its start sees the same commands as before Milestone 204.
- **Delay.** Docker's: 100 ms of guest time before the first restart, doubled after each restart
  up to 60 s, and 100 ms again after a process that ran 10 s or more.
- **Determinism.** The host controller sees the exit at a numbered stop, waits the delay with a
  `sleep` in the guest and then starts the service as every start does (`setup:`, `cmd:`, the
  `ready:` check). A restart therefore sits at a defined stop of the run and is in the control
  transcript; the same schedule restarts at the same point every time.
- **hydo's own faults keep their meaning.** A service killed by `K=` comes back before step
  `at+down`, one killed by `X=` at the heal, whatever its policy; pauses, freezes and the power
  cut's SIGSTOP end no process. The heal's restart passes still start every service that is down.
- **Restarts after a fault (Milestone 413).** The policy is also in force while hydo starts a
  service again after a fault. In the heal's restart pass, a process that ends during its
  `ready:` check is started again within the check's `ready_timeout`, as at the boot. Before a
  step, after `K=`, `L=` or `G=`, such a process is left to the policy: hydo starts it again
  after Docker's delays (see "Delay") while the steps go on. So n8n, restarted while PostgreSQL
  is still down, exits and comes back once PostgreSQL's own restart is made. Without a policy,
  such a restart fails as before: `HYDO-ORACLE: ERROR <service> restart failed`.
- **Restarts during fault windows (Milestone 529, tentative number).** While a service that it
  needs is paused, down or cut off by the schedule, a policy's restart starts the process at
  once and its readiness check waits until the window ends ("A restart by the service's own
  restart policy").
- **The host controller follows it** (every image since M136; the shell-init images before it
  did not). `hydo compose` writes the Compose file's `restart:` (or `deploy.restart_policy`)
  here.

### A restart after the faults that may fail (`services[].restart_may_fail`)

Without a power cut, the faults are healed at the end of the workload and every service that is
down is started again before `workload.retry` (the heal's restart pass). A service that does not
come back then (its command exits, or its `ready:` check does not pass within `ready_timeout`)
ends the run at once: `HYDO-ORACLE: ERROR restart after the faults (<service>)`.

`restart_may_fail: true` (Milestone 136; default false) says that such a failed restart is a
possible outcome of the faults, not a broken test. Then, when that service does not come back:

1. the run goes on (a line says so: `hydo-ob: <service> did not come back after the faults
   (restart_may_fail): ...`);
2. `workload.retry` is not run (requests that were not acknowledged stay not acknowledged, which
   is no guarantee broken);
3. the workload ends normally, so a schedule with `cf=` (a power cut at the k-th disk flush) goes
   on to its recovery boot, whose invariants give the verdict;
4. without `cf=` the verdict is `HYDO-ORACLE: ERROR restart after the faults (<service>)`, as
   without the key, and the final invariants do not run.

The key was made for runs with `cf=`. Until Milestone 261 such a run went on with a dead disk
until the workload's end, and a service whose sessions hung on the disk could not come back.
Since Milestone 261 the run ends with the power cut as soon as the disk loses power (`hydo guide
faults`), so a dead disk no longer comes before the heal.

A `K=` kill whose restart point is the workload's end (for example `K=front@29+1` with 30 steps)
restarts the service after the last step, which is a restart after the faults too: with the key a
failed restart there leaves the service to the heal's restart pass instead of ending the run with
`ERROR <service> restart failed`. A service that does come back behaves exactly as without the key. Example: the bug benchmark's
order service (`hydo/bench/manifest/hydo.yaml`), which replaced a wrapper script (Milestone 135)
with this key.

### Starting services together (`services[].start_after`)

hydo starts the services one at a time, in their start order (`depends_on`), and by default starts
the next service only when the one before it passed its `ready:` check. A cluster whose
readiness check needs its peers then never starts: the first node's check waits for nodes that
are started only after it is ready. For example, a YugabyteDB tablet server answers SQL only
when a second tablet server runs, and a Raft member reports itself healthy only once it has a
quorum.

`start_after: started` (Milestone 202; default `ready`) on a service says that it starts once
every service before it was started, without waiting for their readiness checks. A run of such
services (the service before the first one, and each one with the key) is started first; their
readiness checks then run in the start order, before the next service without the key starts,
and in any case before provisioning and the workload. So every service is still ready before
the window under test, and a check that fails ends the run with `ERROR service start
(<service>)` as before:

```yaml
services:
  - {name: node1, cmd: /bin/node --id 1, ready: /bin/node-ready 1}
  - {name: node2, cmd: /bin/node --id 2, ready: /bin/node-ready 2, start_after: started}
  - {name: node3, cmd: /bin/node --id 3, ready: /bin/node-ready 3, start_after: started}
  - {name: app, cmd: /bin/app, ready: /bin/app-ping, depends_on: [node1]}   # waits for all three
```

The recovery boot after a power cut starts the services the same way. The heal's restart pass
(after the faults) restarts dead services one at a time, each with its readiness check, and so
does the end of a `K=` that killed several services. A group with `restart: together` starts
its killed members at once (see "Groups of services and partitions"). Without the key, a member
may not come back alone while other members of its group are down. hydo then stops it and starts
the members that are down together (Milestone 420). `hydo
compose` writes `start_after: started` as Compose means `depends_on`: for its short form (a list
of names, which Compose reads as `condition: service_started`) and for its long form with
`condition: service_started` for every dependency (Milestone 204; before it the short form kept
the readiness wait). A service with `condition: service_healthy` keeps the readiness wait.

From the fingerprint epoch 12 (Milestone 556, tentative number) the services of such a run start
in turn. Each starts 2 s after the one before it, as Docker starts containers in turn. Started at one
instant, three Dkron servers each joined the others before it listened for their joins, and none
bootstrapped the cluster. From that epoch `hydo compose` also writes `start_after: started` for
the nodes of one cluster that are next to each other in the start order. Such nodes are services
of one image without `depends_on` whose environment or command names another of them as a host
(`--retry-join=s2:8946`). Docker starts them without waiting for each other, and a node may
answer only after its peers have joined. Dkron's HTTP API opens once its three servers form their
cluster.

`hydo compose` prints how each service starts and why. A service's restart policy is in
force while it starts (see "Restart policies"). So a service that crashes because the service it
depends on is not ready yet is started again, as under Docker. Without the key every service
starts and is checked in turn, command for command as before.

### One-shot jobs (`services[].job`)

A one-shot job, such as a database migration, runs once and ends; other services wait for it.
hydo runs such a job's command in the `setup:` of each service that waits for it, once per boot,
and keeps the job's own service as a process that only idles, so that `hydo-oci <job>` can still
run its image. `job: true` says that the service is such a job: `hydo explore` never draws a
kill, pause, network fault, link, freeze or storage fault on it, because a fault on an idle
process tests nothing. A hand schedule can still name it.

```yaml
  - name: migrate
    image: images/api.tar
    entrypoint: [/.hydo/busybox, sleep, "2147483647"]
    job: true
  - name: api
    depends_on: [migrate, db]
    setup: "[ -f /tmp/hydo/job.migrate.done ] || { hydo-oci migrate ./scripts/migrate.sh && : > /tmp/hydo/job.migrate.done; }"
```

`hydo compose` writes `job: true` for every service that another one waits for with Docker
Compose's `condition: service_completed_successfully` (Milestone 225), and for a one-shot
container that no service waits for (Milestone 435, the table of "From Docker Compose"). Before that, the explorer
drew faults on the idle service: in 6 of 20 schedules of the Lago example. Without the key a
service is a fault target as before.

### Readiness by a connect (`ready: tcp:<port>`)

Many storage systems speak no HTTP on their service port, and their own client may not be in
the image. `ready: tcp:<port>` makes the readiness check a connection to that port: the service
is ready when the connection succeeds. The address is the service's `addr:`, or 127.0.0.1
without one; `tcp:<host>:<port>` names another address or a name from `/etc/hosts`.

```yaml
  - name: node1
    cmd: /bin/node --bind 10.89.0.11:7000
    addr: 10.89.0.11
    ready: tcp:7000          # runs: nc -z -w 2 10.89.0.11 7000
```

hydo runs it as `nc -z -w 2 <address> <port>` with the guest's busybox, the same check that
`hydo compose` writes for a service without a healthcheck, in the service's network namespace.
`hydo build --check` refuses a port outside 1 to 65535. The key is a format-1 addition
(Milestone 239): every other `ready:` value runs as written, so no existing image changes.

### Values from a file (`services[].env_file`)

A password or a token in `env:` goes into version control with `hydo.yaml`. `env_file:` names a
file of `KEY=VALUE` lines, relative to `hydo.yaml`, instead. `hydo build` reads it and adds its
values to the image service's environment. The image's own `Env` comes first, then the file, then
`env:`, so `env:` wins.

```yaml
  - name: api
    image: images/api-amd64.docker.tar
    env_file: k8s-import/secrets/api.env   # DB_PASSWORD=..., one variable per line
```

The file takes `#` comments, empty lines, an `export ` prefix, and one pair of quotes around a
value. A value cannot span several lines. `hydo build --check` stops when the file is missing.
The values still go into the image, as every `env:` value does. `hydo k8s` writes such a file for
each service whose environment comes from Kubernetes Secrets, in a folder with a `.gitignore` of
`*`. The key is a format-1 addition (Milestone 243): a service without it builds as before.

### Variables every command sees

| variable | meaning |
|---|---|
| `HYDO_FROM`, `HYDO_TO` | the workload step range (`workload.run` only) |
| `HYDO_STEPS` | `workload.steps` |
| `HYDO_ACKED` | file: one line per operation the client saw acknowledged, usually its id. The workload appends; invariants read. A power cut carries each line into the recovery boot as written, also a line of several words such as `post 1 0`. Before Milestone 521 each word became a line of its own. |
| `HYDO_OUTCOMES` | file: `<id> ack|failed|unknown` per attempt (the last line per id wins) |
| `HYDO_FAILED` | file: ids whose last outcome was `failed` (computed before the check) |
| `HYDO_FAULTS` | file: one line per fault of the run so far (`guest.faults_file: true` only; see "The run's faults") |
| `HYDO_LOG` | the service's log file (`setup`/`cmd`/`ready` only) |
| `HYDO_SVC` | the service's name |
| `HYDO_VALUE` | the knob value (`knobs[].set` only) |

### Invariants

An invariant is a shell command. Exit status 0 means the property holds, 1 means it is
violated, 2 means it could not be evaluated right now. Its last output line (or its own
`HYDO-ORACLE:` line, if it prints one) becomes the details.

- Every evaluation becomes a `HYDO-ASSERT` record (`hydo/ASSERTIONS.md`), once per id and
  outcome, so `hydo_assert_report` and the explorer's property table include them.
- `every:` invariants run while the workload runs. A violation is remembered and fails the
  run at the end.
- `final` invariants run once at the end (same boot, or the recovery boot after a power cut),
  in manifest order. The verdict is `HYDO-ORACLE: VIOLATION [<id>] <details>` for the first
  violated one, `HYDO-ORACLE: ERROR invariant <id> could not be evaluated` if one returned 2,
  else `HYDO-ORACLE: OK invariants=<n> held (<first id>: <details>)`.
- Use `always_or_unreachable` for a check that may legitimately never get to run (a periodic
  query while its service is killed).

### Liveness (`type: eventually`)

A safety invariant says "never X"; a liveness invariant says "X happens". hydo checks the
bounded form: **after an anchor, the check succeeds within `within` seconds of guest time**.
Guest time is deterministic under hvx, so the verdict and the measured time are the same on
every run of a schedule. Anchors:

| `after:` | the deadline counts from |
|---|---|
| `heal` (default) | the end of fault injection: the workload's last step has run. Everything hydo then does to heal -- lift network faults, end pauses, restart killed services, the workload's `retry` -- counts against the deadline. After a power cut: the start of the recovery boot (the services' crash recovery counts). Solo: after the last step. |
| `start` | the start of the workload (after a power cut: the start of the recovery boot) |
| `commands` | the end of the test composer's `eventually` commands. With such a check the `eventually` commands run first, in name order, then the check is polled. So a command can make what the check waits for happen, for example a step of the clock to a billing time. Without `eventually` commands: the end, before the `final` invariants. |

From the anchor hydo polls `cmd` in the background every `poll` seconds (each call bounded
by `within + 1` s). Exit 0 = satisfied; any other status = not yet. At the end (`finish`,
before the `final` invariants) it waits for the result and emits ONE `HYDO-ASSERT` record of
type `eventually` with `details` `{"after","elapsed_s","out","within_s"}`: `ok:true` if the
check succeeded by the deadline, `ok:false` if the deadline passed first. A missed deadline is
a violation: the verdict is `HYDO-ORACLE: VIOLATION [<id>] not satisfied <t>s after heal,
deadline <d>s (last check rc=1: <its last line>)`. Liveness results come before the `final`
invariants, so when both fail the verdict names the liveness one; the OK line's
`invariants=<n>` counts the `final` invariants only.

Deadlines are in seconds, not workload steps: after the heal no steps run, and a step's
duration depends on the faults. A fault that keeps a service unavailable after the workload
ends (for example a timed pause `P=<svc>@<at>~<off>:<dur>` longer than the remaining
workload -- hydo waits for it before restarting anything) makes a `heal` deadline miss
deterministically.

Two things end the wait before the deadline (Milestone 432, tentative number):

- The check says that its failure is decided. A failed try whose output has a line that starts
  with `HYDO-DECIDED` (for example `HYDO-DECIDED: the rows are gone, and nothing writes them
  again`) is the check's last try. The verdict is `VIOLATION [<id>] failed for good <t>s after
  heal, before its deadline <d>s (the check said so; ...)`. Print the line only for a loss that
  no later try can repair. A check that cannot judge now, or that waits for a recovery, prints
  nothing of the kind.
- The check's violation is a known finding. `hydo explore --known-findings FILE` gives each
  `eventually` check whose finding key is in the file 60 s after its anchor (or its deadline,
  when that is shorter). Its first failed try after that ends the wait, and the run is reported
  as the known finding: `not satisfied <t>s after heal, a known finding: not waited for until
  its deadline <d>s`. The explorer says which checks it changed. `hydo run` waits the whole
  deadline, so a replay of such a schedule may take longer and, when the check held late, pass.

The host controller polls `eventually` invariants as monitors (one per invariant) for manifests
that have them (until M136 `hydo-build` spliced `hydo-liveness.sh` into the shell init for
them). Example: `examples/redis/hydo-live.yaml`.

The program under test can still use an assertion SDK (`sdk/`, docs/PUBLISHING.md) for
properties that need to see inside it; both kinds of record mix on the console.

### History checks (`checks:`)

An invariant is a shell command the project writes itself. For the properties every data
system must keep, a check is stronger and needs no checking code: the workload **records** each
operation (invocation before the request, completion after the reply, `ok` / `fail` / `info` for
an unknown outcome) and the host checks the whole history after the run with a ready-made
checker: `linearizable` (a key-value register or compare-and-set object, per key, Porcupine /
Knossos style, with optional store-assigned versions) or `list-append` (Elle style: lost
acknowledged appends, duplicates, incompatible orders, reads going back in time, G0 / G1c /
G-single / G2 cycles at the chosen `consistency:`). The record format, the models and the
verdict rules are in `hydo/HISTORIES.md`.

- The workload, `retry`, `final:` and invariant commands get the recorder in their prelude
  (an executable sources `/etc/hydo/prelude.sh` to get it):
  `hydo_hist <history> <process> <invoke|ok|fail|info> <f> <args>...` (and `hydo_hist_enc` for
  free-form values). Give every concurrent client its own process number. Programs use the
  recorder of their SDK, all writing the same lines: Go `sdk/go/hydohist`, Rust
  `hydo_assert::history`, JavaScript `hydo-assert/history` (`sdk/js/history.js`) and Python
  `hydo_assert.history` (Milestone 96).
- `final:` runs after the workload, `retry` and healing (no cut), or in the recovery boot after a
  power cut, before the invariants: read every key or list back and record the reads, so that a
  write lost in the crash shows up as a read that contradicts an acknowledged write. Its exit
  status is reported (`HYDO-CHECK-FINAL`); non-zero turns a passing check into an ERROR.
- The guest prints one `HYDO-CHECK <spec>` line per check when the workload starts. The checks run
  on the host: the explorer (`hydo explore`, and its shrinker), `hydo run` and
  `hydo check-history` combine the guest's verdict with the checks' (the guest's own invariant
  violations come first) and report each check as a `history-check` finding of the run, with the
  explanation, e.g. the minimal set of operations that cannot be ordered (`result.json`, or the
  run's record in `events.jsonl`; the results format, `hydo/PRODUCT.md`).
- Only manifests with `checks:` get the recorder (and the host controller's history lines);
  every other image builds as before.
- `type: messages` checks a message-passing system (a queue, a log, publish-subscribe). The check
  declares the claims (`claims:`, `acknowledgement:`, `retention_ms:`, `clock_steps:`,
  `measures:`, and `include:` bundles of the project, which `hydo build` resolves); hydo checks
  exactly those and measures the history. Each claim is reported as `<id>.<claim>`. Its `final:`
  is the drain, which writes `drained <channel> <group>`. A messages check without `final:` takes
  the drain of another messages check that has one, which writes its records too (Milestone 374).
  Keys, records and refused combinations: `hydo guide messages`.
- The end of a run: after the heal, hydo runs every check's `final:` in the order of `checks:`,
  then the `eventually` checks and the composer's `eventually_` commands, then the `final` checks
  and the `finally_` commands. A drain therefore runs before any `eventually_` command, and a probe
  whose messages a check judges belongs in the drain.
- Examples: `examples/redis/hydo-hist.yaml` (SET/GET as registers and RPUSH/LRANGE as
  list-append: `R=everysec` + a power cut loses an acknowledged write, both checks see it) and
  `examples/etcd/hydo-hist.yaml` (puts and gets with etcd's mod_revision, read back through every
  member: etcd issue 14685 shows as a version no order explains).
- On arm64 (the Mac backend) the same: the Mac release's `hydo explore`, `hydo run` and
  `hydo repro --regressions` run the host checkers (the hydo-history crate). Examples: `hydo/onboard/examples-mac/redis/hydo-hist.yaml` and
  `examples/python-kv/hydo-mac-hist.yaml` (the Python recorder).

### Fault tokens (what the explorer types at S1)

| token | effect |
|---|---|
| `K=<svc>@<at>+<down>` | SIGKILL the service before step `at`; restart it (setup + cmd + ready) before step `at+down`. While a service that it needs is paused, down or cut off by a network fault, its readiness check waits until that ends; see "A restart while a service it needs is unavailable" |
| `K=<svc>@<at>+<down>:term` | a graceful stop (Milestone 401): SIGTERM to the service's main process (Milestone 424) before step `at`, as `docker stop` or a rolling restart sends it, and SIGKILL when it has not ended 10 s of guest time later; it starts again before step `at+down`. The explorer draws it only with `term` in `faults:`; `hydo run` takes it in any schedule; see "Graceful stops" |
| `J=<target>@<at>[+<back>]` | a change of a cluster's members (Milestone 401): the group's `remove:` command removes each member of the target from the cluster before step `at`, also while the member is down; with `+<back>` the group's `add:` adds it again before step `at+back`. The target is a member, a list or a group's selector, as for `K=`; see "Groups of services and partitions" |
| `K=<a>,<b>@...`, `K=<group>.<selector>@...` | the same for every service of the list, or for the members of a group that the selector picks (`one`, `minority`, `majority`, `all`, `primary`); also for `P=` and `X=`; see "Groups of services and partitions" |
| `P=<svc>@<at>+<n>` | SIGSTOP before step `at`, SIGCONT before step `at+n` |
| `P=<svc>@<at>~<off>:<dur>` | pause after `off` ms of guest time for `dur` ms, while steps run (whole milliseconds) |
| `P=workload@<at>~<off>:<dur>` | a pause of the workload (Milestone 216): the same for the workload's own process tree, as a CPU limit stops it. `workload` may stand in a list with services. `hydo explore --pause-workload` draws it (`hydo guide faults`, "Pause the workload") |
| `P=workload/<thread>[#<k>]@<at>~<off>:<dur>` | a pause of threads of the workload (Milestone 226): the same for the workload's threads of that name (`/proc/<pid>/task/<tid>/comm`, at most 15 bytes, `*` and `?` as wildcards), or only the k-th of them (from 1, in the order they were created). The other threads run on. On the Mac and KVM engines it needs an image built at fingerprint epoch 3 or later, whose guest kernel has cgroups (Milestone 234). `hydo explore --pause-thread <name>` draws it (`hydo guide faults`, "Pause threads of the workload") |
| `N=<svc>@<from>-<to>:<netem>` | `tc netem` on traffic to the service's `port` for steps `[from,to)` |
| `N=<svc>@<at>~<off>:<dur>` | a cut of the service's link (Milestone 393): `off` ms of guest time after step `at` starts, its bridge port goes down, and `dur` ms later it comes up again, while the step runs. With `browser:` the service is the browser, whose page is then offline. Needs `network: bridge`; `hydo explore --link-cuts` draws it for the browser |
| `O=<svc>@<from>-<to>:req\|resp:<netem>` | one direction only |
| `C=<at>` | power cut before step `at` |
| `T=<at>:<delta>` | step the realtime clock by `delta` seconds (`-30` back; `+30` and `30` forward, printed `30`) |
| `T=<at>:@<point>` | set the realtime clock to the next instant of a time of day or a calendar boundary, in UTC (`@00:10`, `@:10-2s`, `@month+10m`); see "Clock steps to a time" |
| `T=<svc>@<at>:<change>` | step one service's own wall clock (`-30` seconds, `1500ms`) or make it drift (`200ppm`, `0ppm` stops it), while the other services keep the guest's clock (Milestone 372); the service needs `clock: own`; see "One service's own clock" |
| `N=<a>-<b>@...`, `N=<a>-*@...` | netem on the link between two services with `addr:` (or between `a` and every other one); see "Link faults" |
| `O=<a>-<b>@<from>-<to>:req\|resp:<netem>` | one direction of a link: `req` = packets from `a` to `b`, `resp` = from `b` to `a` |
| `N=<a>,<b>/<c>@...`, `N=<group>.<shape>@...` | a partition: netem on every link between two components, or the links that a shape over a group cuts (`halves`, `isolate`, `ring`, `bridge`, `primary`); see "Groups of services and partitions" |
| `F=<svc>><peer>@<step>[#<n>][:<match>]:<dur>` | freeze `<svc>` at the n-th packet it **sends** to `<peer>` (`<` = **receives** from) at/after step `<step>`, for `<dur>` ms; only with `freeze` in `faults:` (see "Freeze at a call") |
| `H=<target>@<from>-<to>:<rule>[,<rule>...]` | a protocol fault on a fake or proxy for steps `[from,to)`: an error, slow, missing or reset answer, or a duplicated / reordered / late / lost webhook; see "Fake outside services" |
| `A=<event>[@<step>][+<ms>]:<action>` | a reaction (M139): from before step `step` (0 when not written) the host watches the console for the first SDK assertion record of `event` (`ok:true` of a `sometimes`/`reachable`, `ok:false` of the others), waits `ms` of guest time and does `<action>`: `cut` (a power cut at that instant: the workload and every service frozen, then the recovery boot), `kill-<svc>` (down until the heal), `kill-now-<svc>` (Milestone 305: the same kill, at the moment the record is written or `ms` after it, before the service runs on; see "Reactions" below), `stop-<svc>-<ms>` or `cont-<svc>` (resume a paused service: a pause healed at the first sign of no progress); since Milestone 296 also `clock+<s>` or `clock-<s>` (a clock step at that instant), `stop-workload-<ms>` (a stop of the workload's own tree), `stop-workload/<thread>[#<k>]-<ms>` (a freeze of the workload's threads of that name) and `kill-workload/<name>[#<k>]` (a kill of the workload's processes of that name, the workload going on); since Milestone 355 `powerloss-<svc>` (the power loss of one service, as `L=` makes it, down until the heal); since Milestone 401 `term-<svc>` (a graceful stop of one service, as `K=...:term` makes it, down until the heal); reactions live during the steps only; see "Reactions" below |
| `G=<target>@<at>[+<down>]:<kind>[,...]` | corrupt one file in the service's `storage:` directory before step `at` (`flip`, `zero` or `trunc`), or on the Mac and KVM engines make the disk sectors under a range of it bad (`bad`: reads fail; `rot`: reads return damaged bytes; Milestone 313); with `+<down>` while the service is killed, started again before step `at+down`; the target is a service, a list or a group's selector, as for `K=`; see "Storage faults of one service" |
| `L=<svc>@<at>+<down>[:strict]` | a power loss of one service before step `at`: its own file system shut down (what was not written back is lost), the service killed and started again before step `at+down`; `:strict` loses every write it had not synced and cuts its links while it is down; see "Storage faults of one service" |
| `<X>=<value>` | a knob from `knobs:` |
| host side: `disk=ioerr:<p>` / `lying:<p>` | disk I/O errors / a disk that drops acknowledged writes |
| host side: `torn=<p>[:any]`, `mis=<k>[:<sectors>]`, `lse=<sector>+<count>[:rot]`, `hang=<k>[+<ms>]` | the Mac and KVM engines (Milestone 313): a write torn at a power cut, a write that goes to another place, bad sectors, a request without an answer; see `hydo guide faults`, "Faults of the disk's blocks" |

Lifting a network fault (`N=`/`O=`, at `to` or at the end of the workload) does not drop
the packets still waiting in netem's delay queue: hydo first changes the netem to no
delay/loss/duplication/corruption (queued packets keep their send times, new packets follow
them in order), waits until the queue is empty (at most the largest delay in force plus
500 ms of guest time), then removes the qdisc. The console shows
`network fault lifted: queued=<n> drained_ms=<ms> left=<n>`. Before 2026-10-23 the qdisc was
deleted at once and every queued packet was lost, so TCP retransmitted after a timeout.

A schedule holds at most one `K=`, one `P=`, one `X=`, one `G=`, one `L=`, one `J=` and one `C=`. A
second one is refused (Milestone 141, and Milestone 195 for `C=`). Before Milestone 141 a second
token replaced the first without a message. To crash or stop several services at once, name
them in one token (`K=n1,n2,n3@5+2`) or select them from a group (`K=nodes.majority@5+2`).

Several `N=` tokens, or several `O=` tokens, are one network fault when they have the same
window and the same netem arguments and each names a link or a partition (Milestone 195). A
second `N=` with another window or other netem arguments is refused, because each device has
one netem queue. A `N=` on a service's port (`N=redis@...`) cannot be in force beside another
`N=`. Two tokens with the same target are the exception that hydo keeps for its recorded
schedules: the later token replaces the earlier one. A second `T=` also replaces the first.

A token naming a service the manifest does not have is ignored. `hydo explore` draws its
faults from the manifest (the hydo-explore crate's `space.rs`): kills and pauses from all
services, network and one-way faults from services with a `port:`, knob values from
`knobs:`, fault placement from `workload.steps`, fault kinds from `faults:`. It reads
`/etc/hydo/hydo.yaml` out of an `explore-ob-*` image automatically; pass `--manifest` for
any other image. A knob token that collides with a built-in token (K P N O C T Q X F) is
rejected. `hydo explore --freeze-call` draws `F=` for a manifest whose `faults:` lists `freeze`;
`hydo explore --grpc-faults` draws gRPC-level `H=` tokens for a manifest with a gRPC proxy (see "gRPC faults").

### A restart while a service it needs is unavailable

A restart before a step (`K=`, and `G=` or `L=` with `+<down>`) starts the service's setup and
process at its step. Its readiness check then waits while a service that it needs is inside a
fault window of the schedule (Milestones 513 and 518, tentative numbers). The services it needs
are those in its `depends_on:`, and the services that those need in turn. When no service of the
manifest has the key, the services before it in the start order count, because the boot starts
it after them, or only those of them that its texts name (see below).

| the needed service | the readiness check runs |
|---|---|
| paused by `P=<svc>@<at>+<n>` | after the SIGCONT that ends the pause |
| down: killed by the same `K=` later in its list, by `K=`, `G=` or `L=` with a later restart, or by `X=` or a reaction's `kill-<svc>` until the heal | after its restart; for a kill until the heal, after the heal's restart pass |
| cut off: an `N=` or `O=` fault with `loss` or `corrupt` on the needed service's port, on the link between the two, or on a partition that puts them on two sides | after the network heals |
| paused by a timed pause, or with its links (or the restarted service's) cut by `N=<svc>@<at>~<off>:<dur>` | at its turn, after the timer ends the window |

A fault of delays, duplicates or reordering only slows the path, so the check runs at once (see
"A restart under a delay fault" below). When several windows overlap, the check waits for the
last of them. A check that fails then is a
failed restart, `ERROR <svc> restart failed`, as before. A process that ended during the wait is
started once more, with its check.

A check that runs at once and fails is not judged while a fault window could explain the failure
(Milestone 526, tentative number). It runs again on the same process when the window ends. These
windows count:

- the windows above, of the services it needs;
- in a manifest without `depends_on:`, the windows of every other service, because hydo cannot
  see every service that a program uses;
- an `N=` or `O=` fault with `loss` or `corrupt` on the service's own `port:`. A readiness check
  that asks the port, such as `redis-cli ping`, goes through that fault as every client does.

Some of these windows shorten the first check (Milestone 529, tentative number). They are a
pause, a fault that drops packets between the service and a service it may need, and one on its
own port. While one of them is in force at the restart, the check gets 10 s of its
`ready_timeout` at first. A check that passes then is a pass.
One that does not is not judged until the windows end, and then gets its whole `ready_timeout`.
Before, the check first used its whole `ready_timeout` under the fault, up to 120 s by default.
A service that is down does not shorten the check, because the same `K=` or a restart policy may
start it again within the step.

A check that fails with no window left is a failed restart. In a manifest without `depends_on:`,
the check waits only for the services before it that its texts name. These texts are its `cmd:`,
`setup:`, `ready:`, an image's `command:` and `entrypoint:`, and its `env:` values. A text names
a service by its name, host name or `addr:` (`postgres://u@db:5432/x`, `DB_HOST=db`, `--peer
db`), or by `127.0.0.1:<port>`. A service that names none of them waits for every service before
it, as before.

A service with a `setup:` command starts whole when the windows end: its setup, its process, and
its readiness check. A setup often waits for the services it needs, as a migration or a wait-for
script does. Such a setup at the restart's step would hold back the step that ends the window.

When a needed service stays down after the heal (`restart_may_fail: true`), the
restart is not judged. The run then ends as such a run does (`ERROR restart after the faults`, or
the recovery boot of a power cut). A power cut that comes while a check waits ends the boot
before the check. The recovery boot starts the service again with its readiness check, unless it
has `recovery: false`. In both cases the run's warnings say that the restart was not judged, in
`hydo run`, in the explorer's results and on the report page:

```text
hydo: warning: the restart of replica before step 3 was not judged: redis, which it needs, stayed down after the faults (restart_may_fail), so the verdict says nothing about the restart
```

Before, the check ran at once. A server whose readiness asks its database could not get ready
while hydo kept the database down. The run ended in `ERROR <svc> restart failed`, a verdict about
hydo's schedule, not about the server. The console shows each wait:

```text
hydo-ob: restarting app before step 2; its readiness check waits until redis is no longer paused (services it needs)
hydo-ob: restarting app before step 3; its readiness check waits until cache runs again (services it needs)
hydo-ob: the restart of worker_1 before step 17 waits until the network between worker_1 and postgres is whole again (services it needs); its setup, its process and its readiness check start then
hydo-ob: replica: the readiness check of its restart before step 2 failed while the network to replica was cut off; it is not judged until the network to replica is whole again (a fault of the schedule could explain the failure)
```

#### A restart under a delay fault

An `N=` or `O=` fault with `delay` on a path that a restarting service needs slows its start: each
round trip to its database takes the delay longer. The path is the one to a service it may need
(see the preceding section), or its own `port:`. When the readiness check of such a restart does not pass within
its limit, it goes on for more time on the same process (Milestone 529, tentative number):

- 500 round trips of the largest delay in force on the path, rounded up to whole seconds;
- at most 600 s more.

The number comes from a measured start. hydo restarted a Django task processor while
PostgreSQL's responses were delayed. It got ready after 64 s at 200 ms, 160 s at 500 ms, and 334 s
at 1047 ms: about 320 round trips. Without a delay it got ready after 1 s. A delay of 1047 ms gives 524 s
more, and a delay of 20 ms, 10 s more. A check that still does not
pass is a failed restart, and the verdict names the delay:

```text
HYDO-ORACLE: ERROR worker restart failed (while the network between worker and postgres was delayed by 1047 ms)
```

Such a verdict says that the service did not get ready while hydo slowed its path, not that it
cannot start. A run with a smaller delay, or one that ends the delay sooner, tells the two apart.
The console shows the extra time:

```text
hydo-ob: worker: not ready while the network between worker and postgres was delayed by 1047 ms; its readiness check goes on for 524s more (a delay fault: 500 round trips of 1047 ms, at most 600s)
```

Before, the check ended at its limit as under no fault. In one run, PostgreSQL's responses were
delayed by 1 s. A task processor whose start makes many round trips to PostgreSQL was not ready
within 180 s. The run ended in `ERROR <svc> restart failed`, which read like a failure of the app.

#### A restart by the service's own restart policy

A restart that a service's `restart:` policy makes during the steps is held the same way
(Milestone 529, tentative number). Its process starts at once, as Docker starts it. While a
service that it needs is in a fault window, its readiness check waits until the window ends. A
check that fails while a window could explain the failure runs again on the same process when
the window ends. The delay rule of the preceding section holds for it too. A process that ends while it waits
goes back to its policy. A policy's restart that does not get ready is logged, and is no verdict
by itself, as before:

```text
hydo-ob: restarting app (restart: always); its readiness check waits until cache is no longer paused (services it needs)
hydo-ob: app: the readiness check of its restart (restart: always), after the faults it waited for
```

### Graceful stops (`K=...:term`, `term-<svc>`, `faults: [term]`)

A kill (`K=`) is a crash: SIGKILL, and the service loses whatever it held in memory. A planned
restart, an upgrade, a scale-down or `docker stop` sends SIGTERM instead, and a system promises
that a graceful stop keeps what it has answered: it drains its queues, flushes its buffers and
leaves its cluster cleanly. Some systems keep that promise only for a crash's window, or not at
all. The kind `term` in `faults:` (Milestone 401) lets hydo stop services gracefully:

```yaml
faults: [kill, pause, network, cut, clock, term]
```

`K=<target>@<at>+<down>:term` sends SIGTERM to each service of the target before step `at` and
waits until it ends. Since Milestone 424 SIGTERM goes to the service's main process only, the
process that hydo started (a container's process 1), as `docker stop` sends it: a program that
waits for its children at a stop, such as a Celery worker with its pool, gets the stop that it
gets under Docker. Before, every process of the service got SIGTERM at once. When the main
process has ended, hydo kills the processes of the service that are left, as the end of a
container's process 1 ends the rest. A service that still runs 10 s of guest time later (Docker's
stop timeout) gets SIGKILL. hydo starts it again before step `at+down`, as after `K=`, and a restart policy
does not start it earlier, as after any of hydo's kills. The guest's log shows `STOPPING <svc>
gracefully before step <at> (SIGTERM)` and `STOPPED <svc> gracefully before step <at>`, and the
record `fault.stopped_gracefully`. The reaction `term-<svc>` makes the same stop right after an
event (see "Reactions").

The explorer draws graceful stops only for a manifest whose `faults:` has `term`, each from a
stream of its own, so every other manifest gives the schedules it gave before. Two in five of the
schedules with a `K=` stop gracefully instead of killing, in every strategy and also for
`--cluster-faults`' kills, and with `--reactive fault` half of the fault reactions that no other
option took are a `term-<svc>` of any service, 0 to 50 ms after the event.

`hydo/onboard/examples/rqlite/faults/hydo.yaml` explores rqlite with `term`. A graceful stop of a
node 5 ms after it acknowledged a queued write loses the write: the node closes its queue
without writing the batch it holds.

### Storage faults of one service (`services[].storage`, `G=`, `L=`)

hydo's disk faults and its power cut act on the whole guest's data disk. Two faults hit one
service's storage instead (docs/design/storage-faults.md has the options and the reasons):

```yaml
services:
  - name: n1
    storage: vol/n1-data                    # the directory under /data where n1 keeps its files
  - name: n2
    storage: {dir: vol/n2-data, size_mib: 256}   # ... on a file system of its own (40-3072 MiB)
faults: [kill, cut, corrupt, powerloss]
```

- **Corruption, `G=<svc>@<at>[+<down>]:<kind>[,n=<count>][,len=<bytes>][,file=<text>][,seed=<hex>]`.**
  Before step `at` the host changes one file under the service's `storage:` directory: `flip`
  (`n` single-bit flips, default 1, at most 64), `zero` (`len` bytes set to zero, default 4096,
  at most 1 MiB) or `trunc` (the file shortened by `len` bytes, or by a seeded number of bytes).
  `file=` keeps only files whose path (relative to the directory) contains the text, for example
  `file=.blk`; `seed=` (lower-case hex, default 0) chooses the file and the places. With
  `+<down>` the service is killed first and started again before step `at+down` (the files change
  while it is down); without it the files change under the running service. The choice is a pure
  function of the token and the directory's files at that moment, so the run reproduces; the
  console says what changed (`CORRUPTED n1's /data/vol/n1-data/... before step 8: bit 3 of byte
  4096 (5a->52), ...`). The keys are written in this order, each at most once. A service that
  does not start again after the corruption is `ERROR <svc> restart failed (its files were
  corrupted)`.
- **Bad sectors under a file, `G=<svc>@<at>[+<down>]:bad|rot[,len=][,range=][,file=][,seed=]`**
  (Milestone 313, the Mac and KVM engines; hvx refuses it). The file and its range are chosen as
  for `zero` (`len=` default 4096). hydo finds the disk sectors under the range from the file's
  ext4 extents, through the agent's `read` of the partition, and the engine makes them bad from
  then on: with `bad` every read of them fails with an I/O error, with `rot` it returns damaged
  bytes. Then hydo drops the guest's page cache, so the next read goes to the disk. The console
  names the sectors (`BAD SECTORS under recs's /data/recs/records.dat bytes 114688..118784:
  lse=45792+8 ...`). A file that hydo cannot map (not ext4, no extents, a hole) is logged and
  left alone. docs/design/block-faults.md has the reasons.
- **Corruption of several services, `G=n1,n3@<at>[+<down>]:...` or `G=<group>.<selector>@...`**
  (Milestone 245). The target is a list or a selector over `groups:`, as for `K=` ("Groups of
  services and partitions"); every service it can name needs `storage:`. With `+<down>` every
  service of the target is killed first, then each gets one changed file, then each starts again
  before step `at+down`. The k-th service of the target, counted from 0, uses the seed plus k, so
  two services with the same files get different places. The console names a selector's choice
  (`G: nodes.majority = n1,n2`).
- **A power loss of one service, `L=<svc>@<at>+<down>`.** Only for a service whose `storage:`
  has `size_mib`: its directory is then a journaled ext4 file system of its own (a partition of
  the data disk, mounted on the directory after the data disk, in the recovery boot too). Before
  step `at` the service's processes are stopped, the kernel is told that the file system failed
  (nothing more of it reaches the disk), the service is killed and the file system mounted again
  (its journal replayed). What the service wrote and the kernel had written back stays; what it
  had not is lost, as at a power loss of that machine alone. The other services run on. The
  service starts again before step `at+down`. Not taken away: writes the kernel had handed to the
  disk but not flushed (a real disk's volatile cache could lose them; the whole-guest cut `C=`
  does). The disk, with every own file system, stays within 4 GiB. Since Milestone 422 the
  file system's root is an empty directory, as a new Docker volume is: hydo removes the
  `lost+found` that mke2fs makes. Its owner is root, as for every directory of the image's root. An image's entrypoint that takes only an empty data directory
  (Redis 8) then needs no `setup:` that changes the directory's owner.
- **The strict power loss, `L=<svc>@<at>+<down>:strict`** (Milestone 245). Before the first
  step, Linux's periodic writeback is turned off for the whole guest
  (`vm.dirty_writeback_centisecs=0`), and the service's file system is mounted again without
  ext4's `auto_da_alloc`. So the service's disk receives only what it syncs, as on a disk that
  drops every write not synced. With `network: bridge` the service's bridge port is also set
  down from the moment its processes stop until it starts again: its peers hear nothing from it,
  where the plain `L=` lets them see its connections closed. The other services keep their
  unsynced writes in memory too; a whole-guest power cut in the same run then takes more of them.
  The console logs the dirty pages and the sectors written to the partition at the loss
  (`STRICT power loss of n2 before step 150: ...`). docs/design/storage-faults.md has the
  reasons.

`hydo explore --storage-faults` draws them (a `G=` in half of the schedules on a service with
`storage:`, an `L=` in 40% on a service with its own file system) when the manifest's `faults:`
lists `corrupt` / `powerloss`, or has no `faults:` list. With `--corrupt-several` as well, half
of the drawn `G=` tokens hit several services (a group's selector, or a list of two). The
explorer does not draw `:strict`. A failure with `G=` has the class
`corrupted-files`. The guest letters `G` and `L` are reserved: a knob may not use them.

### Versions of a service and upgrades (`services[].versions`, `U=`)

A service may run several versions of itself during one run, as in a rolling upgrade
(Milestone 238; docs/design/upgrades.md has the design):

```yaml
params:
  old: "3.5.5"
  new: "3.6.0"
root:
  files:
    - {src: "etcd-v{{old}}/etcd", dst: "/opt/etcd-{{old}}/etcd", mode: "0755"}
    - {src: "etcd-v{{new}}/etcd", dst: "/opt/etcd-{{new}}/etcd", mode: "0755"}
services:
  - name: etcd1
    version: "{{old}}"                 # the name of the version cmd:, setup: and ready: run
    versions:                          # the other versions; each key but name: is optional
      - name: "{{new}}"
        # cmd: ...                     # default: the service's cmd:
        # setup: ...                   # default: the service's setup:
        # ready: ...                   # default: the service's ready:
    cmd: /opt/etcd-$HYDO_VERSION/etcd --data-dir /data/etcd1
    ready: wget -q -O /dev/null http://127.0.0.11:2380/version
```

- `version:` is needed with `versions:`, and only with it. A version's name is a letter or digit,
  then letters, digits, `.`, `_` and `-`, at most 40 bytes; each name once per service.
- The setup, the process and the readiness check of a service with `versions:` see the name of the
  version they run as `$HYDO_VERSION`. Without `versions:` the variable is not set.
- A service from an image (`image:`) gives each version an image of its own (Milestone 392): see
  "Versions of an image service" below.

**The token `U=<target>@<at>[~<off>][/<gap>][+<back>]:<version>`.** Before step `at` the host stops each
service of the target (SIGTERM to its process tree, SIGKILL 10 seconds of guest time later),
switches it to `<version>` and starts it again on the same data, with its setup and its readiness
check. The target is a service, a list (`etcd1,etcd2`) or a group selector (`etcd.all`); its
services are switched one after another, each once the one before it is ready again. With
`/<gap>` the k-th service (from 0) is switched before step `at + k*gap`. With `+<back>` each
service goes back to the version it ran before, `back` steps after its own switch. A downgrade is
also a `U=` with the older version's name, and a schedule may hold several `U=`. With `~<off>`
(Milestone 392) each switch of the token, its rollback too, comes `off` ms of guest time after
its step starts instead of before it. The step's workload runs on meanwhile, and the next step's
faults wait until the switch is over. The controller logs `UPGRADING <svc> from version <a> to
<b> <off> ms into step <at>`.

- A service that does not start on its new version ends the run with `HYDO-ORACLE: VIOLATION
  [upgrade.started] <svc> did not start on version <v> before step <at> (it ran <old>)`.
- A service that is down at its switch (killed by `K=` and not yet restarted) only gets the new
  version; its restart starts it on that version.
- After a power cut the recovery boot starts each service on the version it ran at the cut (the
  report line `hydo-explore-versions: <svc>=<v> ...`).
- Each switch is a `HYDO-UPGRADE {...}` note and an entry of `upgrades` in `result.json`, and
  reaches the assertion `fault.upgraded`.

`hydo explore --upgrades` draws a `U=` in 60% of the schedules for a manifest with `versions:`:
half of them rolling upgrades of a group whose members all have versions (`<group>.all`, 0 to 3
steps apart), a quarter with a rollback. For a manifest with `browser:`, half of the drawn
upgrades come 3, 6, 9 or 12 s into their step (`~<off>`). A failure with `U=` has the class `upgrade`. The guest
letter `U` is reserved: a knob may not use it. The example is `hydo/onboard/examples/etcd-upgrade`.

**Versions of an image service** (Milestone 392). A service with `image:` lists the images of its
other versions:

```yaml
services:
  - name: vikunja
    image: {x86_64: images/vikunja-vikunja-2.7.1-amd64.docker.tar, arm64: images/vikunja-vikunja-2.7.1-arm64-oci}
    image_ref: "vikunja/vikunja:2.7.1"
    version: "2.7.1"
    versions:
      - name: "2.8.0"
        image: {x86_64: images/vikunja-vikunja-2.8.0-amd64.docker.tar, arm64: images/vikunja-vikunja-2.8.0-arm64-oci}
        image_ref: "vikunja/vikunja:2.8.0"
        # cmd:, entrypoint:, env:, setup: and ready: are optional
```

- Each version needs `image:`, in the forms of the service's own (a file, an OCI layout, or a
  mapping by architecture), and may name `image_ref:`. hydo-build unpacks it into
  `/oci/<service>@<version>` and writes its launcher `/etc/hydo/oci/<service>@<version>/run`, which
  is the version's command.
- The version runs with the service's `mounts:`, `workdir:`, `user:`, `env_file:` and `env:`, and
  with the service's own `/tmp` (`/tmp/oci/<service>`), so the new image finds the old one's data.
  The version's `cmd:` and `entrypoint:` replace the image's `Cmd` and `Entrypoint` as the
  service's do, and default to the service's. The version's `env:` comes over the service's.
  `setup:` and `ready:` default to the service's, as for a service from files.
- `hydo-oci <service> <command>` runs in the root of the version that runs. The service's own
  `setup:` and `ready:` get the root of the version they belong to (`$HYDO_VERSION`); any other
  command gets the root that the service's launcher started last.
- `writable: true` with `versions:` is refused: each root would need a writable layer of its own.
- `hydo compose <file> --upgrade-to <service>=<image>:<tag>` (repeatable) writes `version:` (the
  service's tag) and a version named by the tag, pins the image by digest in the lock file, and
  adds its lines to `fetch-images.sh`.
- An image without `versions:` keeps its bytes. In an image with them, the service's launchers
  write the name of the root that runs into `/tmp/hydo/oci-ver.<service>`, and `hydo-oci` reads it.

The example is `hydo/onboard/examples/vikunja/upgrade`: Vikunja 2.7.1 and 2.8.0 on one SQLite
database, upgraded while hydo's walk has the pages open (`hydo guide web-apps`, "Upgrade the
backend while the pages are open").

### Settings to explore (`configs:`, `hydo explore --configs`)

A setting that the system reads at start, such as an fsync policy or a sync interval, is a build
parameter. `configs:` (Milestone 299, a format-1 addition) lists the values that `hydo explore
--configs` tries, one image per combination of values:

```yaml
params:
  conf: "nats-server.conf"
configs:
  conf:                                # a parameter of params:
    values: [nats-server-sync-10s.conf, nats-server-sync-always.conf]
    service: [n1, n2, n3]              # whose configuration it is: a name or a list (optional)
    doc: "https://docs.nats.io/running-a-nats-service/configuration#jetstream"   # optional
    tradeoff:                          # optional: value: what its documentation says it weakens
      nats-server.conf: "a power loss of every server can lose the messages acknowledged since the last sync"
```

- Each key is a parameter of `params:`. Its default comes first, listed in `values:` or not.
  Each value is listed once.
- `service:` names services of `services:`. `tradeoff:` keys are values of the setting, its
  default among them.
- `hydo build` ignores `configs:`: an image is made from `params:` and `--set` alone.
- `hydo explore --configs [MANIFEST]` explores each combination with the same seeds and prints a
  table of the classes of failure each one found, each with its minimal schedule and replay
  command. A failure found only with values that have a `tradeoff:` note, and not found with a
  combination without one, is reported as the setting's documented trade-off. `hydo guide
  workflow`, "Which settings break a promise", has the rest.

### Reactions (`A=`, `hydo explore --reactive`)

A reaction is a fault the host decides during the run, when the system shows something: only
host control makes it possible (the agent image's controller sees the guest's console at every
stop). Its event is an assertion id of the system's own SDK records (`HYDO-ASSERT`, every SDK
writes them to the console), for example `A=client.place_failed:cut` (a power cut the moment a
client request first fails) or `P=kafka@5+25 A=client.outcome_unknown@5+500:cont-kafka` (Kafka
paused from step 5 until 500 ms after the first request whose outcome the client could not
know). A run with reactions is still a pure function of its schedule string and the guest's
output, so `hydo repro "<schedule>"` and `hydo repro --transcript <control.jsonl>` both reproduce
it; the shrinker drops a reaction, makes it act at once, arms it from the start or shortens a
stop, and because the reaction is anchored to its event, dropping another fault does not leave it
at a meaningless time. A reaction whose event never comes does nothing (its run sends the same
commands as the schedule without it). Since Milestone 355 the run says so: the controller writes
a note that no hash covers, `result.json` and `hydo run` give the warning `the reaction <token>
never fired: ...` with how many records of the event came after it was armed, and `hydo report`
shows it. An exploration counts its runs with such a reaction (`unfired_reactions` of
`exploration.json`), and its report names the count. `hydo explore --reactive fault|heal|both` draws them on top
of any strategy from their own random stream (every other field of a seed's schedule stays as it
was): `fault` adds `A=<event>[@<step>][+<ms>]:cut|kill-<svc>|stop-<svc>-<ms>` to 60% of the
schedules, `heal` makes 70% of the counted pauses last to the workload's end with a
`cont-<svc>` reaction at the first no-progress event. On a manifest give the events with
`--react-events ID,...` and `--heal-events ID,...` (the defaults are the bug benchmark's order
service's).

`kill-<svc>` acts through the host: the host sees the record at its next stop, and the guest
agent then sends SIGKILL. The service's threads run on until the agent runs, so the service
finishes what it was doing first. `kill-now-<svc>` (Milestone 305) kills the service before any
of its threads runs again:

- At the reaction's step the host starts a relay in the guest: a busybox shell at real-time
  priority (`chrt -f 99`) that reads a FIFO bind-mounted over `/dev/console` and the console
  device.
- A process that opens the console from then on writes its records into the FIFO. The write
  wakes the relay in the writer's own system call. With one vCPU no other process runs until
  the relay blocks again.
- At the first event's record the relay sleeps `ms`, finds the service's processes, and sends
  SIGKILL. These are the agent's children whose standard output is the service's log file, and
  their descendants. It uses only builtins of the shell, so no process starts and no disk is
  read before the kill.
- A forwarder at normal priority writes every line to the console, and the relay reports
  `HYDO-KILLNOW a<i> killed <svc> <processes>`. The service stays down until the heal, as after
  `kill-<svc>`.

A schedule has at most one `kill-now-` reaction. The event's writer must open the console after
the reaction is armed, as a workload's client does. A record of a process that opened it earlier,
such as a service started at boot, reaches the host but not the relay. With several vCPUs the
service's other threads run until the kill's interrupt reaches their CPU. `hydo explore
--reactive fault --kill-now` draws `kill-now-<svc>` where it would draw `kill-<svc>`, with delays
of 0 to 50 ms. Since Milestone 309 half of its fault reactions, drawn from a stream of their own,
are a `kill-now-` of any service, and the schedule's `K=` or `P=` on that service is left out
(with the heal of that pause). So a manifest with one service, whose `K=` and `P=` the process
strategy puts on that service in most schedules, still gets these kills.

`powerloss-<svc>` (Milestone 355) is the power loss of one service at the reaction point, as
`L=<svc>@<step>+<down>` makes it before a step: the service's threads stop at once, its own file
system shuts down and loses what the kernel had not written back, and the file system is mounted
again. The service stays down until the heal, as after `kill-<svc>`, and its restart there is the
restart pass after the faults. The service needs `storage:` with a file system of its own (`dir:`
and `size_mib:`), and the manifest's `faults:` must allow `powerloss` for the explorer to keep the
action. It runs on the engines where `L=` runs, and the strict form of `L=` has no reaction. For
example, `A=kvrocks.failover_done+5500:powerloss-kv2` cuts one replica's power 5.5 s after a
failover, and `hydo explore --reactive-at kvrocks.failover_done --react-actions powerloss` tries
every delay with a power loss of each service with `storage:`. Since Milestone 360 `hydo explore
--reactive fault` draws it too: a quarter of the fault reactions that `--kill-now` does not take
are the power loss of a service with `storage:`, from a stream of their own, when `faults:`
allows `powerloss` (not with `cf=`). A project without such a service draws the schedules it
drew before.

`term-<svc>` (Milestone 401) is a graceful stop of one service at the reaction point, as
`K=<svc>@<step>+<down>:term` makes it before a step: SIGTERM to the service's main process, and
SIGKILL when it still runs 10 s of guest time later. The service stays down until the heal, as
after `kill-<svc>`. A graceful stop right after an acknowledgement meets the work that the
service has answered and not yet finished, such as writes it holds in a queue. The manifest's
`faults:` must allow `term` for the explorer to keep the action. `hydo explore --reactive fault`
draws it for such a manifest: half of the fault reactions that `--kill-now` and a power loss do
not take are `term-<svc>` of any service, with a short delay (0 to 50 ms), from a stream of their
own. `--react-actions term` names one graceful stop per service.

A reaction acts at the first record of its event after it is armed. `A=<event>#<k>...` (Milestone
345) acts at the k-th record instead, for example `A=meili.swap_acked#3+12:kill-now-meilisearch`
at the third swap's record. The full form is `A=<event>[#<k>][@<step>][+<ms>]:<action>`, and `#1`
is not written. The shrinker tries the first record in place of the k-th.

**Aimed reactions (`hydo explore --reactive-at`, Milestone 345).** `--reactive` draws one
reaction per schedule over every event and a few fixed delays. A window of one or two
milliseconds after one event then gets a few hits in a thousand schedules. An aimed exploration
tries every cell of a grid instead:

```sh
hydo explore --reactive-at meili.swap_acked@20 [--react-delays 0..50] [--react-actions kill-now,kill,cut]
```

- `--reactive-at` names the events, several with commas, each as an `A=` head:
  `<event>[#<k>][@<step>]`.
- `--react-delays` gives the delays in ms of guest time: `A..B` (every ms), `A..B/STEP`, or a
  list `A,B,C`. The default is `0..50`.
- `--react-actions` gives the actions. `kill-now` and `kill` name one action per service,
  `powerloss` one per service with `storage:` (Milestone 355), `cut` a power cut, and any other
  item is one action as `A=` writes it (`stop-db-500`). The default is
  `kill-now,kill,cut`, each where the manifest's `faults:` and the engine keep it. An action
  given by name that they would leave out is refused.

Seed `n` is cell `n - 1`, in the order event, delay, action: each moment after the event meets
every action before the next moment. The seed's schedule is the plain workload with that one
reaction (`disk=cut` for a power cut). Without `--seeds`, the seeds are the grid's, and the
exploration runs the grid once. A seed is one cell, so `--seeds 1-3` runs the grid's first three
cells, not the grid three times (Milestone 355). Seeds past the grid try it again with each
seed's composition (`W=`), its walk and the timing options, so a longer exploration varies what
runs beside the reaction: a grid of `G` cells runs `R` times with `--seeds 1-<R×G>`. The
explorer names the cells of seeds that are not whole rounds of the grid. Every schedule is an
ordinary one: it is run again, shrunk, replayed and saved like any other. `--reactive` and
`--kill-now` draw reactions at random and do not go with it. The names of the options join
`--react-events` in one family: every `--react-` option shapes a reaction.

**The moment a write is applied.** A client's record such as `meili.swap_acked` comes when the
server acknowledges a request. The window that breaks a promise is often later, when the server
applies the write. Give that moment an event of its own: let the client poll the operation's
status and write a record when the server reports it started (`processing`) or finished, and aim
at that record. A reaction cannot watch a service's log file: busybox's
`tail -f` reads a file once a second, which is late for a window of a few milliseconds, and a
service's output goes to a file, not to the console that the relay watches. So the client's
record is the event.

### Freeze at a call (stop a service at an exact point of its traffic)

Some bugs need a service stopped at one precise moment of a conversation -- between two
messages, not at a step boundary. List `freeze` in `faults:` and the explorer (and a hand
schedule) can use `F=<svc><dir><peer>@<step>[#<n>][:<match>]:<dur>`:

- `<dir>` is `>` (packets `<svc>` sends to `<peer>`) or `<` (packets it receives from `<peer>`);
- counting starts when workload step `<step>` begins; `<n>` (default 1) selects the n-th packet
  that carries payload in that direction (and, with `<match>`, contains those bytes; `%xx`
  escapes a byte). `#0` fires nothing and dumps a compact trace of the pair's traffic
  (`hydo-fc-trace:` lines) so you can read off the `<n>` of an event;
- at that packet the whole process tree of `<svc>` is SIGSTOPped -- held before it runs past the
  packet, which is then let through -- and SIGCONTed after `<dur>` ms of guest time.

It is deterministic under hydo, so the freeze lands on the same instruction every run. A packet
is held in a netfilter queue (`nfnetlink_queue` + the packet trigger of the guest agent `hydo-agent`, pinned
`iptables-legacy`); nothing of this is staged unless `freeze` is in `faults:`, so every other
image builds byte-identically. `freeze_match:` at the top level lists payload strings the
explorer may draw as `<match>` (so a known event has a small `<n>`): either a plain list, or a
mapping `replies: [...]` (strings that occur in packets the frozen service receives) and
`requests: [...]` (in packets it sends); a drawn string then gets its own direction. Which
`(svc, peer)` pairs the explorer freezes: a peer with a `port:` that `<svc>` reaches through its
`depends_on`; without such pairs, every ordered pair with a listening peer; and when no service
calls another (a single server), the peer `workload`: the workload's own client connections from
`127.0.0.1` to `<svc>`'s port (`F=redis<workload@3#2:500`; `examples/redis/hydo-freeze.yaml`).
`--arch arm64` (the Mac backend) builds the image for the second guest kernel, which has iptables
and NFQUEUE, and stages the aarch64 `iptables-legacy` and `hydo_fc` (see "On the Mac: the second
guest kernel" below).

A random draw rarely lands on the one packet a narrow-window bug needs. `hydo explore --sweep freeze`
tries every packet instead: for each packet stream (a pair, a direction, and either every packet
or one `freeze_match:` string) and each swept step `s` it first runs the schedule once with `#0`
and reads the guest's "freeze never fired: <N> of 0 matching events after step <s>" line, so N(s)
is the stream's packet count from step `s` to the end of fault injection. Step `s` then holds
N(s) - N(s+1) packets (the last step N(s)), and the sweep runs one schedule
`F=<svc><dir><peer>@<s>#<n>[:<match>]:<dur>` per packet n. Options: `--fc-pairs a>b,...`,
`--fc-dirs '<>'`, `--fc-steps 8-9`, `--fc-match all,manifest` (default: every packet plus each
`freeze_match:` string in its own direction), `--fc-durs 150000`, `--sweep-every k` (every k-th
packet), `--sweep-with "<tokens>"` (one more fixed fault on every point and trace run, e.g.
`K=kafka@9+1`; not a power cut, whose trace run never reaches the count), `--sweep-dry` (trace,
write `points.txt`, stop). Every failure is re-run twice. The trace runs and their counts are
`run` records with `"role": "trace"` in `events.jsonl` (`--fc-traces <events.jsonl>` reuses them
in a later sweep), and each point's run carries its label (`point`).

Sweeping every packet is expensive (M76: 1,125 runs, 2 h 26 min for two links over two steps).
`--sweep freeze --fc-adaptive` spends the runs where failures are, in two stages:

- **Stage 1**, a cheap sweep over every allowed pair and every `--fc-steps` step: every packet of
  the manifest's `freeze_match:` streams, or, for a manifest without `freeze_match:`, every k-th
  packet (`--fc-stride k`, default 8) of the every-packet streams (`--fc-stage1 manifest|stride`,
  default `auto` = whichever the manifest allows; `manifest,stride` runs both).
- **Stage 2**, around every stage-1 failure: every packet in a window of +-W packets
  (`--fc-window W`, default 16) on the every-packet streams of the failing point's step -- its own
  pair in both directions and, with `--fc-links svc` (default; `pair` = only its own pair), both
  directions of every other freeze pair of the frozen service. Each window then widens until W
  packets beyond its outermost failure pass on both sides, so a failing band is mapped whole.
  The centre on the point's own stream is exact: the helper's `hydo-fc: FROZE ... (resp308, ...)`
  line gives the frozen packet's number among all packets of that direction. The opposite
  direction's centre is the last packet before it in the step's `#0` trace, another link's the
  packet nearest in guest time (extrapolated beyond the trace's 600 visible lines); the window
  absorbs the error. `--fc-centres fail,props,state` also centres windows on passing points whose
  sometimes / reachable / eventually outcomes (`props`) or verdict line (`state`) differ from the
  stream's trace run.

Every point is an ordinary schedule and every failure is re-run twice, as in the full sweep;
`exploration.json` (`freeze_sweep`) lists the centres, windows and rounds. Without `--fc-adaptive` the sweep is
unchanged.

### Clock steps to a time (`T=<at>:@<point>`, `clock_points:`)

`T=<at>:<delta>` steps the realtime clock by a fixed number of seconds. A system that acts at a
time of day or at a calendar boundary needs the clock to reach that time: a biller that runs at
minute 10 of every hour, or a monthly invoice on the first of the month. `T=<at>:@<point>` sets
the clock, before step `at`, to the next instant of a point, in UTC (Milestone 225):

| point | the instants |
|---|---|
| `@HH:MM`, `@HH:MM:SS` | that time of every day |
| `@:MM`, `@:MM:SS` | that minute and second of every hour |
| `@hour`, `@day`, `@month`, `@year` | the start of every hour, day, month (the first, 00:00) or year (1 January) |

An offset may follow: a sign and whole units in descending order, each once and not zero, as
in `+10m`, `-2s` or `+1d2h` (units `d`, `h`, `m`, `s`; hours below 24, minutes and seconds
below 60). The clock goes to the first instant whose value plus the offset is after the clock's
current value, so the step always goes forward. From 2026-11-30 23:55, `@month+10m` and `@:10`
step to 2026-12-01 00:10, and `@:10-2s` to 00:09:58. Each point has one spelling (`@00:10`, not
`@00:10:00`; `+10m`, not `+600s`), because the guest logs the token; another spelling is refused
with the canonical one in the message. The controller logs `CLOCK JUMP of <n>s to <point>
(<time>) before step <at>` and the same `fault.clock_fwd` record as a step forward.

`clock_points:` (a list of points) makes `hydo explore` draw these steps too. With it, each clock
fault of a generated schedule picks among the ten fixed steps and the listed points:

```yaml
faults: [kill, pause, network, cut, clock]
clock_points: ["@:10-2s", "@month+10m"]   # Lago bills at minute 10 of the hour; November on December 1
```

Without the key the explorer draws exactly the schedules it drew before. The shrinker removes a
step to a time as a whole; it does not halve it.

### One service's own clock (`clock: own`, `T=<svc>@<at>:<change>`)

Every service of a guest reads one wall clock, so `T=<at>:<delta>` moves it for all of them. A
lease, a lock's time to live, or a timestamp order breaks when one node's clock differs from the
others'. `clock: own` on a service gives it a wall clock of its own (Milestone 372, a format-1
addition, x86_64 images):

```yaml
services:
  - name: n2
    cmd: /bin/lease.sh n2
    ready: test -s /tmp/clock.n2
    clock: own
```

The service then starts under `/bin/hydo-clock`, which `hydo build` stages from `HYDO_CLOCKBIN`
(`hydo/crates/hydo-clock/build.sh`). No release ships hydo-clock yet: build it with that script in
hydo's source repository, and set `HYDO_CLOCKBIN` to the file it writes. The service's processes
read the guest's clock plus an offset of their own. The service's setup, its readiness check, the
workload and the checks keep the guest's clock. The token `T=<svc>@<at>:<change>` changes the
offset before step `at`:

| Change | Meaning |
|---|---|
| `<n>` | the service's clock jumps by `n` seconds (`-30`, `5`) |
| `<n>ms` | the same in milliseconds (`1500ms`, `-250ms`); whole seconds are written without `ms` |
| `<n>ppm` | from then on the clock runs fast (or slow, below 0) by `n` millionths; `0ppm` stops the drift |

Every such token applies, in token order, and a guest's `T=<at>:<delta>` moves every clock
together. The controller logs `CLOCK of n2 5 before step 3 (offset 0 ms -> 5000 ms, drift 0 ppm ->
0 ppm)`. The example `hydo/onboard/examples/service-clocks` holds a lease by each node's own
clock: `T=n2@3:5` gives two leaders at once, and `T=3:5` and `T=n2@3:-5` pass.

What it covers and what it costs (`docs/design/service-clocks.md`):

- Programs that read the clock through glibc, musl or Go's runtime, static or dynamic: hydo-clock
  hides the kernel's vDSO from them, so their reads are system calls, which it answers. Waits
  until a wall-clock time (`clock_nanosleep` with `TIMER_ABSTIME`, `pthread_cond_timedwait`)
  are moved by the offset; `timerfd` and POSIX timers are not.
- A read costs about 40 µs of guest time on hvx, against about 4 µs without it.
- The kernel's own times stay the guest's: file modification times, socket time stamps and
  `/proc/uptime`. A recovery boot and a reboot start every own clock at the guest's clock.
- On the KVM engine (Milestone 379) the image needs `guest.kernel: containers`, because only those
  guest kernels have the seccomp filters that hydo-clock installs. The KVM engine refuses another
  image with `clock: own` before any VM, and the message names the key. `hydo build` gives such an
  image the build of hydo-clock that reaches the traced program's memory with `PTRACE_PEEKDATA`,
  from `HYDO_CLOCKBIN_WORDS` (`<build dir>/hydo-clock-words`), because no KVM kernel has
  `process_vm_readv`. The example's `hydo-kvm.yaml` is such a manifest. hvx runs both kinds of
  image. The Mac engine needs an arm64 build of hydo-clock, which does not exist yet.
- `hydo explore --service-clocks` (Milestone 375) draws the token for the services with `clock:
  own` when `faults:` allows `clock`: steps of 250 ms to 5 minutes and drifts of 200 and 50,000
  ppm, either way, from a stream of their own. Without the option it draws what it drew before
  (`hydo guide faults`).

### Clock after a power cut (`guest.clock_after_cut`)

Every serve boot sets the realtime clock to `guest.clock_start`, **the recovery boot after a
power cut included**: without `guest.clock_after_cut` the recovery boot's clock starts again at
`clock_start`, earlier than every time the first boot wrote. No real machine does that. Two kinds
of project need the key:

- a check that compares a time written in the first boot with one written in the recovery boot
  (for example a broker append time against the time an engine processed an event only after
  the restart): it sees time run backwards and can report a false violation;
- a system that stores times and checks them when it starts (databases with hybrid or
  timestamp-ordered clocks, such as YugabyteDB or CockroachDB; lease and certificate checks): a
  service then refuses to start in the recovery boot ("clock skew"), and the run ends with
  `VIOLATION service cannot recover`, a false finding.

`guest.clock_after_cut: <seconds>` makes the recovery boot continue the first boot's clock
instead: at the cut the host controller reads the first boot's clock, writes `clock=<epoch>` into
its `hydo-explore-acked:` line and hands it to the recovery boot, which starts its clock at that
epoch plus `<seconds>` (the time the machine was off), as a real clock keeps running across a
power loss. At a power cut at the k-th disk flush (`cf=`) the controller reads the clock too,
since Milestone 202 (before, such a recovery boot started at `clock_start` plus `<seconds>`). Opt-in: only for a
manifest that sets it, because the default would move every recorded power-cut value.

### Outcomes after a power cut (`guest.outcomes_after_cut`)

The recovery boot after a power cut starts with the first boot's `$HYDO_ACKED` and `$HYDO_FAILED`,
and with an empty `$HYDO_OUTCOMES`. A check that looks up the ids listed in `$HYDO_OUTCOMES` (to
find the unknown outcomes, or every id the client sent) then looks up nothing after a power cut,
and reports "every acknowledged id lost" or passes without checking anything. With
`guest.outcomes_after_cut: true` the host controller reads the first boot's `$HYDO_OUTCOMES` at the
cut and writes the last outcome of every id into the recovery boot's file (`<id> <outcome>`, one
line per id, in numeric order of the ids); `hydo-read hydo unknown` and the checks then see what
the client saw.

From the fingerprint epoch 6 (Milestone 353) this is the default: an image built at epoch 6 or
later carries the outcomes without the key, and `guest.outcomes_after_cut: false` turns it off.
An image built before epoch 6 (Milestone 184 made the key) gets an empty file there unless its
manifest says `true`, so it keeps its recorded fingerprints. The controller's reads at the cut and
the file's lines in the recovery boot are in every fingerprint and control transcript of a run
with a power cut.

### Files after a power cut (`guest.files_after_cut`)

The recovery boot after a power cut starts from the moment before provisioning, so `/tmp` is empty
there, as on a real machine. A test's client is not the system under test, though. A sign-in, a
token, or the last value a check saw belong to the client, which keeps them when the server loses
its power. A check that reads such a file after a power cut finds nothing, and reports a loss that
did not happen. For example, a `first_` command signs in and writes the session to
`/tmp/hydo/api.session`, and an `eventually_` check reads it.

With `guest.files_after_cut: true` a power cut carries every file and folder of the run's folder
`/tmp/hydo` that the test names, as the first boot left it at the cut:

- The test is the commands and checks of `hydo/workload/` and `hydo/checks/` (helpers too) and
  the manifest's own `workload:`, `provision:`, `invariants:` and `test:` commands. A service's
  `setup:` is not the test.
- A name counts when the test writes it out: `/tmp/hydo/api.session`. A name built at run time
  (`/tmp/hydo/resp.$i`) does not count. Keep such files in a folder whose name the test writes
  out (`/tmp/hydo/state/$i`): the folder is carried whole.
- hydo's own files there keep their own rules: `$HYDO_ACKED`, `$HYDO_OUTCOMES`, `$HYDO_FAILED`,
  `$HYDO_FAULTS`, the logs (`*.log`), the jobs' marks (`job.*.done`), and the folders of the test
  composer and the walk.
- At most 64 KiB of UTF-8 text is carried. A file beyond that, or a binary one, is named in the
  run's log and not carried.

`hydo build` writes the names into the image (`/etc/hydo/carry`). At the cut the host controller
reads those files and reports them on the line `hydo-explore-files:`, and the recovery boot writes
them back before its services start. `hydo build --check` names the files that a power cut carries.
It warns when the image carries none of the files that the test names. It also warns of a file
elsewhere in `/tmp` that a command keeps and a check reads, which a power cut loses: keep it in
`/tmp/hydo/` instead.

From the fingerprint epoch 10 (Milestone 528) this is the default: an image built at epoch 10 or
later carries the files without the key, and `guest.files_after_cut: false` turns it off. An image
built before carries none unless its manifest says `true`, so it keeps its recorded fingerprints.
The controller's reads at the cut and the files' writes in the recovery boot are in every control
transcript of a run with a power cut of a test that names such a file. A test that names none
sends the same commands as before.

### The run's faults (`guest.faults_file`)

With `guest.faults_file: true` every command gets `$HYDO_FAULTS`. The file has one line for
every fault that the host controller made so far in the run, and one for every end of a fault.
A line is a kind, a target and `<field>=<value>` words:

```text
power-loss prometheus boot=1 step=12 wall_before_ms=1795392037597 up_before_ms=40054 wall_after_ms=1795392037746 up_after_ms=40203
```

The fields:

- `boot`: 1 for the first boot, 2 for the recovery boot after a power cut.
- Where the fault was made: `step=<n>` (before workload step n), `timer_ms` (a timed fault, after
  that many ms of the step), `reaction=<token>` (an `A=` reaction), or `at=end` (the heal).
- What it did: `change_ms` of a clock step, `offset_ms` and `drift_ppm` of a service's own clock,
  `file` and `how` of a corruption, `version` of an upgrade, `netem` of a network fault.
- `wall_before_ms`, `up_before_ms`, `wall_after_ms`, `up_after_ms`: the guest's realtime clock
  and its time since the boot (`/proc/uptime`) in ms, read just before and just after the fault.

The kinds are `kill`, `stop`, `restart`, `pause`, `resume`, `clock`, `power-loss`, `corrupt`,
`network`, `oneway`, `heal`, `link-cut`, `link-up`, `upgrade`, `rollback`, `remove`, `add` and
`cut`. A power cut carries the first boot's lines into the recovery boot's file. The cut's own
line comes last: its `before` times are the first boot's, its `after` times the recovery boot's.

The host prints each line on the console as `HYDO-FAULT <line>`, so a host-side check reads the
same list (`hydo_history::faults`). Faults of the engine's data disk (`disk=`), the protocol
faults of fakes and proxies (`H=`), freezes (`F=`) and BUGGIFY (`B=`) are not in the file. After
a reboot that the guest asked for, the new boot's file starts empty.

The key is off by default. With it on, the controller reads the guest's clocks around each fault
and writes the file, so every fingerprint and control transcript of the image changes. An image
without the key runs as before.

### Service logs of a failed run (`guest.violation_logs`)

With `guest.violation_logs: true`, a run whose verdict is not OK keeps the end of each service's
log in its directory: `logs/<service>.log`, the last 16 KiB, with a first line that says how many
bytes were left out (Milestone 428). The crash behind a violation can then be read without a
replay. A recovery boot's logs are `logs/recovery-<service>.log`. The host controller reads the
logs after the verdict, so the reads change the fingerprint and the control transcript of every
run that fails. A run that passes sends no more commands.

The key is on by default for an image built at the fingerprint epoch 8 or later, and
`guest.violation_logs: false` turns it off. With `errors:` the error-log scan already reads each
covered service's whole log before the verdict, and the run keeps the end of those logs in
`logs/` too, with or without the key.

A long log keeps its start too (Milestone 558, tentative number). The end alone can lose the
lines that matter. The queue worker of OpnForm wrote 826 KB of telemetry's DNS errors after its
failed jobs, and the kept end held none of the jobs. From the fingerprint epoch 12 the host
controller also reads the first 8 KiB of a log longer than 16 KiB. A busybox `awk` in the guest
then prints the lines between the start and the end that name an error, at most 3,000 bytes. The
words are `error`, `exception`, `fatal`, `fail`, `panic`, `refused`, `timeout` and others, and a
line that repeats another but for its numbers comes once. The kept file is then the start, a line that says how many
bytes were left out, the error lines among them, a line `[hydo: the log's end:]`, and the end. A
log that the error-log scan read whole keeps the same parts at every epoch, with the error lines
taken on the host. The new reads change the fingerprint and the control transcript of a failed
run at the epoch 12, so an image of an earlier epoch keeps only the end.

### Name lookups (`guest.resolv_conf`)

The guest has no DNS server. Docker gives each container one, which answers at once for a name
it does not know. Without it, musl's resolver (Alpine images) sends its query to 127.0.0.1,
where nobody answers, and waits 5 s for each name that `/etc/hosts` lacks. RabbitMQ's Erlang
looked a name up in every AMQP handshake, so each handshake took 5 s, and Celery's broker
timeout of 4 s failed (the Plane onboarding, Milestone 431).

With `guest.resolv_conf: true`, hydo writes `/etc/resolv.conf` into the guest's root (unless the
project gives one) and into every image service's root, over the image's own:

```text
options timeout:0 attempts:1
```

A lookup of a name that `/etc/hosts` lacks then fails at once. musl returns the error it returned
after 5 s before (`EAI_AGAIN`). glibc and Go waited for less than a second already, because they
learn at once that nobody listens on 127.0.0.1's port 53. A service that mounts its own
`/etc/resolv.conf` keeps it. The key is on by default for an image built at the fingerprint
epoch 8 or later, because the file is in the image. `guest.resolv_conf: false` turns it off.

From the fingerprint epoch 11 the file also names a nameserver, as every container's file does
(Milestone 552, tentative number):

```text
nameserver 127.0.0.11
options timeout:0 attempts:1
```

`127.0.0.11` is the address of Docker's DNS server on a Compose network. In the guest nothing
answers there, so a missing name still fails at once. Some resolvers stop at their start when
the file names no server. PgBouncer's resolver (libevent) logged `evdns_base_new failed` and
then crashed in Svix's Compose setup.

### The guest's own host name (`guest.hosts_own_name`)

The guest has one host name, which every service shares: `hvm` on the Mac engine, and `(none)` on
hvx and KVM. Docker writes each container's host name into the container's `/etc/hosts`, and
programs expect to find it there. Kafka's broker looks it up for a listener without an address
(`PLAINTEXT://:9092`) and stops at its start without it:

```text
java.net.UnknownHostException: hvm: hvm: Try again
```

`hydo compose` and `hydo k8s` write this line into the manifest's own `/etc/hosts`
(`root.text`), so an import runs on every engine:

```text
127.0.1.1 hvm (none)
```

The address is a loopback address, as Debian gives a machine's own name, so it answers in the
guest and in every service's network namespace. `hydo build --check` warns when a manifest's own
`/etc/hosts` lacks the host name of the engine it builds for. With `guest.hosts_own_name: true`,
hydo adds the line `127.0.1.1 <host name>` to the `/etc/hosts` that hydo writes: the guest's own
when the manifest gives none, and each image service's. hydo never changes an `/etc/hosts` of
`root.text`. The key is on by default for an image built at the fingerprint epoch 9 or later,
because the files are in the image. `guest.hosts_own_name: false` turns it off.

### Readiness checks as the service's user (`guest.ready_as_user`)

A readiness check such as `hydo-oci mq rabbitmq-diagnostics ping` runs inside the service's root.
Without the key it runs as root, while Docker runs a healthcheck as the container's user. RabbitMQ's
first check then made the Erlang cookie as root before the server did, and the server, which
runs as the user `rabbitmq`, stopped with `eacces` (the Plane onboarding, Milestone 431).

With `guest.ready_as_user: true`, the host controller exports `HYDO_PROBE=<service>` in each
readiness check, and the service's `hydo-oci` helper runs a command of its own service's check as
the service's user (`user:`, or the image's `User`), with busybox `chpst`. A check of another
service, setup commands, the workload and the checks still run `hydo-oci` as root. The key is on by
default for an image built at the fingerprint epoch 8 or later, because the helper is in the image
and the variable is in guest RAM. `guest.ready_as_user: false` turns it off.

An image whose user is root and whose entrypoint drops to another user, as RabbitMQ's,
PostgreSQL's and Redis's official images do, still has its checks run as root: Docker does the
same, and only the healthcheck's interval lets the server start first there. Give such a service
`user:` (Docker's `--user`), for example `user: rabbitmq`. The entrypoint then starts as that user,
and the check runs as it too. A volume of the service must then belong to that user, which a
`setup:` with `chown` does.

### Reboots (`guest.reboot`)

With `guest.reboot: true` a guest program asks for a reboot with one console line, `HYDO-REBOOT`,
optionally followed by a space and a reason, and then waits to be stopped:

```sh
printf 'HYDO-REBOOT health check failed\n' > /dev/console
```

hydo then shuts the guest down cleanly. It sends SIGTERM to the workload and every service, and
SIGKILL 2 s of guest time later. It runs `sync` and flushes the cache of every disk. Then it
starts a new boot of the same machine from the snapshot S0, with the disks' bytes, the clock, and
the run's `$HYDO_ACKED` and `$HYDO_OUTCOMES`. Every service starts again, its `setup:` included.

With the key, each workload step is its own call of `workload.run`. A reboot during a step ends
that step, and the run goes on with the next step in the new boot. A reboot during the workload's
retry goes on with the end of the run. A reboot in a recovery boot after a power cut gives a new
recovery boot. A reboot ends every fault that began before it; the faults of later steps apply as
usual. A run takes at most 64 reboots. `cf=`, `U=`, test compositions, `perf:`, `fakes:`,
`proxies:` and `emulators:` are refused with the key. Each boot's agent console is
`<tag>.boot<n>.log`, and each boot's control transcript is `control.reboot<n>.jsonl`. The design
is docs/design/devices.md.

### Added disks (`guest.disks`)

`guest.disks` adds up to 4 disks beside the main one, on the Mac and KVM engines. The guest sees
them as `/dev/vdb`, `/dev/vdc` and so on, in the manifest's order, empty at the first boot. Each
has a `name`, a `size_mib` (1 to 4096) and a `cache`:

- `volatile` (the default): a write waits in the disk's own cache until the guest flushes that
  disk; a power cut loses it, whatever the schedule's `disk=` says.
- `none`: every write is durable when the disk completes it, as on a NOR flash chip.

A flush of one disk leaves the other disks' caches as they were. The schedule's `disk=` faults
apply to the main disk only, and `G=` and `L=` act on a service's storage on the main disk. The
hvx engine refuses an image with added disks before any VM: its block device is in the kernel
module, which has one. The example is `hydo/onboard/examples/swupdate/hydo-devices.yaml`.

### The CPU's caches (`guest.cpu_cache`)

Without the cache leaves the guest's CPUID describes no caches: leaf 2 has no descriptors, leaf 4
is empty and the highest extended leaf is 0x80000001 (on the KVM engine leaf 0x80000006 is zero).
Most programs then use their own defaults. The glibc 2.28 of Red Hat Enterprise Linux 8 and its
rebuilds (AlmaLinux 8, Rocky Linux 8, CentOS 8, UBI 8) does not: it takes 0 as its threshold for
non-temporal copies. With `guest.cpu: v3` its AVX `memcpy` then fails at once, and the programs of
such an image end with a segfault in `libc-2.28.so`. At v2 it uses another copy, which works.
Measured on hvx with AlmaLinux 8.10: a Python copy test crashes at v3 and passes at v2.

`guest.cpu_cache` makes CPUID describe one fixed cache hierarchy, the same on every host and on the
hvx and KVM engines. It is on by default for images built at fingerprint epoch 2 and later
(Milestone 204); `guest.cpu_cache: false` turns it off. An image built before epoch 2 runs without
the leaves unless its manifest says `true`, so it keeps its recorded fingerprints:

| leaf | answer |
|---|---|
| 2 | EAX `0x0000ff01`: one round with the descriptor 0xff ("read leaf 4") |
| 4, sub-leaf 0 | L1 data cache, 32 KiB, 8-way, 64-byte lines |
| 4, sub-leaf 1 | L1 instruction cache, 32 KiB, 8-way, 64-byte lines |
| 4, sub-leaf 2 | L2 cache, 256 KiB, 4-way, 64-byte lines |
| 4, sub-leaf 3 | L3 cache, 8 MiB, 16-way, 64-byte lines, inclusive |
| 4, sub-leaf 4 and above | zero (the end of the list) |
| 0x80000000 | the highest extended leaf is 0x80000006 (hvx; KVM's is 0x80000008 already) |
| 0x80000006 | ECX `0x01004040`: the L2 again (256 KiB, 4-way, 64-byte lines) |

With several vCPUs on hvx (`HVX_VM_SMP_BOOT`), every sub-leaf of leaf 4 also counts the vCPUs as
cores of one package, and the L3 is shared by all of them. The key changes what the guest sees,
so an image with it boots differently from the same image without it. It was opt-in from
Milestone 203 until the fingerprint epoch 2 made it the default; what an absent key means is
taken from the epoch in the image's record (`/etc/hydo/image.json`). It is an x86_64 key; the Mac
engine's arm64 guests ignore it. `hydo-build` warns when an image service has the Red Hat family's
glibc 2.28 (`/usr/lib64/libc-2.28.so` and `/etc/redhat-release`) and the manifest has `guest.cpu:
v3` with `guest.cpu_cache: false`.

On hvx the key needs a kernel module that knows it (`HVX_VM_CPU_CACHE`, Milestone 203). A run on
an older module stops before the boot with "this hvx.ko ... does not give" the cache leaves. Load
a module built from this hydo with `hydo module install`.

### The guest kernel for containers (`guest.kernel: containers`)

The Mac and KVM engines boot small guest kernels, built from a short list of options. They lack
what a container runtime needs: the namespaces, seccomp, the memory and pids controllers of
cgroup v2, overlayfs, connection tracking and NAT. `guest.kernel: containers` (Milestone 256)
gives an image a variant of the guest kernel with these options, all built in, so that
containerd, runc and Kubernetes (k3s) run in the guest:

| needed for | options |
|---|---|
| containers | the UTS, IPC, PID and user namespaces, seccomp, POSIX message queues, keys |
| container limits (cgroup v2) | the memory and pids controllers, BPF device filters (cpuset too, except on the KVM engine's one-vCPU kernel) |
| image layers | overlayfs |
| the pod network | dummy interfaces, VXLAN, bridged traffic through iptables |
| Service addresses | connection tracking, NAT, the iptables tables and matches, nftables, IPv6 tables |
| network policies | ipsets |

What the key means on each engine:

- **The Mac engine** boots `Image-explore-containers`. It also has the service networks' options,
  so it serves `network: bridge` too. The image's record (`/etc/hydo/image.json`) names it by
  sha256, as for every kernel.
- **The KVM engine** boots `bzImage-kvm-containers`, or `bzImage-kvm-smp-containers` with
  `--vcpus N`. The record names hvx's kernel and the variant (`kernel_variant`), and the engine
  picks its build of the variant by both.
- **hvx** boots its one kernel, which has all these options already, the network ones as modules.
  The key changes nothing there. An image for hvx that needs those modules carries them and loads
  them itself (the example `hydo/onboard/examples/k3s-lease` does this).

The key is opt-in: an image without it gets the same bytes and fingerprints as before, and the
fingerprint epoch does not change. An image with it has other bytes (its record names the
variant) and its own fingerprints. The variant has no pressure accounting (`CONFIG_PSI`), whose
averages a timer updates. The example `hydo/onboard/examples/k3s-lease/containers` has the key,
and its `probe.yaml` checks these options with runc, iptables and ipset. On the Mac and KVM
engines k3s itself stops with `ERROR boot: SPIN`, in a loop without VM exits that the engines
cannot interrupt. On KVM with one vCPU it stops earlier, because k3s needs the cpuset
controller. The measurements are in `hydo/onboard/examples/k3s-lease/RESULTS.md`. With
`guest.branch_tick` (the next section) k3s runs on the KVM engine of an Intel host.

### The root on the disk (`guest.root`)

The Mac engine boots an arm64 image whose whole root file system is the initramfs, which the
guest kernel unpacks into guest RAM. That costs RAM for every byte of the root: a root of
gigabytes, such as the Playwright image of `browser:` (about 2.4 GB of files), does not fit.
`guest.root: disk` (Milestone 284) puts the root on the image's disk instead, as the x86_64
images always have it:

- `hydo build` makes a read-only ext4 file system of the root in the disk's first partition. The
  data file system stays the second partition, `/dev/vda2`.
- The initramfs holds only busybox, a small `/init`, and copies of the files under `/etc/hydo`
  that the host reads. `/init` mounts `/dev/vda1` read-only and hands PID 1 to the agent there
  (`switch_root`). The guest kernel does not change.
- On a Mac, the ext4 file system is made in a short helper VM, which formats it with the release's
  mke2fs and unpacks the root into it with busybox. The build needs free disk of about three
  times the root while it runs.

`memory` keeps the root in the initramfs. Without the key the root is on the disk for an image
with `browser:`, and in memory for every other image, so every image built before keeps its bytes
and its fingerprints. The x86_64 engines ignore the key: their root is always on the disk.

A disk fault (`disk=ioerr`, `disk=lying`) can also hit a read of the root on the disk, as on the
x86_64 engines. Files the guest has read once come from its page cache.

### Loops without VM exits (`guest.branch_tick`)

The Mac and KVM engines measure the guest's time in VM exits and deliver interrupts at exits. A
loop that makes no exit gets no timer interrupt, so the guest kernel never preempts it. A loop
that waits for another thread then waits forever, and the run ends as `ERROR boot: SPIN`. The
engines resolve loops that return to the same machine state. They cannot resolve a loop whose
memory changes in every pass, such as Go's `select` on a closed channel in kine, k3s's storage
layer.

With `guest.branch_tick: true` (Milestone 274) the KVM engine counts the guest's retired
conditional branches in user mode with a host performance counter. After 2^26 of them without
an exit, the engine stops the vCPU right after the branch that makes that count. The clock then
jumps to its next event and the interrupt is delivered there, as at an idle HLT. The point
depends on the guest alone, so a run repeats its fingerprint.

What the key needs and means on each engine:

- **The KVM engine** needs an Intel host whose counters count a guest: `perf_event_paranoid`
  2 or lower, and in a virtual machine a virtual PMU. Of GitHub's runners only the Xeon 6975P-C
  hosts have one. Elsewhere the engine stops before the boot and says why.
- **The Mac engine** has no counter of the guest's branches, and refuses the image before any VM.
- **hvx** ignores the key: its PMU branch clock interrupts such loops already.

The key is opt-in. An image without it gets the same bytes and fingerprints as before. An image
with it records the period in `/etc/hydo/branch-tick` and has its own fingerprints. The design
and the measurements are in `docs/design/exit-free-loops.md`.

### Programs that time their own work (`guest.clock_jitter`, `guest.work_clock`)

hydo's engines move the guest's clock by fixed steps. hvx moves it at each read of the TSC (the
CPU's time-stamp counter) and at each counted exit. The KVM engine moves it by 2.5 µs at each VM
exit. Two kinds of programs fail under such a clock:

- **Entropy sources that time short work.** Go's FIPS mode (`GODEBUG=fips140=on`) and AWS-LC
  (Rust's `aws-lc-rs`; recent versions also without its `fips` feature) time short pieces of work
  and test the differences. Every difference is the same, so the test fails and the program stops at its
  start.
- **Programs that measure their own speed.** Syncthing hashes data between two reads of the
  clock for 150 ms of its own time at every start. On KVM the computing makes no exit, so the
  clock barely moves, and the start takes hours.

`guest.clock_jitter: true` (Milestone 454) moves the clock by a seeded amount at each read, before
the read's own step. The amount is 0 to 1,023 units of the TSC (up to 640 ns) on hvx and 0 to
1,023 ns on KVM. It is a hash of a fixed key, the vCPU, and on hvx the vCPU's count of reads, on
KVM the clock itself. So a schedule gives the same amounts and the same fingerprint in every run,
and a restored snapshot reads the same values. Go's and AWS-LC's FIPS modes start with it (the
example `fips-entropy`). hvx needs a module of Milestone 454 or later (`HVX_VM_TSC_JITTER`); an
older module stops the run before the boot and says so.

On the Mac engine (Milestone 481, tentative number) every read of the guest's clock is a read of
the counter `CNTPCT_EL0`, which stops the guest. The guest kernel reads only that counter, and it
answers user space's reads of `CNTVCT_EL0` with it. With the key each read first moves the
counter by 0 to 63 ticks of its 24 MHz (up to 2.6 µs). The amount is a hash of a fixed key and the
count of reads before it. The count is in the snapshot. Recent AWS-LC needs it also outside FIPS mode:
rustls' default provider `aws-lc-rs` seeds AWS-LC's random generator from CPU jitter and stops
with SIGABRT when the jitter source's tests fail (the example `rustls-entropy`).

`guest.work_clock: true` (Milestone 454) makes the KVM engine's clock also move 2 ns for each
conditional branch in user mode that the vCPU retired since its last exit. The engine counts them
with the counter of `guest.branch_tick`, so the key needs the same host: an Intel CPU whose
counters count a guest. On a host without one the engine stops before the boot and says why. hvx
ignores the key, because its PMU branch clock already moves the clock by 2 ms every 2^20
branches.

Both keys are opt-in. An image without them gets the same bytes and fingerprints as before. An
image with them records them in `/etc/hydo/clock-jitter` and `/etc/hydo/work-clock` and has its
own fingerprints. arm64 images ignore `guest.work_clock`.

`hydo build --check` names the programs that gather entropy from the clock in a manifest without
`guest.clock_jitter: true` (Milestone 489, tentative number). It reads each program of
`root.files` and each image service's program in its image's layers, without unpacking them, and
keeps the answer for the image in the build folder. `hydo onboard --auto` and `hydo compose` set
the key, with a comment that names the program, in a manifest that they write. They never change
an existing manifest.

### The cgroup2 mount (`guest.cgroup2`)

A container runtime mounts the cgroup2 file system on `/sys/fs/cgroup` before it starts a
program. Some programs size themselves from it at start: they read `/proc/self/cgroup`, then their
limits in `/sys/fs/cgroup`. Linux writes the `0::/` line of `/proc/self/cgroup` only after a
cgroup2 file system is mounted somewhere, so in a guest without the mount the file is empty.
Seastar programs (Redpanda, ScyllaDB) and Dragonfly then exit at start.

From the fingerprint epoch 4 (Milestone 283) hydo mounts cgroup2 on `/sys/fs/cgroup` at the
start of every boot, before any service starts. A recovery boot after a power cut and a boot
after a reboot have it too. `guest.cgroup2: false` turns it off. An image built before epoch 4
runs without the mount unless its manifest says `true`, so it keeps its recorded fingerprints. A
`setup:` that mounts cgroup2 itself still works when it checks first, as in `grep -q cgroup2
/proc/mounts || mount -t cgroup2 none /sys/fs/cgroup`.

Who sees what:

- The workload, the checks and a service that runs in the guest's own root see the mount, also
  with `network: bridge`, because a service's network namespace shares the guest's mounts.
- An image service (`image:`) runs in the image's root. From the fingerprint epoch 5
  (Milestone 338) the root gets `/sys` by a recursive bind, so its programs find the cgroup2
  files under `/sys/fs/cgroup` too. An image built before gets `/sys` by a bind that leaves the
  mount out: its programs read the `0::/` line, which is what Seastar and Dragonfly need, and
  find no files under `/sys/fs/cgroup`.
- hydo sets no limits. Every process is in the root cgroup, which has no `memory.max` or
  `cpu.max`, so a program that looks for its limits finds none and uses the guest's memory and
  CPUs.

A pause of threads (`P=workload/<thread>@...`, "Pause threads of the workload" in `hydo guide
faults`) uses the same mount. When the guest kernel has no cgroup2, the boot goes on without the
mount, and the run's log says so. Every engine's guest kernel for an epoch-4 image has cgroup2.

### I/O accounting (`guest.proc_io`)

Linux counts each process's reads and writes in `/proc/<pid>/io`: the bytes and calls of
`read` and `write`, and the bytes the process made the block layer read and write. Some programs
read the file at start. brpc, which Typesense bundles, reads `/proc/self/io` in a static
initializer, and Typesense 30.2 stops with SIGSEGV when the file is missing. VictoriaMetrics'
`metrics` package, psutil's `io_counters()`, and the process statistics of Apache Doris, Apache
Impala, Dovecot and cyrus-imapd read it too.

From the fingerprint epoch 7 (Milestone 376) the Mac and KVM engines boot an image with guest
kernels that have the file (`CONFIG_TASKSTATS`, `CONFIG_TASK_XACCT` and
`CONFIG_TASK_IO_ACCOUNTING`). The counters count the guest's own work, so they are the same in
every run of a schedule. hvx's guest kernel has always had the file, and nothing changes there.

An image built before epoch 7 keeps the kernels it was built for, without the file, so it keeps
its recorded fingerprints. A new kernel moves every fingerprint of an image, so `guest.proc_io:
false` is there for a project that keeps comparing fingerprints with runs of epoch 6: the image
then boots the kernels of epoch 6 (the image's record says `"proc_io": false`). `true` is the
default and changes nothing.

### The guest's timer tick on hvx (`guest.exact_tick`)

hvx gives the guest a virtual TSC, a time-stamp counter of 1.6 GHz that counts the guest's work:
its branches and its exits to the engine. Without a word on the command line, the guest kernel
finds this TSC unstable at boot and keeps time with its `refined-jiffies` clock. That clock
counts each timer tick as 999,848 ns, while each next tick is set 1,000,000 ns after the one
before. The difference adds up: after t seconds of uptime the next tick is due 1 ms plus
0.152 ms for each second of t ahead on the virtual TSC.

An idle guest does not notice, because hvx moves the virtual TSC to the next timer when the guest
waits. A guest whose CPU stays busy has to run through that virtual time to reach each tick. Late
in a long run the guest's clock then nearly stops, and every timeout in the guest waits with it:
a command's `timeout`, the step's timer, a client's deadline. The run ends at the engine's limit
of 900 s of host time as `TIMEOUT workload`. A probe ran fixed CPU work every minute. During the
work the guest's clock moved 8 % of the virtual TSC after 1 minute of uptime, and 1 % after 10
minutes.

`guest.exact_tick: true` makes hvx boot the guest kernel with its TSC as the clock:

- The kernel gets `tsc=reliable`, which turns the clocksource watchdog off. The guest's clocks
  are then the virtual TSC. In the probe `CLOCK_MONOTONIC` and `CLOCK_REALTIME` moved 1.000003 s
  for each second of the TSC, at every uptime. The kernel runs its timers in high-resolution
  mode.
- The virtual TSC moves in steps of 1 µs instead of 41 µs. hvx moves it by one step at each read
  of the TSC and at each exit while a timer is armed. So a clock read costs the guest 2 µs of its
  time, and a program sees its clocks in steps of 2 µs.

The key is on by default for an x86_64 image built at the fingerprint epoch 5 or later (Milestone
323). An image built earlier boots as it did, and `false` turns it off. An image built with
Milestone 319's key records `jiffies` in `/etc/hydo/exact-tick` and boots with
`clocksource=jiffies`. Its ticks count 1 ms each. But a busy guest's clock runs at 0.44 of the
virtual TSC, and it reads in steps of 1 ms.

- In the ClickHouse example, two threads of a ClickHouse Keeper kept the CPU busy after the
  Keepers lost their quorum. Without the key the guest's clock ran about 1.2 s in 100 s of host
  time, and seven runs ended at the 900 s limit. With it, that schedule ended with its
  `VIOLATION` verdict in 457 s of host time, twice with one fingerprint.
- `tsc=reliable` alone keeps the step of 41 µs, and a read then costs 82 µs of the guest's time.
  ClickHouse reads its clocks often enough that its start passed its readiness deadline of
  300 s, and the run ended `ERROR service start`.
- An image with the key records `tsc` in `/etc/hydo/exact-tick` and has its own fingerprints.
  The Mac and KVM engines ignore the key: their guest kernels read one counter for the clock and
  for the timer, so they have no such gap.

### Link faults (a network fault between two named services)

`N=` and `O=` on a service act on its `port:`, i.e. on traffic from every client to that service.
A replicated system also needs faults on the link between two members, leaving the others
connected (a partition). For that, give each member an `addr:`: its own loopback address
(`127.x.y.z`, not `127.0.0.1`, unique). Then a fault token may name a **link**:

- `N=a-b@<from>-<to>:<netem>`: netem on every packet between `a`'s and `b`'s addresses, both ways;
- `N=a-*@...`: the same between `a` and every other service with an `addr:` (isolates `a`);
- `O=a-b@...:req:<netem>` / `:resp:` : only the packets from `a` to `b` / from `b` to `a`.

hydo matches on the IP source and destination (tc u32 on `lo`), so the packets must carry
the members' addresses at both ends: each member listens on its `addr:` and its **outgoing**
connections must leave from it too. On loopback the kernel picks `127.0.0.1` as the source unless
the program binds its dialer or the routing says otherwise; `examples/etcd/hydo.yaml` shows a
recipe that needs no change to the program: run each member as its own user and add a policy
routing rule per uid (`ip rule add uidrange …`, a table whose `local 127.0.0.0/8` route has
`src <addr>`). Clients that connect from `127.0.0.1` are not touched by a link fault.

With two or more services that have `addr:`, `hydo explore` adds every pair
`a-b`, and with three or more every `a-*`, to the targets its network and one-way faults pick
from. The host controller sets the links' filters up (until M136 the shell extension
`hydo-init-links.sh` did, copied into images of manifests with an `addr:`). `--arch arm64` builds such a manifest for the second guest
kernel (policy routing for the per-user source routes; see "On the Mac: the second guest kernel").

On one shared loopback network a program's outgoing connections leave from `127.0.0.1` unless it
is made to do otherwise, so most programs need the uid recipe above before a link fault touches
them. `network: bridge` (next section) removes that condition: every service's packets carry its
own address because the service has nothing else.

### Groups of services and partitions (`groups:`)

A cluster's nodes are often faulted together: all of them at once, a majority, the current
leader, or two halves that cannot reach each other. `groups:` names such a set of services, and
the fault tokens `K=`, `P=`, `X=` and `N=` take the group as their target (Milestone 195).

```yaml
groups:
  - name: nodes                 # [a-z][a-z0-9_]*, the name the tokens use
    services: [n1, n2, n3]      # services of this manifest, each once; the order counts
    primary: |                  # optional: prints the current leader's service name
      for n in n1 n2 n3; do
        l=$(timeout 3 wget -q -T 2 -O - "http://$n:8222/jsz" | sed -n 's/.*"leader": *"\([a-z0-9_]*\)".*/\1/p')
        if [ -n "$l" ]; then echo "$l"; exit 0; fi
      done
      exit 1
    restart: together           # optional (Milestone 374): one-by-one (the default) or together
    links: all                  # optional (Milestone 374): depends_on (the default) or all
    remove: rqc member-remove "$HYDO_MEMBER"   # optional (Milestone 401): the system's own removal of one member
    add: rqc member-add "$HYDO_MEMBER"         # optional (Milestone 401, needs remove:): adds it again
```

A manifest may have a second top-level `groups:` list, for example a group that a person adds
below the text that `hydo compose` wrote (Milestone 556, tentative number). The two lists become
one. A group of the second list with the name or the services of a group of the first takes the
first one's place and keeps the first one's keys that it lacks, such as `links: all`. Before, the
build stopped with `hydo.yaml:165: duplicate key groups`.

`K=`, `P=` and `X=` take a list or a selector in place of the service:

| target | the services it acts on |
|---|---|
| `n1,n3` | every service of the list |
| `nodes.all` | every member |
| `nodes.majority[.<i>]` | floor(n/2)+1 members |
| `nodes.minority[.<i>]` | floor(n/2) members |
| `nodes.one[.<i>]` | one member |
| `nodes.primary` | the member that `primary:` prints when the fault starts |

The selectors `one`, `minority` and `majority` choose a subset of the members. hydo counts the
subsets of that size in the lexicographic order of the members' positions in `services:`. `<i>`
is the subset's number modulo the number of subsets, and 0 when it is not written. So
`nodes.majority.2` of three members is `n2,n3`, in every run.

`primary` runs the group's `primary:` command in the guest before the fault's step. The command
prints the service name of the current primary on its first line and exits 0. hydo asks it up to
30 times, one second of guest time apart, so that the wait covers an election after a kill of
the primary. If no answer names a member, the run ends with `HYDO-ORACLE: ERROR <group>.primary:
the group's primary: command named no member`, and the message names the likely cause: no
primary for that long, or a first line that is no member's name (a node id or an address instead
of the service's name).

`restart:` says how the members come back after a fault killed two or more of them. With
`one-by-one`, the default, hydo starts each killed member and waits for its readiness check
before it starts the next. A member whose readiness needs a quorum then never gets ready: a
RabbitMQ node that restarts with data opens AMQP only after its peers answer. With `together`,
hydo starts the setup and the process of every killed member first, and then runs each one's
readiness check in the order of `services:`. A check that fails ends the run with `HYDO-ORACLE:
ERROR <service> restart failed`, as before. It acts at the end of a `K=` whose services are all
members of the group, and in the heal's restart pass after the faults, for the members that are
down then (kills of `X=` and of reactions among them). The restarts of `G=` and `L=` stay one by
one. Without the key the members restart one by one; a member that does not come back alone
while other members of its group are down is stopped, and the members that are down start
again together (section "Starting services together").

`links:` says which links between the members the explorer cuts with `network: bridge`. With
`depends_on`, the default, it draws a link fault only between two services where one names the
other in `depends_on`, as for every service. The nodes of a cluster talk to each other although
none names another there, so their links got no fault: Garnet's six nodes, imported from Compose,
had none. With `all` the explorer counts every two members as linked. On one loopback network
every two services with `addr:` are linked anyway. `hydo compose` writes a group with `links:
all` for the services of one image that run one command (the nodes of one cluster), named after
the image, and prints a line that names them. A converted Kubernetes StatefulSet's group gets
the key too.

The host controller writes each resolution to the guest's log and to the control transcript,
for example `K: nodes.primary = n2`. The schedule keeps the selector's text, and the transcript
records which services the selector meant in that run. `hydo repro --transcript` replays the
same services.

`N=` takes a partition in place of the link:

| target | the links it cuts, in both directions unless stated |
|---|---|
| `n1/n2,n3` | every link between two components (components separated by `/`, members by `,`) |
| `nodes.halves[.<i>]` | the i-th subset of floor(n/2) members against the other members |
| `nodes.isolate[.<i>]` | the i-th member against the other members |
| `nodes.primary` | the primary against the other members |
| `nodes.bridge[.<i>]` | the i-th member is the bridge. The other members, in their order, form a first half of floor((n-1)/2) members and a second half. The halves cannot reach each other; the bridge reaches both |
| `nodes.ring` | one way: each member hears itself and the next floor(n/2) members around the list, so every member hears a majority and no two hear the same majority |

A partition needs `addr:` on every service it names, as a link fault does. With
`network: bridge` hydo puts the filters on the receiving service's veth; on one loopback network
it puts them on `lo`. The fault starts before step `<from>` and is lifted before step `<to>`,
or at the end of the workload, with the queue drained as for every network fault. The guest's
log shows the links, for example
`PARTITION nodes.ring (n3>n1 n1>n2 n2>n3): netem loss 100% on -:hv-n1 -:hv-n2 -:hv-n3`.
`O=` does not take a partition.

hydo refuses a target before the run when it names a group, a member, or a primary probe that the
image does not have. The message names the groups that the image has. hydo also refuses a group
that is too small for its selector or shape. A ring and a bridge need 3 members. Halves and an
isolation need 2.

`hydo explore --cluster-faults` draws these targets for a manifest with `groups:`. The draws
come from their own random stream, so a seed without the option gives the schedule it gave
before. In 50% of the schedules a kill takes a group selector, in 30% a pause does, and in 50%
a partition shape replaces the schedule's network fault. The shrinker moves a selector towards
one member (`nodes.majority` becomes `nodes.one`, then the member itself), a list towards fewer
services, and a shape towards `isolate`.

`hydo/onboard/examples/nats-jetstream/hydo/hydo-groups.yaml` declares the three NATS nodes as
the group `nodes`; its `primary:` command asks the JetStream meta leader.

**Membership changes (`remove:`, `add:`, `J=`, Milestone 401).** An operator removes a node that
failed from its cluster, and adds it again or a new one later: rqlite's `DELETE /remove`,
`etcdctl member remove`, a `CLUSTER FORGET`. A system's bugs in that path show only when a
removal meets other faults, such as a node removed while it is down. `remove:` names the
system's own command that removes one member, and `add:` the one that adds it again. hydo runs
them in the guest's own namespace, as it runs `primary:`, with the member's service name in
`$HYDO_MEMBER`, its `addr:` in `$HYDO_MEMBER_ADDR` and the group's name in `$HYDO_GROUP`, for at
most 120 s of guest time each.

`J=<target>@<at>` runs `remove:` once for each member of the target before step `at`, after the
step's kills, restarts, power losses and file damage, so `L=n2@20+5 J=n2@22` removes `n2` while
it is down. `J=<target>@<at>+<back>` also runs `add:` for the same members before step
`at+back`. Without `+<back>` hydo adds nothing: the member comes back only as the system brings
it back, for example by joining again with its own start flags. The target is a member, a list,
or a selector of the group, as for `K=`. A member of a list belongs to the first group with
`remove:` that has it. The guest's log and the control transcript name each change and the
command's exit status, for example `REMOVED n2 from the group nodes before step 22 (remove: exit
0: n2 removed)`. A command that fails or runs out of time leaves the cluster as it left it, and
the run goes on: the checks judge what the cluster made of it. hydo refuses a `J=` before the run
when no group with `remove:` has its members, or when `+<back>` names a group without `add:`.

`hydo explore --cluster-faults` draws `J=` for a group with `remove:`, from a stream of its own,
so a manifest without the key gives the schedules it gave before. 40% of the schedules remove a
member. Half of those aim at a member that the schedule has down then (a `K=` or an `L=` of one
member, or a reaction's kill, graceful stop or power loss of it), at one of the last five steps
of its down time: an operator removes the node that failed, and its machine comes back soon
after. The others take `<group>.one[.<i>]` or
`<group>.primary` at a drawn step. With `add:`, half of the removals add the member again 1 to 4
steps later. The shrinker removes `J=`, drops its `+<back>`, and moves a selector towards one
member. `hydo/onboard/examples/rqlite/faults/hydo.yaml` gives rqlite's three nodes `remove:`.

### Values that steer the explorer (`steer:`)

`steer:` names a number in the guest's console lines that says how close a run came to
failing. `hydo explore --steer <id>` keeps the schedules whose runs came closest and spends half
of its schedules on small changes to them (docs/design/steered-search.md). The steered search is
experimental: on the one system it was measured on, it found the failure later than the plain
exploration (a median of 118 schedules against 72).

```yaml
steer:
  - id: queue_len                                  # [a-z][a-z0-9_.-]*: what --steer takes
    match: 'ShardUpdateQueueInfo \{ length: (\d+)'  # Rust regex syntax, over each console line
    goal: min                                      # min (default): smaller is closer; max
    description: the test fails when the queue is empty when it looks
```

The first capture group is the number (the whole match without a group). A run's value is the
best match of all its console lines and its verdict line. A program that uses the Rust SDK
reports the number with `hydo_assert::minimize` or `maximize` instead, and needs no entry
(hydo/ASSERTIONS.md, "Steered values"). `--steer-match REGEX` gives a pattern for an image
whose manifest has no entry. The key changes nothing in the guest: an image of a manifest
without it has the same bytes as before.

### Performance tests (`perf:`)

`perf:` makes each run measure the work of its workload, for `hydo perf compare` (`hydo guide
workflow`, "Performance tests"). With `steps: true`, the default, the host controller runs each
workload step as its own workload call, with `HYDO_FROM` and `HYDO_TO` one step apart. It marks
each call's start and end in the control transcript. `hydo run` writes `perf` into
`result.json`:

- `workload` and `step <i>`: the engine's count between the marks. On hvx it is the guest's
  retired conditional branches (`branches`) and the guest clock's nanoseconds (`guest_ns`). On
  KVM and the Mac engine it is the VM exits (`exits`), which do not count CPU work.
- The workload's own numbers: each `<name> <value> [<unit>]` line it writes to `$HYDO_PERF`. The
  controller reads that file after the verdict.

```yaml
perf:
  steps: true        # false: the workload runs in one call, measured as `workload`
  threshold: 0.5     # percent; hydo perf compare reports a smaller change as no change
```

The key changes nothing in the guest's files. A run of an image with it sends other commands
than a run without it, so its fingerprints are its own. The example is
`hydo/onboard/examples/perf-kv`.

### State for comparisons (`services[].compare`)

`compare:` names a command that prints the state a service stored, such as a SQL query or a
scan of every key. `hydo compare-versions` compares that output between two versions of the
system (`hydo guide workflow`, "Does a new version behave the same"). The host controller runs
the command after the verdict, in the boot that gives the verdict. That boot is the run, or the
recovery boot after a power cut. It sends each line of the output to the host as a console note
`HYDO-STATE <service>: <line>`, and then `HYDO-STATE-END <service> rc=<status> lines=<n>
cut=<0|1>`. A run keeps at most 64 KiB of each service's output, and each line keeps at most
1,000 bytes.

```yaml
services:
  - name: redis
    cmd: /bin/redis-server /etc/redis.conf
    ready: /bin/redis-cli ping | grep -q PONG
    compare: |
      for k in $(/bin/redis-cli --scan --pattern 'k:*' | sort -t: -k2 -n); do
        echo "$k $(/bin/redis-cli GET $k)"
      done
```

Print the state in a fixed order, because the comparison is line by line. The command runs
after the checks, so it changes no verdict. A run of an image with the key sends more commands
than a run without it, so its fingerprints are its own. A run that ends in an error before its
checks prints no state.

### Function contracts (`contracts:`)

`contracts:` names programs whose sources carry `// hydo:` comments next to functions. `hydo
build` reads each program's debug information and writes the plan `<image>.contracts.json` next
to the image. The Mac and KVM engines then stop at every call of each contracted function. They
read the arguments at entry and the fields and the result at return, and change nothing in the
guest (docs/design/contracts.md).

```yaml
root:
  files:
    - {src: bin/ledger-rs, dst: /bin/ledger, mode: "0755"}
contracts:
  - program: /bin/ledger       # a dst of root.files; its src is read for the debug information
    sources: [rust/src]        # every .rs, .go, .c, .h, .cc and .cpp file in them is read
```

The comments, right before a function declaration:

```rust
// hydo: requires amount > 0
// hydo: ensures req_id > old(l.last_req) || l.balance == old(l.balance)
// hydo: ensures result == l.balance
// hydo: input amount in 1..=10_000
#[inline(never)]
fn apply(l: &mut Ledger, c: &mut Conn, req_id: u64, amount: u64) -> u64
```

A broken clause makes the run's verdict `VIOLATION [contract <function>] <clause> (<file>:<line>)`
and adds a finding of kind `contract` to `result.json`. Build the program with its debug
information (Rust: `debug = true` in the release profile; Go keeps it unless linked with
`-ldflags=-w`). hydo stops only at a function of its own: a function that the compiler copied
into its callers is listed by `hydo build` as not checked. An expression reads integers,
booleans, pointers, fields through pointers, strings, vectors and slices (`len(v)`, `v[i]`,
`s == "text"`), Rust's `Option` and `Result` (`is_some(o)`, `some(o)`, `is_ok(r)`, `ok(r)`,
`err(r)`), and Go's results after the first (`result.1`, or the result's name; `err == nil`).
It calls none of the program's code. Contracts run on the Mac and KVM engines, not on hvx. The
Mac engine stops at four functions of a program, the KVM engine at two that read their results
(three that do not, and one fewer in a position-independent program, which Rust's musl target
builds on x86_64 unless linked with `-C relocation-model=static`), and a larger plan is refused
before the run. A run
judges its first 100,000 calls, and the report says how many calls were not judged. The example
is `hydo/onboard/examples/contracts-ledger`; its `hydo-types.yaml` shows every type.

The same comments test one Rust function at a time, without an image: `hydo fuzz [CRATE_DIR]`
(Milestone 275, docs/design/function-fuzzing.md). It generates inputs that keep `requires` and
the `input` lines, calls the function on each in a copy of the crate, and judges each call by
`ensures`. A broken clause, a panic, or a call that does not return is shrunk to a small input,
which `--input` replays. An `input` line can narrow a field too: `input l.balance in
0..=1_000_000`. A property that needs a call, such as a round trip, is a function that returns
`bool` with `// hydo: ensures result`.

`hydo guide fuzz` has the `input` lines for lengths, characters and examples, the verdicts
`vacuous` and `too few inputs`, the `with T = i64` line for a generic function, and what is not
fuzzed (Milestones 280 and 282, docs/design/function-fuzzing-evaluation.md).

`error_paths: true` in a `contracts:` entry records which error-handling places of the program
ran in each run (Milestone 306, docs/design/error-paths.md). A place is the first line of a Go
`if err != nil` block, a Rust `Err` given back or matched, the error branch of a `?`, a failed
`unwrap()` or a panic, or a function whose name has `retry`, `recover` or `rollback`. The entry
needs no `// hydo:` comment. `// hydo: error path` adds the next line, and `// hydo: no error
path` removes the next line, block or function. The Mac engine records them without a change of
the run. `result.json` and `exploration.json` get `paths`, and `hydo report --paths` lists the
places that only runs with faults reached and the places never reached (`hydo guide
error-paths`).

`all_functions: true` in a `contracts:` entry records which functions of the program ran in each
run, and when (Milestone 394, docs/design/live-map.md). It watches every function with code of
its own in the program's debug information, those of the dependencies and the language's runtime
too, with a one-shot breakpoint at its first instruction. The Mac engine records them without a
change of the run. `result.json` gets `functions`: each function's first run, its workload step
range, and whether it ran before the schedule's first fault. `hydo explore --live` and `hydo
report --live` show them as a map of the program's code (`hydo guide error-paths`, section 6).

### Service networks (`network: bridge`)

```yaml
network: bridge          # default: loopback (one network shared by everything in the guest)
services:
  - name: api
    addr: 10.89.0.12     # required for every service: its address on the bridge
    port: 80
  - name: web
    addr: 10.89.0.13
    port: 80             # the same port as api: each service has its own network
```

Like Docker's bridge network, every service runs in its own network namespace:

- `lo` with `127.0.0.1` and `::1`, private to the service: `localhost` inside a service is that
  service, as inside a container. Two services may listen on the same port.
- `eth0` with the service's `addr:` (an address in `10.89.0.0/16` other than `10.89.0.1`, unique)
  and the MAC address `02:42:<addr in hex>`; the other end of its veth pair, `vh<i>`, is a port of
  the bridge `hydo0` in the guest's own namespace. IPv6 is off on the bridge and the veths (no
  router solicitations or duplicate-address checks on the wire); `lo` keeps `::1`.
- The bridge has `10.89.0.1/16`: the address of the guest's own namespace, where the workload,
  provisioning, the invariants and the fake outside world run. Their connections to a service
  come from `10.89.0.1`. There is no route anywhere else, so a connection to an outside address
  fails at once.
- `/etc/hosts`, when the manifest gives none, maps every service's name (and every fake's and
  proxy's) to its address, as Docker resolves service names.

#### Service names (`services[].aliases`)

A service's `name:` is `[a-z][a-z0-9_]*`, because it names shell variables and fault tokens
(`K=plane_db@3`, `P=plane_db@3-5`, where a `-` already has a meaning). A Compose name with a
hyphen, such as `plane-db`, keeps its spelling as an alias (Milestone 431):

```yaml
  - name: plane_db
    aliases: [plane-db]    # the default /etc/hosts: 10.89.0.11 plane_db plane-db
```

The aliases follow the service's name on its line of the default `/etc/hosts`. With `network:
loopback` they get a line of their own at the service's `addr:`, else at `127.0.0.1`. A manifest
that writes its own `/etc/hosts` (`root.text`) lists the names there, and `hydo build --check`
refuses `aliases:` beside it. A refused `name: plane-db` names the hydo name and the alias to
write. `hydo compose` maps such names by itself and says so in its notes.

#### Each service's own host name (`guest.service_hostnames`, `services[].hostname`)

Docker gives each container a host name of its own (`uname -n`), which resolves to the
container's address. Some cluster members send their peers their own host name, and the peers
then connect to it:

- a Kafka broker with a listener without an address (`PLAINTEXT://:9092`) and no advertised
  listener;
- an Erlang node such as RabbitMQ's, whose name is `rabbit@<host name>`;
- Cassandra, Elasticsearch, ZooKeeper and Consul members, and Java RMI.

With `guest.service_hostnames: true`, every service runs in a UTS namespace of its own. Its host
name is its `hostname:`, else its name, and the default `/etc/hosts` names it on the service's
line, at the service's address. When the manifest writes its own `/etc/hosts` (`root.text`) and
the service has no `hostname:`, the host name is a name of the line for the service's address:
the service's name when the line has it, else the line's first name. An import before Milestone
488 named each service there by its Compose name (`10.89.0.11 yb-master-1` for the service
`yb_master_1`), so the service's host name is that name, which resolves to its own address:

```yaml
network: bridge
guest:
  service_hostnames: true
services:
  - name: kafka_1
    aliases: [kafka-1]
    hostname: kafka-1      # uname -n in this service; the default /etc/hosts: 10.89.0.11 kafka_1 kafka-1
    addr: 10.89.0.11
```

The service's `setup:`, `cmd:` and `ready:`, `hydo-oci <svc> ...` and `hydo inspect exec
--service` see the service's host name. The workload, the invariants and the other commands in the
guest's own namespace keep the guest's host name. `hydo compose` writes `hostname:` when Compose's
`hostname:` or the Compose service name is not the hydo name, and its `/etc/hosts` names them at
the service's address. `hydo build --check` warns when a manifest's own `/etc/hosts` does not name
a service's host name at its address.

Without the key, every service has the guest's one host name: `hvm` on the Mac engine, `(none)`
on hvx and KVM ("The guest's own host name"). Every broker of a Kafka cluster then advertises the
same name, which resolves to a loopback address, and a client or a follower that connects to it
reaches its own namespace. The key is on by default for an image built at the fingerprint epoch 9
or later, because the services' commands run in another way. `guest.service_hostnames: false`
turns it off. With `network: loopback` every service shares the guest's network and its host
name, and the key and `hostname:` are refused.

The network is set up at the start of every boot, before the first snapshot, so every boot has it,
including the recovery boot after a power cut. What runs where:

| | where |
|---|---|
| a service's `setup:`, `cmd:` and `ready:` | in its namespace (a `ready:` that asks `localhost` asks the service itself, like a Compose healthcheck) |
| `hydo-oci <svc> ...` | in that service's namespace (and its UTS namespace with `guest.service_hostnames`), like `docker exec` |
| `workload:`, `provision:`, invariants, knobs, `hydo-world` | in the guest's own namespace, on `10.89.0.1` |

Faults by name are unchanged: kills, pauses and the process-tree reach act on processes (one PID
namespace), a power cut freezes every service, and a killed service restarts in the same
namespace with the same address. Network faults are netem qdiscs on the veth where the packets
leave, so they act on the services' real traffic:

| token | packets | where |
|---|---|---|
| `N=<svc>@...`, `O=<svc>@...:req:...` | to `<svc>`'s `port:`, from every other service and the workload | its bridge port `vh<i>`, towards the service |
| `O=<svc>@...:resp:...` | from `<svc>`'s `port:` | `eth0` inside its namespace |
| `N=a-b@...` | between `a` and `b`, both ways (u32 on source and destination address) | `a -> b` on b's `vh`, `b -> a` on a's `vh` |
| `O=a-b@...:req|resp:...` | `a -> b` / `b -> a` only | as above |
| `N=a-*@...` | between `a` and every other service | the `vh` of every service involved |

A heal drains every netem queue of the fault before removing it (as `net_heal`, Milestone 71), and
the console line says how many packets were queued. `F=` (freeze at a call) holds the pair's
packets in the frozen service's namespace (`OUTPUT` for what it sends, `INPUT` for what it
receives; the workload peer is `10.89.0.1`); `fakes:` and `proxies:` default to `addr: 10.89.0.1`,
another address in `10.89.0.0/16` is added to the bridge, and a proxy's `to:` and a webhook's URL
use bridge addresses.

`hydo explore` draws link faults only where there is traffic: the pairs in which one service lists
the other in `depends_on` (a Compose import keeps Compose's `depends_on`), and `a-*` for a service
with two or more such peers. Services without any `depends_on` between them (peers that find each
other, such as a cluster) get every pair, as on loopback.

hydo-build stages iproute2's `ip` and the guest kernel's `llc`, `stp`, `bridge` and `veth` modules
only for `network: bridge` (the host controller sets the bridge and the namespaces up before the
first snapshot; until M136 the shell extension `hydo-init-netns.sh` did). On arm64 the default Mac guest
kernel (`hv/hvm/explore/build-guest.sh`) has no network namespaces, so such a manifest is built
for the second guest kernel (next section); the four modules are built into it. One bridge
models every Compose network: services on different Compose networks can still reach each other.
Examples: `examples/redis-bridge/` (two Redis servers on the same port, a replica link, a fault
proxy, freeze) and `examples/compose-voting/`.

### On the Mac: the second guest kernel (`Image-explore-netns`)

The Mac backend has two arm64 guest kernels. `Image-explore` (`hv/hvm/explore/build-guest.sh`) is
the default and is unchanged, so every recorded Mac fingerprint stays valid. `Image-explore-netns`
(`hv/hvm/explore/build-guest-netns.sh`, Milestone 99) is the same Linux 6.6.35 source, patches and
configuration plus `hv/hvm/explore/hvm-netns.config`: network namespaces, veth, the bridge, IPv6,
policy routing, and iptables (legacy, filter table) with NFQUEUE, all built in. `hydo-build --arch
arm64` builds a manifest for the second kernel when it has `network: bridge`, an `addr:` or
`freeze` in `faults:`; every other manifest builds exactly as before and boots the default kernel.
Such an image says so in its own root: `/etc/hydo/kernel` holds `Image-explore-netns <sha256>`, and
the build prints it. The Mac `hydo run`/`repro`/`explore` and the
report's reproduction lines read that record and boot exactly that kernel (it must sit next to
`Image-explore`, and a file with another sha256 is refused), so a reproduction uses the same
kernel as the run it reproduces; the report's summary shows `guest_kernel`. What the build stages
for these manifests only, from `$HYDO_ARM64_STORE` (a directory holding `nix/store/...`; the Mac
release sets its `guest/tc` tree; unset, the host's `/nix/store`): iproute2's `ip` (the same aarch64
store path as `tc`) for `network: bridge`, and for `freeze` the aarch64 `iptables-legacy` with the
three extensions the freeze's rules load and `hydo_fc` built for aarch64 (`$HYDO_FCBIN_ARM64`,
default `<build dir>/hydo_fc-arm64`; the Mac release ships `guest/hydo_fc`). Example
`hydo/onboard/examples-mac/redis-bridge`. On a Mac, `hydo compose` now writes `network: bridge`
with an `addr:` per service, as on Linux. A big image root is a big initramfs on the Mac (the root
lives in guest RAM): Docker's voting app needs `guest.ram_mib: 3072` there.

## Fake outside services and protocol faults (`fakes:`, `proxies:`, `H=`)

Business software mostly fails at its edges: a payment provider answers 500 or 429, answers too
late, takes the money and never answers, sends a webhook twice or out of order. `fakes:` declares
the outside services the system talks to; hydo serves them **inside the guest** (one static
program, `/bin/hydo-world`, source `hydo/crates/hydo-world/`), so they are as deterministic as
everything else. Every request a fake (or proxy) receives is **recorded**, so invariants can ask
what the outside world saw: "the customer was charged at most once per order". `proxies:` puts
the same faults and records in front of a real service of the manifest.

```yaml
fakes:
  - name: payments             # [a-z][a-z0-9_]*, not a service name; H= tokens and checks name it
    port: 9001                 # required; listens on addr:port
    addr: 127.0.0.1            # default 127.0.0.1 (any 127.x.y.z)
    protocol: http             # http (default: HTTP/1.1 and cleartext HTTP/2) | grpc (see below)
    idempotency: header:Idempotency-Key   # where a request's idempotency key is (extractor)
    ref: json:order            # the business reference a request is about (extractor); per route too
    tls: {hosts: [api.payments.example]}   # optional: also HTTPS on port 443 for these names, with a
                               #   certificate the guest trusts ("HTTPS for fakes and proxies")
    routes:                    # required for a fake; the first match wins
      - name: charge           # [a-z][a-z0-9_]*; the target <fake>.<route> of H= and of checks
        method: POST           # default: any
        path: /v1/charges      # exact, a prefix /v1/*, or with segments /v1/orders/{id}
        status: 200            # the answer (default 200), with headers: and a templated body:
        headers: {Content-Type: application/json}
        body: '{"id":"ch_{seq}","order":"{ref}","amount":{json:amount}}'
        idempotent: true       # a repeat with the same key gets the first answer, no new effect
        effect: true           # does a request here act in the world (default: not GET/HEAD/OPTIONS)
        webhook:               # after an effect, call the system back (asynchronously)
          url: http://127.0.0.1:8080/webhooks/payments
          body: '{"type":"charge.succeeded","id":"ch_{seq}","order":"{ref}"}'
          delay_ms: 20         # after the effect
          retries: 5           # a failed (non-2xx) delivery is retried after 0.5, 1, 2, ... s
          sign:                # optional: an HMAC-SHA256 signature header on every attempt
            header: Webhook-Signature
            secret: whsec_test             # the endpoint secret (its bytes are the key)
            payload: '{ts}.{body}'         # what is signed (default); {ts} = the attempt's Unix s
            value: 't={ts},v1={hmac}'      # the header's value (default)
            encoding: hex                  # hex (default) | base64
        save: {key: 'ch_{seq}', fields: {amount: '{json:amount}', status: paid}}   # remember it
      - name: get
        method: GET
        path: /v1/charges/{id}
        load: '{path:id}'      # the object it is about: 404 and no effect when unknown
        body: '{"id":"{path:id}","amount":{obj:amount},"status":"{obj:status}"}'
        errors:                # optional: the body an H= rule status=<code> answers (templates)
          '404': '{"error":{"type":"not_found"}}'   # a status, a class ('5XX') or default
          default: '{"error":{"type":"api_error"}}'
        if_header: If-Match    # optional: the route takes only a request with this header
proxies:
  - name: redisp               # a fault proxy in front of a real service
    port: 6380                 # the system talks to this port instead of the service's
    service: redis             # forward to that service's addr:port (or to: 127.0.0.1:6379)
    protocol: tcp              # tcp (any protocol; one connection = one request) | http | grpc
    # http/grpc proxies may have ref:, idempotency: and routes: (name/method/path/ref/effect only),
    # which name the requests in the records and as H= targets; a route of an http proxy may also
    # have idempotent: true, errors: and if_header: (below)
```

**Idempotent proxy routes** (`idempotent: true` on a route of an `http` proxy with
`idempotency:`, Milestone 242): a repeat of an idempotency key that took effect gets the service's
first answer, does not reach the service, and is recorded as a replay (`fx=0 out=replay
orig=<seq>`), as a provider that keeps idempotency keys answers. The proxy keeps the first
answers in memory: after a power cut a repeat reaches the service again, still recorded as a
replay. The emulators below use it; without the key a proxy forwards every request.

**Extractors** (`idempotency:`, `ref:`): `header:<Name>`, `json:<field>` (dotted path into a JSON
body), `query:<name>`, `form:<name>` (a bracketed name too: Stripe and Rails send
`metadata[order]=o7`, read with `form:metadata[order]`), `path:<name or 1-based segment>`,
`pb:<field number>` (a top-level field of the first gRPC message: a string or a varint), `body`
(a hash of the body).

**Templates** (answer bodies, header values, webhook url/body/headers): `{seq}` (the record number
of the request; replays use the original's), `{uuid}` (a UUID made from `{seq}`:
`00000000-0000-4000-8000-` and `{seq}` as 12 hex digits, Milestone 249), `{ref}`, `{idem}`,
`{fake}`, `{route}`; in answers
also `{json:a.b}`, `{header:X}`, `{query:x}`, `{path:x}`, `{form:x}`, `{pb:n}` from the request.
Single braces: `{{name}}` is a build parameter (`params:`). A webhook may use only the first five
(it can be re-sent after a power cut, without its request).

**Objects** (`save:`, `load:` on a route): a fake remembers what it created, so a later read
answers with it (a payment's currency and amount, its status after a capture). `save: {key:
<template>, fields: {<field>: <template>}}` stores the fields under the key when the request takes
effect (`fx=1`: not an idempotent replay, not an error rule without `effect=yes`), merging into an
object already there. `load: <template>` names the object a request is about; a missing one is
answered 404 (`{"error":"hydo fake: no object <key>"}`, gRPC NOT_FOUND) and takes no effect
(`out=- obj=missing` in the record). Answers (body and headers) read `{obj:<field>}`: the loaded
object after the route's own save, or on a route with only `save:` the saved one (a replay sees
what the first request stored); a field the object lacks is empty. Objects are carried across a
power cut with the rest of the world (within its 3000 bytes).

**Routes by a header** (`if_header:` on a route of a fake or an `http` proxy, Milestone 329): the
route takes only a request that has this header, whatever its value. A request without it goes on
to the next route. The s3 emulator's proxy uses it for conditional writes: a `PUT` with
`If-None-Match` is the route `put_if_absent`, a `PUT` with `If-Match` is `put_if_match`.

**Error answers** (`errors:` on a fake's route, Milestone 249, and on a route of an `http` proxy,
Milestone 329): an `H=` rule `status=<code>` on
the route answers with the body of the exact status (`'409'`), else of its class (`'4XX'`,
`'5XX'`), else of `default`, rendered as an answer (`{obj:<field>}` reads the object the request
names). Without a match the answer is hydo's own `{"error":"injected by hydo","status":<code>}`.
`hydo explore --protocol-faults` also draws the exact statuses a route lists, besides 500, 502,
503 and 429. `hydo fake from-openapi` writes `errors:` from a provider's documented error answers.

**Signed webhooks** (`webhook.sign`): every delivery attempt carries the header `header:` with
`value:`, where `{hmac}` is the HMAC-SHA256 of `payload:` under `secret:` (hex or base64);
`{ts}` is the attempt's guest time in Unix seconds and `{body}` the webhook's body, so a
provider's signature check (a timestamp, the body, the endpoint secret) passes.

**gRPC** (`protocol: grpc`): cleartext HTTP/2 with prior knowledge. A route's `path` is the method
(`/pkg.Service/Method`), its answer `message:` (hex protobuf bytes, default empty) and `code:`
(gRPC status, default 0); an error rule answers trailers-only with `grpc-status`. Status codes in
`H=` rules may be numbers or names (`status=UNAVAILABLE`).

### Fakes from an OpenAPI description (`hydo fake from-openapi`)

`hydo fake from-openapi <spec.yaml|spec.json>` writes a fake from an OpenAPI 3.0 or 3.1
description (Milestone 249; design: docs/design/openapi-fakes.md). It prints the entry, writes it
to a file (`-o FILE`), or adds it to a manifest's `fakes:` (`--add-to hydo.yaml`). The entry is
an ordinary fake: edit it freely. Options: `--name`, `--port` (default 9001), `--ops` (operation
ids or route names), `--stateful`, `--ref <extractor>`, `--tls`, `--base-path`.

| The spec | The fake |
|---|---|
| an operation (a method of a path) | a route: `name` from `operationId` in snake case (else the method and path), `method`, `path` (the first server's path, then the operation's, `{param}` segments kept); literal segments come before parameters |
| the lowest 2xx answer (`2XX` is 200; a lone `default` is 200) | `status`, and `body`: the media type's `example`, else its first `examples` entry, else a body made from the schema; `headers: {Content-Type: ...}` for a type other than `application/json` |
| a schema without an example | `example`, `const`, the first `enum` value, `default`; strings by `format` (`date-time` is `2026-01-01T00:00:00Z`, `uuid` the zero UUID, ...), numbers at `minimum` or 0, `false`, one item per array; optional fields two levels deep, required ones always; `allOf` merged, `anyOf` and a nullable `oneOf` take the first alternative, a `oneOf` with a discriminator its first mapping |
| the answer's `id` | `{seq}` (integer), `{uuid}` (`format: uuid`), `<prefix>{seq}` (an example `tr_123`) on a create; `{path:<param>}` on a route about one resource |
| an answer field named as a required request field, a path or a required query parameter | `{json:x}` (JSON body), `{form:x}` (form body), `{path:x}`, `{query:x}` |
| `--stateful`: `POST /things` with an `id`, and `/things/{id}` or `/things/{id}/...` | `save: {key: <the id>, fields: <the echoed fields>}` on the create; `load: '{path:id}'` and `{obj:x}` on the others; a `PUT` saves its echoed fields |
| a header parameter whose name holds `idempotency` | the fake's `idempotency: header:<Name>`; `idempotent: true` on the routes that declare it |
| answers 4xx, 5xx, `4XX`, `5XX`, `default` | `errors:` |

It refuses, one line per operation on stderr: Swagger 2.0, `callbacks:`, a required `oneOf`
without a discriminator, binary request or answer bodies (`application/octet-stream`,
`format: binary`, images, `multipart/form-data`), answers in XML only, a `$ref` to another file,
and a parameter inside a path segment (`/files/{name}.json`). An optional field it cannot make is
left out. The command exits 1 when nothing is mapped or an operation of `--ops` is refused.

### Ready-made emulators (`emulators:`)

An entry runs a pinned emulator of an outside service as a service, with a fault proxy of the same
name in front of it (Milestone 242; design: docs/design/emulators.md). The validator expands it
before every other check, so the rest of this reference applies to what it becomes.

```yaml
emulators:
  - use: stripe                # required: stripe | smtp | s3
    name: stripe               # [a-z][a-z0-9_]*, default: the use: value; the proxy's name
    port: 12111                # the port the system calls (default: stripe 12111, smtp 1025, s3 9000)
    ref: form:metadata[order]  # the proxy's ref: extractor
    tls: true                  # stripe only (default true): HTTPS for api.stripe.com
    addr: 10.89.1.10           # the service's address (default with network: bridge: below)
  - use: s3
    buckets: [receipts]        # s3 only: directories /data/<name>/<bucket>, made in setup:
    durable: true              # s3 only (default false): acknowledged writes survive a power cut
```

| `use:` | image (fetched by digest) | service `<name>_emulator` | proxy `<name>` |
|---|---|---|---|
| `stripe` | `docker.io/stripe/stripe-mock`, v0.206.0 | `/bin/stripe-mock -http-port 22111` | http, `idempotency: header:Idempotency-Key`, 15 routes (the POST routes `idempotent: true`), `tls: {hosts: [api.stripe.com]}` |
| `smtp` | `docker.io/axllent/mailpit`, v1.33.1 | `/mailpit --smtp 127.0.0.1:11025 --listen 127.0.0.1:8025 --smtp-auth-accept-any --smtp-auth-allow-insecure --disable-version-check` | tcp |
| `s3` | `docker.io/rclone/rclone`, 1.76.0 | `rclone serve s3 --addr 127.0.0.1:19000 /data/<name>`, `setup:` makes the buckets | http, 8 routes: `create_bucket`, `put_if_absent`, `put_if_match`, `put_object`, `post`, `delete`, `head`, `read` |

- The service has `image:` (`emulators/<emulator>-<version>-<amd64|arm64>.docker.tar` beside the
  manifest), `entrypoint:`, `ready: tcp:<port>` and `port:`. A second emulator of one kind gets the
  next port (22112, ...). The emulators' services come first in `services:`.
- `hydo build` (also with `--check`) fetches a missing image file by the digest this hydo pins,
  as `hydo-fetch-image` does. hydo-build alone does not fetch: it refuses a missing file as for
  any image service.
- `s3` adds `<name>` to `data.dirs` and sets `AWS_ENDPOINT_URL_S3=http://127.0.0.1:<port>`
  (`10.89.0.1` with `network: bridge`), `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY` and
  `AWS_REGION=us-east-1` in `env:`, each unless `env:` has it.
- With `network: bridge` (Milestone 316) the service gets the entry's `addr:`, or else the first
  free address of 10.89.1.1, 10.89.1.2, ... that no service, fake or proxy of the manifest has,
  and the emulator listens on every address of its own network namespace (`0.0.0.0` in place
  of `127.0.0.1` above), where its proxy and its readiness check reach it. The proxy listens on
  10.89.0.1, as every proxy does. A manifest that writes its own `/etc/hosts` in `root.text` (as
  `hydo compose` does) gets a line for each name it does not have yet: `<addr> <name>_emulator`
  and `10.89.0.1 <name>`. Before Milestone 316 such a manifest was refused, because the
  emulator's service had no `addr:`.
- Conditional writes on `s3` (Milestone 329). rclone 1.76.0 answers them as S3 does:
  - A `PUT` with `If-None-Match: *` over an existing object gets `412 Precondition Failed`.
  - A `PUT` with `If-Match: <etag>` gets 412 when the ETag is not the object's, and 404 when there
    is no object.
  - In 30 rounds of 8 parallel writers with each header on one key, one writer won each round.

  Such a `PUT` is the proxy's route `put_if_absent` (`If-None-Match`) or `put_if_match`
  (`If-Match`), each with S3's `PreconditionFailed` XML as its 412 answer (`errors:`).
  `H=s3.put_if_absent@3-6:status=412` answers 412 without reaching rclone, as when another writer
  won. `hydo explore --protocol-faults` draws 412 on these routes too.
- Writes that survive a power cut on `s3` (Milestone 354). rclone 1.76.0 answers a write before
  its file reaches the disk: its local backend calls no `fsync`, and no option changes that. A
  power cut of the guest then loses objects that the emulator acknowledged. `durable: true` adds
  `&& chattr +S /data/<name> /data/<name>/<bucket> ...` to the service's `setup:`. ext4's
  attribute `S` makes each write to a file below reach the disk before `write(2)` returns, and
  each create, rename and delete in a folder below commit the journal first. New files and folders
  inherit it. So an acknowledged PUT, copy, completed multipart upload and DELETE are on the disk
  before the proxy forwards the answer. The default is `false`, the setup of Milestone 242, so
  images built without the key keep their bytes. A multipart upload that is not completed is
  still lost at a cut: rclone keeps the upload's record in memory. The example
  `checkout/hydo-s3-cut.yaml` loses acknowledged writes at `C=3` with `durable: false`, and none
  with `true`.
- The validated data keeps `_emulators` (the expanded names and the image pins). The explorer
  draws no kill, pause, freeze or network fault on an emulator's service; `H=` on the proxy is its
  fault. A schedule written by hand may still name the service.

### Web applications through their Playwright tests (`browser:`)

`browser:` runs a team's Playwright tests unchanged as the workload, in Microsoft's Playwright
image, and watches every page they open (Milestone 253; design: docs/design/web-apps.md; how-to:
`hydo guide web-apps`). The validator expands it after `emulators:`, so the rest of this
reference applies to what it becomes.

```yaml
network: bridge                # required: the browser has its own network namespace
browser:
  tests: e2e                   # required: the Playwright project's folder, with node_modules
  playwright: 1.65.1           # the tests' @playwright/test version (default and only pin: 1.65.1)
  name: browser                # the service's name and the invariants' prefix (default browser)
  addr: 10.89.0.250            # the service's bridge address (default 10.89.0.250)
  shards: 2                    # workload.steps (default 1): step i runs --shard=i+1/2
  args: [--project=chromium]   # more arguments for playwright test (no single quotes)
  env: {API_URL: http://10.89.0.1:9001}   # for the tests and the config's webServer
  must_pass: true              # the invariant <name>.tests_pass (default true)
  timeout: 600                 # workload.timeout (default 600)
  watch:
    errors: true               # <name>.no_page_errors (default true)
    console: true              # console.error counts as an error (default true)
    busy: ["[aria-busy=true]", "[role=progressbar]"]   # <name>.busy_ends; [] turns it off
    busy_max_ms: 10000
    alerts: ["[role=alert]", "[role=alertdialog]"]     # <name>.failures_shown; [] turns it off
    failures_within_ms: 5000
    requests: /api/            # judge only fetch and XHR requests under this path (default all)
    failures_of: "(Create|Update|Delete)[A-Za-z]*$"   # only these failed requests must show (default all);
                               #   it matches the path or `<METHOD> <path>`: "^(POST|PATCH|DELETE) /api/"
    text: [NaN, undefined, "[object Object]", Invalid Date]   # <name>.no_bad_text; [] turns it off
    answers: true              # <name>.newest_answer_shown (Milestone 393; default off): true for
                               #   every GET under requests:, or a regular expression over
                               #   `<METHOD> <path>` such as "^GET /api/search$"
  screens: failures            # failures (default) | all | compare: which pages get a screenshot
  screens_ref: hydo-screens    # compare only: the reference screenshots (default hydo-screens)
```

- The service `<name>` has `image:` (`browser/playwright-v<version>-noble-<amd64|arm64>.docker.tar`
  beside the manifest; `hydo build` fetches a missing one by the digest this hydo pins),
  `entrypoint: [/bin/sleep, infinity]`, `depends_on:` every other service, the mounts
  `/opt/hydo/web` and a 256 MB `/dev/shm`, and `env:` with `CI=1`, `TZ=UTC`, `HOME`, and the
  watcher's settings.
- `root.files` gains `{src: <tests>, dst: /opt/hydo/web/tests}`, and `root.text` gains hydo's
  `hook.cjs`, `reporter.cjs` and `check.mjs` under `/opt/hydo/web/hydo/`. With `watch.answers`
  (Milestone 393) it gains `answers.cjs` and `answers.mjs` too, and the workload loads
  `answers.cjs` beside `hook.cjs`; without it nothing of them is in the image. Put the files the tests
  need (a built app) under `/opt/hydo/web/` with `root.files`.
- `workload:` is written, with `kind: test` (a test program: fewer than 4 steps, only the fault
  kinds that `faults:` lists, the class `test-failed`); a manifest with both is refused. Step i
  runs `node node_modules/@playwright/test/cli.js test --shard=<i+1>/<shards>
  --pass-with-no-tests --retries=0 --workers=1` in `/opt/hydo/web/tests` with the watcher loaded
  (`NODE_OPTIONS=--require`), and copies its `hydo-web:` lines to the console. With more than one
  shard it adds `--fully-parallel`, so that Playwright splits the tests one by one, not whole
  files (one worker still runs them in order).
- `guest.ram_mib` defaults to 4096.
- On the Mac engine the root file system is on the image's disk (`guest.root: disk`, the section
  "The root on the disk"), because the Playwright image does not fit in guest RAM (Milestone 284).
- `hydo build` refuses a project whose `<tests>/node_modules/@playwright/test` is missing or of
  another version.
- The validated data keeps `_browser`. The explorer draws no fault on the browser's service: the
  tests' faults are `H=` on the API, clock steps and pauses of the workload.
- Screenshots (Milestone 254). With `screens: failures` the watcher takes a screenshot of a page
  that ends its test with a busy or error element; with `all` or `compare`, of every page at the
  end of its test. A file is named after the test's title path and the page's number in the test,
  for example `checkout-spec-ts-places-an-order-1.png`. After the verdict the controller copies
  each one into the run directory's `screens/`, with `screens/index.jsonl` (the test, the page's
  path and why it was taken). The run's fingerprint and its control transcript's hash do not
  cover them.
- `screens: compare` adds `{src: <screens_ref>, dst: /opt/hydo/web/screens-ref}` to `root.files`
  and the invariant `<name>.screens_match` before `<name>.tests_pass`. It fails when a screenshot
  has no reference, when a reference has no screenshot, or when one pixel differs. Its sentence
  gives the number of changed pixels and the box around them, and `<file>.diff.png` shows them in
  red. `hydo build` refuses `compare` when the folder is missing. To record the references, copy a
  passing run's `screens/*.png` into the folder.

#### A walk through the pages that hydo makes (`browser.explore`)

`explore:` takes the place of `tests:` (Milestone 258, docs/design/ui-exploration.md): hydo walks
through the app's pages itself, and the schedule token `I=` names the walk.

```yaml
browser:
  explore:
    start: http://10.89.0.11:5230/   # required: the URL the walk starts on, as the guest's browser reaches it
    server: node /opt/hydo/web/app/serve.mjs   # started in the browser's service for each step (default none)
    steps: 4                   # workload.steps (default 4, at least 4)
    actions: 10                # actions per step (default 10; I=<seed>,n<k> takes k)
    setup:                     # the first step without a saved session runs these first
      - {open: /login}         # one of open, click (with role), fill or type (with with), select (with with), press, see, wait
      - {fill: Username, with: demo}
      - {click: Sign in}
    avoid: ["log ?out", "sign ?out"]   # regular expressions of control names never used (this is the default)
    within: /                  # the walk follows only links under this path (default /)
    values: [ACME-0001]        # more texts to type, besides hydo's edge values
    settle_ms: 700             # the wait after each action (default 700)
    quiet_ms: 3000             # the wait at the end of each step (default 3000)
```

- `tests`, `shards` and `args` are refused with `explore:`. `must_pass` defaults to false: the
  invariant `<name>.tests_pass` then says only that the walker ran each step.
- `root.files` gains `{src: browser/playwright-core-<version>, dst:
  /opt/hydo/web/walk/node_modules/playwright-core}`; `hydo build` fetches the npm package by the
  sha256 this hydo pins and unpacks it there. `root.text` gains `/opt/hydo/web/walk/walk.mjs` and
  a stand-in `@playwright/test` beside it. The watcher's files are the same as with `tests:`.
- `workload:` is written without `kind: test`: an ordinary workload of `steps` steps. Step i runs
  `node walk.mjs <i> "$HYDO_WALK" "$HYDO_GUEST" "$HYDO_ACKED"` in `/opt/hydo/web/walk` with the
  watcher loaded. The controller sets `$HYDO_WALK` to the schedule's `I=` value (empty: the seed
  0) and `$HYDO_GUEST` to the schedule's guest part.
- The walker's settings are the service's `HYDO_WEB_WALK` (JSON), with the fakes' routes for
  `repro.spec.ts`.
- Each write that the server answered 2xx adds to `$HYDO_ACKED` one word per resource name in
  its request or answer, `<the path's last part>:<name>`, or the path's last part alone. It also
  adds one word `<METHOD>:<path>=<id>` per id of the objects that a JSON answer returns (its
  `id`, or the `id` of each object in one of its fields), or `<METHOD>:<path>` without an id,
  such as `POST:/api/v2/projects/1/tasks/bulk=6` and `DELETE:/api/v2/tasks/6` (Milestone 273).
  Since Milestone 401 an answer without an id that names a `redirect` (Gitea's
  `{"redirect": "/hydo/demo/issues/3"}`) gives the last part of that path as the id, and a form's
  POST that the server answered with a redirect (303 and the others of 3xx) is a write too, with
  the last part of its `Location` as the id (`POST:/hydo/demo/issues/new=3`).
  A write is a request under `watch.requests` that `watch.failures_of` matches (its path, or
  `<METHOD> <path>`), or without that key that is not a GET. A line with the request's and the
  answer's text goes to `/tmp/hydo/web/walk/acks.jsonl`.
- Every run writes `screens/repro.spec.ts`; `I=...,rec` adds `walk-step-<i>.webm` and
  `walk-step-<i>.trace.zip` for the last step i that takes an action, and `I=...,rec<i>` for
  step i (Milestone 267; `hydo explore`'s replay of a finding records the step that the finding
  names). A walk with `rec` repeats the actions of the same schedule without `rec`, which each
  run prints as `hydo-web: walk-act <step>.<k> <json>` lines; the host writes them to
  `/tmp/hydo/web/walk-script.txt` before the first step, and an action whose control is not on
  the page is left out with a line that says so (Milestone 270).
- Since Milestone 334 every run also writes the filmstrip: `screens/film-<step>-<k>.jpg`, a
  480 by 270 screenshot after the page opens and after each action, and one line per frame in
  `screens/film.jsonl` (`step`, `k`, `file`, `bytes`, `what`, `url`, `t`, `notes`, and
  `failed` for an action that was not done). Every step records a Playwright trace,
  `walk-step-<i>.trace.zip`, which the run directory gets only when the verdict is not OK. At a
  power cut the controller copies the filmstrip and the last step's trace before the cut.
  `root.text` gains `/etc/hydo/walk-film`, by which the controller knows such a walker. A boot
  of such an image copies at most 5 MiB of files out of the guest, each file up to 3 MiB; an
  image built before keeps the copy of Milestone 264, at most 1 MiB per run. A file that does
  not fit stays in the guest with a `HYDO-SCREEN-LEFT` line in the console.
- `read_back:` (Milestone 334, below) adds the invariant `<name>.acked_shown` after the other
  page checks.
- `I=<seed>,x<step>.<k>` leaves out action k of a step, and `x<step>.<k>-<last>` actions k to
  last (Milestone 264); the shrinker writes such walks. A time or a date in a control's name
  ("1 minute ago", `2026-10-16 00:00:42`) counts as one word when the walk chooses, so that a
  clock step does not change which control the walk takes.
- When a dialog, a menu or a list of options is open, seven actions in eight act in the one that
  opened last, and three times in four they leave out its Close and Cancel. A fill takes only a
  text field that is editable, and a click only a control that takes Playwright's trial click;
  when no control takes it, the walk presses Escape (Milestone 267).
- When `watch.failures_of` matches none of the requests the pages sent, `<name>.failures_shown`
  holds without judging a request, and the run prints a warning that names the pattern and one
  request (Milestone 264).

`read_back:` (Milestone 334, with `explore:` only) checks that the pages show what the server
acknowledged:

```yaml
browser:
  read_back:                   # true: one entry of the defaults below
    setup: [...]               # as explore.setup: signs in when the check has no session of the walk (a recovery boot)
    wait_ms: 10000             # how long a page may take to show its objects (default 10000)
    objects:
      - writes: '^POST /api/orders$'   # over `<METHOD> <path>` of an acknowledged write that returned an id (default '^(POST|PUT) ')
        name: order            # the object's word in a finding (default the path's last word, singular)
        page: /orders/{id}     # the page that lists it (default explore.start's path)
        shows: 'text=Order {id} confirmed'   # a Playwright selector (default a[href$="/<kind>/{id}"], a[href*="/<kind>/{id}/"])
        unless: '^DELETE /api/orders/{id}$'  # a later acknowledged write that removes it (default '^DELETE <path>/<kind>/{id}$')
```

- The check reads the `<METHOD>:<path>=<id>` words of `$HYDO_ACKED`. `{id}` and the named groups
  of `writes` (`(?<project>\d+)`) stand for values in `page`, `shows` and `unless`. `<kind>` is
  the last word of the write's path that is not a number, `bulk`, `batch`, `new`, `create`, `api`
  or a version such as `v2`.
- The invariant runs `node walk.mjs --read-back "$HYDO_ACKED"` in the browser's service, at the
  end of the run and in the recovery boot after a power cut. It starts the browser with the
  walk's saved session, or runs `read_back.setup` (default `explore.setup`) when there is none.
  It opens each page once, waits up to `wait_ms` for every object of that page, and saves a
  screenshot of a page that lacks one as `screens/read-back-<n>.png`. Exit 0: every object is
  shown, or no write named one; 1: one is not shown, or the pages could not be opened to look.
- A regular expression is checked when the manifest is read, with a word in place of each
  `{name}`.

#### The reload check, a second account and time zones (Milestone 396)

Three keys of `explore:` (format-1 additions) add the walk's own checks of its pages and
accounts. A walk without them runs as before.

```yaml
browser:
  explore:
    reload_check: true         # true (a quarter of the actions, drawn), all, a share in percent, or {share:, region:, ignore:}
    zone: {timezone: America/New_York, locale: en-US}   # the walk's browser (default UTC and en-US)
    second:                    # a second account, whose walk runs beside the first one's
      setup:                   # required: makes the account or signs it in ([] for an app without accounts)
        - {open: /register}
        - {fill: Username, with: hydo2}
        - {click: Create account}
      sign_in: [...]           # as explore.sign_in, for the second account
      share:                   # the first account's steps that share an object with it, once
        - {open: /projects/1/settings/share}
        - {type: Search for a user, with: hydo2}       # type: a fill key by key
        - {select: Permission for hydo2, with: "Read & write"}   # select: an option by its label
      shares: '^PUT \S*/users$'   # the writes that share the object of their path (default below)
      zone: {timezone: Asia/Tokyo, locale: ja-JP}
      twin: false              # true: the second browser repeats the first one's actions in its own zone
```

- `reload_check` adds the invariant `<name>.reload_same`. After a checked action, a second page of
  the same account loads the page's address. The texts of the two pages' main region (`region`,
  default `main`, else the body) are compared as lines, with the links to the objects that the
  walk made. Overlays, `[role=status]` and `[role=alert]`, `watch.alerts` and `watch.busy`, form
  fields and `ignore` are left out. Times, generated ids and lines that are only a number are
  blanked. A line that the walk's page shows and the fresh load does not, or the other way, is
  a finding when it is still there 2 s later in both pages. Only a line of data counts: one that
  holds, as whole words, a text that a write under `watch.requests` sent or answered or that the
  walk typed, a text of two words or more of a read's answer, or a link to one of the walk's
  objects. Which actions are checked is drawn from the walk's seed,
  apart from the actions, so a shrink keeps the draw. With `second`, an action whose page loaded
  before the other account's last acknowledged write is left out.
- `second` adds `<name>.no_leak`, `<name>.changes_reach` and `<name>.no_lost_update`, or with
  `twin` `<name>.zones_agree` and `<name>.no_leak`. Each action of a step belongs to one of the two
  accounts, drawn from the walk's seed (`x<step>.<k>` leaves out one account's action). The second
  account has its own context, its saved session (`walk/state-b.json`), its own `walk-act` lines
  (`"u":"b"`) and its own filmstrip frames (`"user":"b"`). Its acknowledged writes add their
  words to `$HYDO_ACKED` and the same words with the prefix `walk-b:`, by which `read_back` looks
  for its objects in its own browser.
- An object belongs to the account whose write returned its id. It is inside the objects of its
  path (`projects/1` of `POST /api/v2/projects/1/tasks/bulk`) and those that a field `<word>_id`
  or `parent_<word>_id` of the answer names. It is shared once the first account's acknowledged
  write that `shares` matches names it or an object it is inside. The default of `shares` is a
  PUT, POST or PATCH whose path ends in `share`, `shares`, `sharing`, `users`, `members`, `teams`,
  `collaborators`, `permissions` or `invites`, under the object.
- `no_leak` fails when a page of one account links to an object that only the other account
  made and did not share, when the answer of one of its reads names such an object, or when its
  browser opens such an object's `read_back` page at the end of a step and sees its `shows`.
- `changes_reach` follows an action that typed a text of three or more characters, whose
  acknowledged write sent the text for an object that both accounts see. A fresh load of the
  page in the account that typed it must show the text, and then the other account's fresh load
  of the same address within 5 s.
- `no_lost_update` judges each acknowledged write of an object that the other account wrote
  earlier in the step. It fails when, for a field of the other account's change, the write sends
  the value it had read before that change. The other account then reads the object again with
  its own request and headers, and a field it still sees as it saved it (a field of each
  account, such as a favorite) is no finding. A JSON Patch body (RFC 6902) counts as the object
  that its `add` and `replace` operations write.
- `zones_agree` (with `twin`) pairs the writes of the two browsers' same action by method and
  path. Each field that both sent a date or a time in is compared as the server answered it,
  else as it was sent. It must name the same local date and time in each browser's zone (a date
  alone: the same date). Left out: years before 1900, times within the span of the guest clock
  that the walk saw, writes made while the two zones had other dates, and one instant in both
  zones within a week of the writes (now plus a duration).
- `twin` needs a `second.zone` with a time zone other than the first browser's. `share` is
  refused with `twin`.

#### Full-size frames and the pages after a power cut (Milestone 399)

Two keys of `explore:` (format-1 additions) keep what `hydo report --video` needs. A walk
without them runs as before, and its image keeps its bytes.

```yaml
browser:
  explore:
    film: full                 # small (default): the filmstrip's small frames only
    sign_in: [...]             # the pass after a power cut signs in with these steps
    show:                      # only with film: full
      - page: /hydo/demo       # a path of the app
        when: '^gitea\.repository_readable$'   # a regular expression over the failing check's id
        text: [cannot be read] # texts whose elements the frame boxes
```

- `film: full` loads `film.cjs` into the walker, the read-back check and the pass after a power
  cut, with `NODE_OPTIONS=--require`. The walker itself does not change. Each line of
  `screens/film.jsonl` gets a JPEG of 1920 by 1080 pixels of the page after the action
  (`full-<step>-<n>.jpg`, the viewport of 1280 by 720 CSS pixels at 1.5 times its size, quality
  75), and these fields:
  - `aims`: each Playwright action of the line, with its kind, the element's `box` and the click
    `point` in CSS pixels of the viewport, the page's `scroll` position, and `before`, a frame of
    the page just before the action, when the page scrolled or changed its address since the
    frame before;
  - `marks`: the boxes and texts of the `watch.alerts` and `watch.busy` elements in view;
  - `scale` (1.5), `viewport`, and `fulls`, each full-size file of the line with its size.
- With `film: full`, each step of `setup` and `sign_in` that acts on an element or opens a page
  gets a line of its own, `k: "setup-<n>"`, with a small frame and a full one of the page after
  it. A password field's value is not in the line's sentence.
- `show` runs in the recovery boot of a run whose verdict is not OK, after the verdict, so it
  changes nothing that the run decided. The pass signs in with `sign_in`, else with
  `read_back.setup`. It opens each entry whose `when` matches the failing check's id. Without such
  an entry it opens the app paths that the verdict names (not `/data`, `/var` or another folder
  of the guest), else `start`. Each page is a line `k: "show-<n>"` with `step: null`, whose
  `marks` also box the entry's `text`.
- The frames cost the walk guest time: a walk with `film: full` takes other moments than the same
  walk without it, so its runs have fingerprints of their own.
- A boot copies its frames within the filmstrip's 5 MiB (`screens::BOOT_BYTES`): the small
  frames first, then the full-size ones, the newest line first. A note `HYDO-SCREEN-LEFT` counts
  the full-size frames that stayed in the guest. At a power cut the copy comes before the cut, as
  for the small frames.

### HTTPS for fakes and proxies (`tls:`)

Real providers speak HTTPS only, and their SDKs usually call one fixed host name and check its
certificate (Stripe's SDKs call `https://api.stripe.com` and have no plain-HTTP option). `tls:`
makes a fake (or a proxy) answer HTTPS for those names, with a certificate the guest trusts:

```yaml
fakes:
  - name: stripe
    port: 9101                 # the plain listener stays (http://<addr>:9101)
    tls:
      hosts: [api.stripe.com]  # the names the system calls (lower case, no wildcard)
      port: 443                # default 443, on the fake's address
    routes: [...]
```

What the build does (nothing of it for a manifest without `tls:`):

- **A test CA of the image's own, and a certificate per endpoint** for its host names (also in
  the subject alternative names), ECDSA P-256 with SHA-256. Reproducible: every key is derived
  from the manifest (the project's name, the endpoint's name, its host names), the signatures are
  deterministic (RFC 6979), the validity is fixed (2000-01-01 to 2099-12-31, so any guest clock,
  `guest.clock_start` and `T=` steps included, is inside it), and two builds give the same
  bytes. The keys protect nothing outside the guest: only the guest trusts this CA. Files:
  `/etc/hydo/tls/ca.pem`, `/etc/hydo/tls/<endpoint>.pem` (its certificate and the CA's),
  `/etc/hydo/tls/<endpoint>.key`.
- **Names:** each host name goes into `/etc/hosts` (the guest's, also one the manifest writes
  itself in `root.text`, and every image service's own) with the endpoint's address (`addr:`, else
  the bridge's 10.89.0.1 with `network: bridge`, else 127.0.0.1). An image service that mounts
  the guest's `/etc/hosts` (`hydo compose` writes that mount) sees the same lines.
- **Trust, the guest root:** the CA is appended to `/etc/ssl/certs/ca-certificates.crt` (made if
  missing, with `/etc/ssl/cert.pem` pointing at it), and the manifest's `env:` gets the variables
  below (a value the manifest sets wins).
- **Trust, every image service:** the CA is appended to each system bundle the image has
  (`/etc/ssl/certs/ca-certificates.crt`, `/etc/pki/tls/certs/ca-bundle.crt`,
  `/etc/pki/ca-trust/extracted/pem/tls-ca-bundle.pem`, `/etc/ssl/ca-bundle.pem`,
  `/etc/ssl/cert.pem`; each real file once, symlinks followed inside the image), made at the first
  path when it has none, copied to `/.hydo/tls-ca.pem`, and put where the distribution's own tool
  finds it when an entrypoint rebuilds the bundle (`/usr/local/share/ca-certificates/` for
  `update-ca-certificates`, `/etc/pki/ca-trust/source/anchors/` for `update-ca-trust`, when the
  image has those directories). The service's environment gets the variables below unless the
  image or the manifest sets them.

| variable | read by | value |
|---|---|---|
| `SSL_CERT_FILE` | OpenSSL, Go, Ruby, curl, Python's `httpx` | the bundle with the CA |
| `REQUESTS_CA_BUNDLE` | Python's `requests` (it ignores the system bundle otherwise) | the bundle with the CA |
| `NODE_EXTRA_CA_CERTS` | Node.js (added to its built-in list) | the CA alone (`/.hydo/tls-ca.pem`; `/etc/hydo/tls/ca.pem` in the guest root) |
| `NIX_SSL_CERT_FILE` | programs built by Nix | the bundle with the CA |

Programs that use the system bundle need nothing more (Go, curl, OpenSSL, .NET on Linux, Rust with
`rustls-native-certs` or `native-tls`). Not covered: **Java** keeps its own `cacerts`, which hydo
does not change (import `/.hydo/tls-ca.pem` with `keytool -importcert -cacerts` in the service's
`setup:` with `writable: true`; Eclipse Temurin images also offer `USE_SYSTEM_CA_CERTS=1`, not
tried); a program with its own copy of the public CA list that no variable replaces (Rust's
`webpki-roots`, Python's `certifi` used directly); a program that pins the provider's certificate
or key cannot be faked this way at all.

- **The server:** `hydo-world-tls` (hydo-world built with its TLS front, `HYDO_WORLD_TLS=1
  hydo/crates/hydo-world/build.sh`; hydo-build stages it as `/bin/hydo-world` for a manifest with
  `tls:`, from `<build dir>/hydo-world-tls`, `$HYDO_WORLDBIN_TLS`, or a release's
  `guest/hydo-world-tls`) listens at `<addr>:<tls port>`, decrypts, and carries each connection
  to the endpoint's plain listener, so routes, templates, the record, `H=` rules (they act after
  TLS) and webhooks are unchanged. Fakes and proxies on one address and TLS port share one
  listener and are told apart by the name the client asks for (SNI); a client that sends no name
  gets the first. TLS 1.3 only (every current runtime has it), the cipher suite
  `TLS_AES_128_GCM_SHA256`, the group secp256r1 (a client that offers only X25519 is asked again
  for P-256 with a HelloRetryRequest), ALPN `h2` and `http/1.1`: HTTP/2 and gRPC over TLS work
  (a `protocol: grpc` fake with `tls:` is a gRPC-over-TLS server). The cryptography is pure Rust
  (RustCrypto), the randomness the guest kernel's, which hydo makes deterministic.
- **What differs from plain HTTP:** a request's `from` in the record is hydo-world's own address
  (the plain connection starts there), not the client's. A `reset` rule resets the client's TLS
  connection too.

### The record (what the outside world saw)

`/tmp/hydo/world.log` in the guest, one line per event, in arrival order, fields `k=v` (values
%-escaped):

```
seq=7 t=<unix ms> kind=req ep=payments route=charge from=127.0.0.1 method=POST path=/v1/charges
      ref=o2 idem=charge-o2 body=<hash> fx=1 out=ok+delay3000 rule=1
seq=8 ... kind=req ... fx=0 out=replay+delay3000 orig=7 rule=1      (an idempotent repeat)
seq=11 ... kind=hook ep=payments route=charge ref=o2 src=7 n=1 dup=0 out=200   (webhook delivery)
seq=13 ... kind=event ep=- route=cancelled ref=o2 fx=1               (hydo-world event)
```

`fx=1` marks a request that took effect in the world (an effectful route, answered or not, not an
idempotent replay; for a proxy: forwarded to the service). `out` is how it was answered: `ok`,
`replay`, `fwd` (proxy), `-` (the world never acted: an error rule without `effect=yes`), plus
`+delay<ms>`, `+drop`, `+reset`, `+status<code>`. A webhook delivery `out` is the HTTP status the
system answered, `err`, `lost` or `gave-up`. Just before the verdict the console gets a compact
copy (`hydo-world: <seq> payments.charge ref=o2 idem=charge-o2 fx=1 ok+delay3000`, at most 150
lines).

The workload (or the system) can add its own events to the same ordered record:
`hydo-world event <name> <ref>` (for example `hydo-world event cancelled o2` once a cancellation
is acknowledged), which "no side effect after <event>" checks compare against.

### Side-effect checks

`hydo-world check <kind> <target> [options]` reads the record; use it as an invariant's `cmd:`
(exit 0 holds, 1 violated, 2 cannot decide; its `HYDO-ORACLE:` line becomes the details, so
`HYDO-ASSERT` records, the verdict, the explorer and the shrinker work unchanged):

| kind | holds when |
|---|---|
| `at-most-once <ep>.<route> [--by ref\|idem]` | no ref (or idempotency key) took effect twice |
| `effect-for-acked <ep>.<route> [--ref 'o{id}'] [--acked FILE] [--unless event:<name>\|<ep>.<route>]` | every acknowledged id (`$HYDO_ACKED`; `--ref` turns an id into the ref the effect carries) has an effect, except refs with an `--unless` record (an order whose cancellation was requested owes no receipt). As a `type: eventually` invariant: "every acknowledged request produced its side effect within N s" |
| `exactly-once <ep>.<route> [--ref ...]` | both of the above |
| `none-after <ep>.<route> --after event:<name>\|<ep>.<route>` | no ref took effect after that ref's first `<after>` record (no payment after its cancellation) |
| `count <ep>.<route>` | always; prints the number of effects |

`examples/shop/hydo.yaml` uses each of them.

### Protocol faults (`H=`)

```
H=<target>@<from>-<to>:<rule>[,<rule>...]
  target   <fake|proxy> (every route) or <fake|proxy>.<route>
  window   on while workload steps [from, to) run (switched at step boundaries, like N=), off when
           fault injection ends (and frozen with everything else at a power cut)
  request rules (what the answer to a matching request becomes):
    status=<code>       an error answer: an HTTP status, or for grpc a gRPC code (number or name)
    retry-after=<s>     with status=: a Retry-After header (429, 503)
    delay=<ms>          the answer comes <ms> of guest time late (combines with status= / drop / reset)
    drop                no answer: the request is held until the client gives up or the rule ends
    reset               the connection is reset instead of answered
    order=<k>           (Milestone 393) the answers of k matching requests (2 to 8) are held until
                        all k are ready, then given 30 ms apart in another order drawn from the
                        token, never the order of arrival (for 2: the second request's answer first)
    wait=<ms>           with order=: an answer waits at most <ms> for the others (default 3000),
                        then goes with the ones that came
    twice               (Milestone 393) the request reaches the fake or the service twice, as a
                        double submit sends it; the client gets the second answer. The copy is
                        recorded with copy=<seq>; on an idempotent route with a key it is a replay
  webhook rules (on the webhooks of effects made while the rule is on):
    dup                 delivered twice
    reorder             delivered after the next webhook of the same route (pairs swap)
    late=<ms>           delivered <ms> later
    lost                never delivered
  modifiers:
    p=<1..100>          share of the matching requests (or webhooks) the rule acts on (default 100)
    effect=yes|no       does the world still perform the side effect? Default: no for status=
                        (rejected before acting), yes for delay/drop/reset (the request arrived and
                        acted; only the answer is slow or lost). status=500,effect=yes = "charged,
                        then failed to say so"
```

On a `tcp` proxy a request is a connection: `delay` holds every chunk the service sends back,
`drop` lets the client's bytes through and never returns the answer, `reset` resets the connection
when the answer arrives (`effect=no`: nothing reaches the service); `status=` has no meaning there.

Determinism: which matching request a rule acts on is a pure function of the token text and the
request's index among those the rule has seen (`mix64(fnv64(token) + k) % 100 < p`); the order of
requests is the guest's, which hvx makes deterministic. Several `H=` tokens may be given; the first
firing request rule (in token order) decides a request, and every webhook rule that fires applies.
A target the manifest does not have is ignored (as for every fault token). `H` is reserved: no knob
may use it.

**Power cut.** A cut stops the system under test, not the outside world. At the cut the world is
frozen (a request that arrives later is never recorded) and its effects, events, idempotency memory
and undelivered webhooks are appended to the acknowledged ids as `w:` tokens (at most 3000 bytes;
`hvx_explore` carries that line into the recovery boot's `oracle` command, which has room for it
since this feature). The recovery boot's world starts from them: the checks see both boots, a repeat
of an old idempotency key is still a replay, and undelivered webhooks are re-sent. If the carried
record does not fit, it is replaced by `w:trunc` and every check answers 2 (cannot decide), never a
false verdict.

**Explorer.** `hydo explore --protocol-faults` draws `H=` (one token on 60% of the schedules, a
second on 25%) on its own random stream, from the targets the manifest gives: every fake
route (with the webhook rules when it has a webhook), every proxy and proxy route. Without the flag
every schedule string is byte-identical.
`hydo explore --answer-faults` (Milestone 393) draws, from a stream of its own, `order=<k>` on a GET
route of the fakes and HTTP proxies (80 % of the schedules) and `twice` on one of the other routes
(40 %); for a browser whose requests reach a real backend, put an HTTP proxy in front of it and
let the page open the proxy (`examples/vikunja/hydo/hydo-proxy.yaml`).
`--sweep protocol` runs every rule kind (status, status with effect=yes, delay=3000, drop, reset,
and on webhook routes dup, reorder, late=5000, lost) on every target, one workload step at a time. The shrinker drops
`H=` tokens, narrows their window, and removes `p=`, `retry-after=` and `effect=`, then halves
delays. A manifest with a `faults:` list draws `H=` only if it lists `protocol`.

**Build.** `hydo/crates/hydo-world/build.sh` builds `build/hydo-world`, a static x86_64 musl
binary (Rust since Milestone 111, the workspace's pinned toolchain, reproducible from any
checkout); `hydo-build` stages it (`HYDO_WORLDBIN` overrides; both releases ship it as
`guest/hydo-world`) and writes `/etc/hydo/world.json` (`--print-world` shows it); the host
controller starts it, switches the `H=` windows and carries the world across a power cut. A
manifest without `fakes:`/`proxies:` gets none of this. `--arch arm64` (the Mac backend) stages the arm64 build of the same
program: `HYDO_WORLD_ARCH=arm64 hydo/crates/hydo-world/build.sh build/hydo-world-arm64`
(`HYDO_WORLDBIN_ARM64` overrides), and the Mac engine `hvmx` carries the world across a power cut in the same
3584-byte recovery command as `hvx_explore`; `hydo explore` on the Mac takes `--protocol-faults`
and `--grpc-faults` (Milestone 96).

**Extending it (the code layout, `hydo/crates/hydo-world/src/`).** `rules.rs`: the `H=` grammar
(`Rule::parse`, one `Rule` per token, `fires`, `applied`, the gRPC-only keys in `GrpcExt`); a new
rule is a field there plus its action. `serve.rs`: the listeners and one handler per endpoint
protocol -- HTTP/1.1 and cleartext HTTP/2 share `handle()` (decide under the world lock, record,
then act: delay / drop / reset / status / answer), `tcp_conn` is the byte-stream proxy; a new
protocol is a new serve function that calls `lock_gate`, `request_rule`, `record` in that order.
`world.rs`: records, webhooks, the control socket (`on`/`off`/`heal`/`event`/`dump`/`summary`) and
the power-cut carry. `check.rs`: the checks. `config.rs`: `world.json`, extractors, templates.
`http1.rs`, `h2x.rs` and `goish.rs` reproduce what the Go version's `net/http` put on the wire.
`tests/xcheck.rs` drives one world through every rule kind and compares the whole transcript with
the one recorded from the Go version; run it after any change. The explorer's draws are `add_protocol_faults` in the hydo-explore crate (rule kinds
per target come from its `space.rs`).
## The test composer (`test:` and the `hydo/` folder)

Instead of a fixed `workload.run` split into numbered steps, a project can write its test as
**small commands and properties** and let hydo compose the commands into seeded sequences and
concurrent mixes. The composition is part of the schedule (token `W=`), so a schedule replays
the same commands in the same order and overlap, bit for bit, and the explorer varies and
shrinks it like a fault. Implementation: the hydo-composer crate (build side, explorer side)
and the host controller, which runs the rounds (until M136 a guest composer,
`hydo-composer.sh`, did). Example:
`examples/redis-composed/` (the repository layout below, with SETs, transfers, AOF rewrites).

### The plan format (what SDKs generate; versioned)

The engine-facing plan is the manifest itself, in YAML or JSON (`hydo build plan.json` works
the same). It is language-neutral: commands and checks are executables given as an **argv
list** (exec'd, no shell); a string is accepted as a shell command for hand-written plans. An
SDK (`sdk/rust`, the `hydo-test` crate) writes this file on the host from the team's own
program; nothing of the SDK's setup code runs in the guest.

```yaml
format: 1                      # the project format ("The project format"; a newer one is refused)
hydo_version: "0.3"            # the hydo the plan was written for: "0.3" (0.3 or any newer
                               #   release of the same major), "0.3.1", or ">=0.3" (any major).
                               #   An older minor refuses the plan and names the release it needs;
                               #   an older patch of the same minor only warns. A refusal becomes a
                               #   warning with HYDO_VERSION_CHECK=warn. hydo/VERSION (or the
                               #   release's VERSION) is the engine's version.
workload:
  steps: 20                    # rounds of the composition (default 20); faults are placed at
                               #   round numbers exactly as at step numbers. No run:/process:
  timeout: 300                 # as before: bound of one step-range call (the composer's wait)
test:
  parallel: 4                  # at most this many commands at once (W= draws p in 1..parallel)
  per_round: 2                 # parallel drivers started per round (W= draws q in 1..per_round)
  round_ms: 200                # a round every round_ms of guest time (W= draws round_ms/2, x1, x2)
  command_timeout: 60          # seconds per command (a command's own timeout: overrides it)
  drain_timeout: 60            # after the last round, running commands get this long, then are killed
  max_commands: 0              # 0 = no limit (W='s n caps the number of commands too)
  budget_ms: 0                 # 0 = none; else no command starts later than this after round 0
  check_every: 2               # default period of `always` checks (seconds of guest time)
  check_within: 30             # default deadline of `eventually` checks
  first_records: false         # true: what the first commands write to $HYDO_ACKED and
                               #   $HYDO_OUTCOMES stays in those files for the run (see "Command
                               #   kinds"); default: the run's files start empty
  commands:
    - {name: place_order, kind: parallel_driver, run: [/bin/shoptest, driver, place_order]}
    - {name: audit, kind: serial_driver, run: [/bin/shoptest, driver, audit], timeout: 120}
    - {name: seed_catalog, kind: first, run: [/bin/shoptest, first, seed_catalog]}
  checks:
    - {name: never_charged_twice, kind: final, run: [/bin/shoptest, check, never_charged_twice]}
    - {name: orders_settle, kind: eventually, within: 20, run: [/bin/shoptest, check, orders_settle]}
  regressions:
    - {name: double-charge, schedule: "disk=none dseed=1 | run K=pay@4+1 W=0000002a,p4,q2,r200", expect: ok}
```

A command's id is `<kind>_<name>` (`parallel_driver_place_order`); ids are unique and are how
saved compositions name commands ("Stable compositions" below). A command may carry `content:
<hex>` (8 to 64 lowercase hex digits), a hash of its code that an SDK computes, so a saved
regression warns when the command changed. A check's name is its property id. Everything the composer adds to the manifest (the workload, a `first` step in
provisioning, invariants for checks and for `eventually`/`finally` commands) is a rewrite into
the manifest's own terms, which the host controller recognises; a manifest without `test:` and
without a `hydo/` folder is not changed by it.

### The `hydo/` folder (the repository layout)

```
hydo/
  hydo.yaml          services, data, knobs, allowed faults, guest settings (and test: options)
  workload/          commands: <kind>_<name> executables; helper_* files and dot files are ignored
  checks/            properties: final_<name>, always_<name>, eventually_<name>; <kind>_<name>.sql
                     (not executable): a SQL query that must return no rows ("SQL systems")
  regressions/       <name>.schedule: saved minimal schedules, replayed by `hydo repro --regressions`
.hydo/               build cache, git-ignored (`hydo build` writes here for a manifest in hydo/)
```

`hydo-build` reads the three directories when they exist next to the manifest and adds their
entries to the model ("The project format" has the exact mapping: commands and checks to
`test:`, history read-backs to `checks:`, schedules to `test.regressions`; a name in both is an error; an unknown prefix or a non-executable file is
an error, so typos do not silently do nothing). Each file becomes `run: [/hydo/<dir>/<file>]`;
the whole directory, helpers included, is copied to `/hydo/<dir>/` on the read-only root. A
text file may carry a header in its first 4 KiB: `# hydo: timeout=30` (commands), `# hydo:
every=1` / `# hydo: within=10 after=start poll=1` (checks; `after=heal`, `start` or `commands`),
`# hydo-msg: <description>`.

### The client on its own partition (`client:`)

Without `client:`, the folder's files are in the root file system with everything else. A change
of one workload script then builds the whole image again: the services' images are unpacked, the
root file system is made, and its owners are set. With `client.partition: true` (Milestone 409),
the files of the test client are on a small file system of their own:

```yaml
client:
  partition: true
  files:                       # the client's programs, as root.files
    - {src: ../bin/rpclient-amd64, dst: /bin/rpclient-x86_64, mode: "0755"}
```

- The client file system holds the folder's `workload/` and `checks/`, the test composer's plan,
  and every `client.files` entry. The guest sees it read-only on `/hydo`, so the commands keep
  their paths `/hydo/workload/<file>`.
- A `client.files` entry is in `/hydo/.files/<dst>`, and the root has a symbolic link at `dst`.
  A `dst` under `/hydo/` is the file itself. A `dst` that the root has already is refused.
  The message names the `root.text` or `root.files` entry, or hydo's own files of the guest.
  The links of busybox's commands in the guest's `/bin` (for example `/bin/svc`) are the
  exception: a client file takes the place of such a link (Milestone 552, tentative number).
- On x86_64 the client file system is partition 4 (`/dev/vda4`), after the data disk. The host
  controller mounts it at every boot, before the data disk. Its size is the smallest multiple
  of 16 MiB that holds the tree's blocks, a tenth more, and 1 MiB (Milestone 556, tentative
  number). The size counts the file system's journal and inode tables. An image of the
  fingerprint epoch 11 or before keeps the old size, 1.3 times the tree's `du -sm`. It gets the
  new size only when its tree does not fit: 16 MiB held a file of at most 10.75 MiB. On arm64 it
  is a second archive after the root's in the initramfs (`<image>-arm64.cpio.gz`). An arm64
  image with its root on the disk (`guest.root: disk`) is refused for now.

`hydo build` writes `explore-ob-<name>-system.json` in the build directory (arm64:
`explore-ob-<name>-arm64-system.json`). The file holds the key of the inputs of the root and
data partitions: every input except the contents of the client's files.
When the next build has the same key, it keeps the last image's bytes before the client
partition and writes only a new client partition. On x86_64 it reads those bytes again only
when the image file is not the one that the last build wrote. `hydo build --full` builds every
part.

- The key stays the same when the contents of a workload file, a check file or a `client.files`
  program change.
- The key changes with `hydo.yaml`, a `root.files` file, a service's image, or hydo itself.
- The key changes when a new, removed, or renamed command or check, or a changed header line,
  changes the compiled manifest in the root. It names each `eventually` and `finally` command
  by its place in the command list, and it holds the checks' header settings. A new driver whose
  name sorts after them keeps the key.
- The key changes when a folder file starts to call `hydo-read`, `hydo-sql` or `hydo-drive`,
  because the root then carries that program.

The image of a quick build is byte for byte the image of a full build of the same files. The
key is off by default, because the client partition changes the image's bytes and the timing of
its runs. An image built without it keeps its bytes. A client change moves the timing of every
saved schedule on the image, as every change of an image does (`hydo guide workflow`, "Change
the test client without a full build").

### Command kinds (when they run)

| kind | runs | faults | alongside |
|---|---|---|---|
| `first` | every `first` command once, in name order, during provisioning (before S1: in the snapshot every schedule starts from; `HYDO-SETUP-COMPLETE` comes after provisioning, so after the first commands) | none | nothing |
| `parallel_driver` | repeatedly, in rounds, several at once (also copies of one command) | yes, also mid-command | other parallel drivers, anytime |
| `serial_driver` | repeatedly, never two at once; waits until no other driver runs | yes | anytime only |
| `singleton_driver` | once per run, in a run that has no other drivers: when a plan has one, 1 run in 4 (or every run, without other drivers) is such a run | yes | anytime only |
| `anytime` | in rounds, any time | yes | anything |
| `eventually` | after the faults stop (after the heal, the host's "go", and in the recovery boot after a power cut), once each, in name order; with an `eventually` check anchored at `commands`, before the `eventually` checks are resolved, else after them | none | nothing |
| `finally` | at the end, after the `eventually` commands, only when every command started in this boot ran to completion (no timeout, no drain kill, no power cut), so never in a recovery boot | none | nothing |

**Exit status.** A driver or anytime command: 0 = ok, **100 = the command saw a violation**
(the run fails: the `compose.commands` invariant and an `always_or_unreachable` property
`compose.<id>.no_violation`), anything else = the operation failed (recorded, not fatal:
under faults, operations fail). A `first` command that fails fails provisioning (`HYDO-ORACLE:
ERROR provision failed`). An `eventually` or `finally` command is an invariant: 0 holds,
anything else is a violation. A check: 0 holds, 1 violated, 2 could not be evaluated now (as
any invariant); a check that times out counts as 2.

**A failing check's output.** The verdict and the check's `HYDO-ASSERT` record keep the last
line of its output. When a check, an `eventually` check or an `eventually` or `finally` command
fails and its output has more lines, the host controller adds one `HYDO-CHECK-OUT` line to the
console (Milestone 225): the last 20 lines, each cut to 300 bytes, at most 2,000 bytes in all.
`result.json` carries them in the failing finding's `details.output` (and
`details.output_omitted`, the number of earlier lines left out), and `hydo report` prints them
under the finding; an exploration's `report.md` prints them for the first failure of each
signature. The line is a note, like the init's log lines: no fingerprint and no control
transcript's hash covers it, so a check needs no second copy of its output on `/dev/console`.

**Check kinds.** `final`: once at the end (an `always` invariant with `final: true`).
`always`: also every `every` seconds while the workload runs (`check_every` by default).
`eventually`: bounded liveness, polled after `after` (`heal` default, `start`, or `commands`) until it
holds or `within` seconds pass (MANIFEST "Liveness").
`linearizable` / `list_append` (alias `list-append`), a retired spelling in `test.checks`
(format 1 reads it, `hydo migrate` moves it to the top-level `checks:`, its home): a ready-made
**history check**
(`hydo/HISTORIES.md`, "History checks" above): the commands record their operations with
`hydo_hist` (source `/etc/hydo/prelude.sh`; process = `$HYDO_CMD_ID`, unique per entry), and the
host checks the history after the run. Fields: `history` (required), `model`/`initial`
(linearizable), `consistency` (list_append), `msg`; `run` is optional and is the final read-back
(run at the end of the same boot or of the recovery boot). In the `hydo/` folder the file
`checks/linearizable_<name>` or `checks/list_append_<name>` is the read-back, with
`# hydo: history=kv model=register` (or `consistency=...`) in its header. They become top-level
`checks:` entries, not invariants. Example: `examples/redis-composed-hist/`.

**Records of the `first` commands.** A `first` command runs in provisioning, before the
snapshot every schedule starts from. By default each run starts with empty `$HYDO_ACKED` and
`$HYDO_OUTCOMES`, so an operation that a `first` command made and recorded there is not among
the run's records. A check that compares the client's records with the system's totals then
sees the seed's operations as counted twice. With `test.first_records: true` the run's files
keep the lines the `first` commands wrote, and the run's own lines follow them. They are also
carried into the recovery boot after a power cut, as the run's are.

**Environment of a command.** Everything an invariant sees (`HYDO_ACKED`, `HYDO_OUTCOMES`,
the manifest's `env:`), plus `HYDO_CMD` (its id), `HYDO_CMD_ID` (its entry number, unique in
a run: a good key for the operation), `HYDO_ROUND`, and `HYDO_SEED` (a number from the
composition's random stream, for the command's own choices: which account, how much). Its
output goes to `/tmp/hydo/compose/log.<entry>`; `HYDO-ASSERT` lines it prints are forwarded to
the console (the SDKs write to the console directly).

### How a composition runs

The plan of a run is a pure function of `W=` and the command list (the hydo-composer crate's
plan; the same code in awk in the guest, checked by that crate's `tests/awk.rs`): for each of `steps`
rounds, either a serial driver (1 round in 4 when there are parallel drivers), or 1..q
parallel drivers drawn with repetition, plus an anytime command in 1 round of 3; or, in a
singleton run, the singleton in round 0. Each entry gets its own `HYDO_SEED`. Round r starts
`r x round_ms` of guest time after round 0 (later when a fault point held it); a command keeps
running across later rounds and fault points until it ends, so faults land mid-command.
Rules while running: at most `p` commands at once; parallel drivers wait while a serial or
singleton driver runs; serial and singleton drivers wait until no other driver runs. At a
fault point before round t the composer stops starting rounds, hydo applies the fault,
then round t starts. After the last round the composer waits for the running commands
(`drain_timeout`), kills what is left, and the run continues as before (heal, restart,
`eventually` commands, checks, verdict). At a power cut everything freezes as before.

**`W=` (guest token, the explorer draws it; hand schedules may use it):**
`W=<seed, hex>[,p<concurrency>][,q<per round>][,r<round ms>][,n<max commands>][,t<budget ms>][,x<entries>][,o<commands>]`,
where `x` lists plan entries not to run and `o` commands never to run, by id joined with `+`
(`oparallel_driver_set+serial_driver_rewrite`; the shrinker writes ids) or, in schedules from
before M98, by index in id order as `3.5-9.12`. Without `W=` the guest runs seed 0 with the
manifest's defaults. This seed form is what the explorer draws; the shrinker's output and saved
regressions use the resolved form (below, "Stable compositions"). `hydo explore`
puts a `W=` on every schedule of such a plan, from its own random stream, so every other
field equals the schedule without it (`--no-compose`: no `W=`); manifests without a test plan
get exactly the old schedules. The shrinker tries, in order:
one command never run (`o`), half the commands (`n`), no concurrency (`p1`, then `p-1`), the
first half of the entries dropped (`x`), single entries (when 8 or fewer are left); the report
prints the minimal composition round by round.

**Console lines** (one write each; the explorer and reports read them):

```
HYDO-COMPOSE plan W=0000002a,p4,q2,r100 seed=42 p=4 q=2 r=100 n=0 rounds=20 entries=34
HYDO-CMD start i=3 r=2 kind=parallel_driver cmd=parallel_driver_transfer
HYDO-CMD end i=3 cmd=parallel_driver_transfer rc=0 ms=30 status=ok      (ok|failed|timeout|violation|killed)
HYDO-CMD skip i=30 r=17 cmd=... budget_ms=2000
HYDO-COMPOSE done started=34 ok=34 failed=0 timeout=0 violation=0 killed=0 skipped=0
```

plus `HYDO-ASSERT-DECL`/`HYDO-ASSERT` records: `compose.<id>.succeeded` (sometimes: the
command exited 0 at least once; NOT EXERCISED says the test never got that operation through)
and `compose.<id>.no_violation` (always_or_unreachable). The invariant `compose.commands`
(first in the verdict order) fails on an exit 100 and otherwise reports the counts.

### Regressions

`hydo/regressions/<name>.schedule` (or `test.regressions`): comment lines, `# expect: ok`
(default: the bug stays fixed), `# expect: violation` (a known open bug still fails) or
`# expect: fp=<16 hex>` (bit for bit), and one schedule line. `hydo build` writes them beside
the image, as `<image>.regressions.json`, and not into it. So saving or editing a regression,
even a comment, does not change the image's bytes or the runs of the other regressions, and an
`# expect: fp=` line can hold the fingerprint of the image it is replayed on. `hydo repro
--regressions [IMG]` replays the regressions of that file from fresh boots, and exits 1 if one
is not as expected; keep the file next to the image when you copy it. An image built before the
fingerprint epoch 4 carries its regressions inside (`/hydo/regressions/` and
`/etc/hydo/compose.json`), and hydo replays those. A `test.regressions` entry in hydo.yaml is
part of the manifest, which the image carries, so keep saved regressions in the folder.
`hydo save <explore dir>` writes an exploration's minimal schedules there (with
`expect: violation`; change it to `ok` once fixed).

A regression that needs other build parameters than the project's defaults names them on a
`# params: <name>=<value> ...` line (Milestone 355, a format-1 addition; `params:` in a
`test.regressions` entry). `hydo build` refuses a name that `params:` does not declare, and when
the build has other values it warns and names the `hydo build --set` that makes the
regression's image. `hydo repro --regressions` replays such a regression only on an image built
with its values (the image's `/etc/hydo/params`). On another image it prints `SKIP` with that
build command, and the summary counts it apart. `hydo save` writes the line itself when the
manifest has `params:`, with every value the exploration's image was built with (Milestone 360;
the defaults too since Milestone 363). For example, a finding that needs the client's other mode
keeps its own build:

```
# params: mode=master
# expect: violation
disk=none dseed=0 | run T=17:-300 W=740c6cfa,p1,q3,r500
```

A file without the line is read as before, so the other regressions and `<image>.regressions.json`
keep their bytes.

### Stable compositions (command ids)

A seed-form `W=` composes by drawing positions in the plan's sorted command list, so adding,
removing or renaming a command changes what it composes. Saved regressions therefore do not use
it. Every command has a stable **id**, `<kind>_<name>`: the file name in `hydo/workload/`, or
`kind` and `name` in the plan (an SDK's attribute name). Ids are unique; `hydo-build` refuses a
duplicate, and `hydo-test` refuses two drivers with the same name.

**The resolved form** lists the composition itself, with commands by id:

```
W=:p2,r200[,t<budget ms>],c<id>+<id>...,<entry>.<round>.<k>.<seed>,...
   e.g. W=:p2,r200,cparallel_driver_transfer,7.4.0.721476632,8.4.0.40276333
```

`p` and `r` are concurrency and round length, `c` is the table of the ids used, and each entry
gives its entry number (`HYDO_CMD_ID`), its round, its command (an index into `c`) and its
`HYDO_SEED`. The guest looks the ids up in the image's list, so the order of the list and the
commands added to it do not matter, and nothing depends on how a seed maps to positions (a later
hydo may draw differently and old regressions still replay). It runs exactly these entries,
in this order, with the same timing rules as the seed form.

**The saved form** `W=@<key>` names a resolved composition by a hash of its text (12 hex digits).
A regression file carries the resolved form on a `# compose: <resolved form>` line, which
`hydo build` writes beside the image with the regression, and the host reads it from there when
a run names its key; it is used when the resolved form would make
the schedule's guest part longer than 500 bytes (the engine's limit is 511).

**Where each form appears.** The explorer draws the seed form. After shrinking, it turns the
minimal composition into the resolved form and runs that twice; when it fails the same way, the
resolved schedule is the reported minimal schedule (`exploration.json` `shrinks[].stable`,
`stable_schedule`, `contents`). Otherwise (the resolved run is a different run: the guest starts
round 0 at another time, so a timing-sensitive failure may not recur) the report keeps the seed
form and says why (`stable_note`), and `hydo save` writes that seed form with its command list
(`# commands:`, the old index form below): it replays the failing run exactly while the list is
unchanged, and by id once the list changes. `hydo save` writes:

```
# found by `hydo explore` (seed 6): violation total_conserved
# composition: r4: parallel_driver_transfer, parallel_driver_transfer
# command-sha: parallel_driver_transfer 549e0b6d2561dc5b
# expect: violation      (change to ok when the bug is fixed)
disk=none dseed=1d0b14e4db018fed | run W=:p2,r200,cparallel_driver_transfer,7.4.0.721476632,8.4.0.40276333
```

(a long composition: `W=@<key>` and a `# compose:` line). In `test.regressions` the same fields
are `compose:` and `contents: {<id>: <hash>}`.

**What the replay checks** (`hydo build` warns, `hydo repro --regressions` acts):

- a command the composition uses is not in the plan: that regression FAILS without running, with
  a message naming the command and the plan's commands now; a `W=` naming a missing command in
  any other run fails the knob step in the guest (`HYDO-COMPOSE error: ...`, verdict
  `HYDO-ORACLE: ERROR knob W=... failed`);
- an entry's round is not below `workload.steps`: the same failure;
- a used command's content changed since the save: a warning. The content hash is the first 16
  hex digits of SHA-256 of the file (`hydo/` folder), the plan's `content:` (an SDK's hash of the
  function, `hydo-test`), or else of the command's `run` and `timeout`. Helpers the command
  sources or calls are not covered.

**Old regressions.** A regression in the seed form with `# commands: <ids>` (what `hydo save`
wrote before M98: the list at save time; `commands:` in `test.regressions`) replays against that
list: when the plan's list differs, `hydo build` resolves the composition with the saved list
and stages the resolved form, so it runs the commands it ran when saved. A seed form without a
saved list still composes from the current list, with a build warning. The project format stays
`format: 1`: old plans read the same, and a new plan's only new key (`content:`) is refused by
an older hydo as an unknown field (additions only: "The project format").

## Reading the stores (`hydo-read`, `hydo-check`)

Cross-service invariants need "what is in this table / on this topic / under this key". Instead
of writing that reading code in shell for every manifest, a check can call two ready-made
commands (source: `hydo/crates/hydo-read`; one static Rust binary, `hydo-check` is a symlink to it):

- `hydo-read <store> <args>` prints what a store holds as JSON Lines, one record per line,
  keys sorted, lines sorted bytewise (Kafka, Redis lists and sorted sets keep the store's
  order). Exit 0 = read, 2 = could not read (the store is down, the table or topic does not
  exist, a timeout; also a wrong command line). Every read has a deadline (`--timeout <s>`,
  default 30).
- `hydo-check <check> <sources>` compares readings and prints ONE explanation line (the last
  line of its output, which hydo puts into the invariant's `HYDO-ASSERT` details and the
  `HYDO-ORACLE` verdict). Exit 0 = holds, 1 = violated, 2 = could not be evaluated: exactly the
  invariant contract above, so a check is one command.

| store | command | records |
|---|---|---|
| MySQL | `mysql <dsn> "<query>"` | one per row, `{"<column>": "<text>" \| null}` |
| PostgreSQL | `postgres <dsn> "<query>"` | the same (booleans `"true"`/`"false"`, times RFC 3339 UTC) |
| Kafka | `kafka <bootstrap> <topic>` | every record of every partition from the log start to the high watermark: `partition, offset, key, value, timestamp_ms`; never creates the topic; a missing topic is "could not read" |
| Redis | `redis <addr> get <key>...` / `scan <pattern>` / `hgetall\|smembers\|lrange\|zrange <key>` / `cmd <word>...` | `{key, value}` (null = missing) / `{key, type, value}` of every matching key of any type / one per field or member |
| etcd | `etcd <endpoint> get <key> [--prefix] [--serializable]` / `status` | `{key, value, create_revision, mod_revision, version}` / `{endpoint, revision, raft_index, raft_term}` (the v3 JSON gateway on the client port) |
| hydo | `hydo acked\|failed\|told-failed\|unknown` | `{id}` from `$HYDO_ACKED`, `$HYDO_FAILED`, failed minus acked, last outcome `unknown` |
| files | `file <path>` / `jsonl <path>` / `range <from> <to>` | `{line}` / saved `hydo-read` output / `{n}` |

DSNs: MySQL `user:pw@tcp(host:port)/db` (the Go driver's form) or `mysql://user@host:port/db`;
PostgreSQL `postgres://user@host:port/db?sslmode=disable`; Redis `host:port` or
`redis://:pw@host:port/db`; `--base64` prints Kafka and etcd keys and values in base64.

Checks (A is `--left` or `--in`, B is `--right`; items are compared as strings):

| check | holds when | typical use |
|---|---|---|
| `subset` | every item of A is in B | every acknowledged order is in the database |
| `equal` | A and B hold the same items | two replicas agree |
| `exactly-once` | every item of A occurs exactly once in B (B as a multiset) | every acknowledged order is on the topic once |
| `disjoint` | no item of A is in B | nothing the client was told failed was applied |
| `no-duplicates` | no item occurs twice in `--in A` | a topic without duplicates |
| `count` | the number of records of `--in A` is `--eq N` / `--min N` / `--max N` | no rows with a wrong amount |
| `never-wrong-value` | every key `--cache C` holds has the value `--truth T` has for it; a key missing from C is fine, a key T does not have is wrong (`--allow-orphans`: fine) | a cache versus the source of truth |

A **source** is one argument: an optional `name=` (used in the explanation), the `hydo-read`
words, and a projection: `--field F` (the item; default the only field, else `key` for
Kafka/Redis/etcd, `line`, `id`, `n`, else a field named `key`), `--item 'T'` (the item is the
template T with `{F}` replaced by field F: `--item 'k:{id}=v{id}'` against `--item '{key}={value}'`
compares keys and values at once), `--key F --value F` (for
`never-wrong-value`; default `key`/`value`), `--strip-prefix P` and `--add-prefix P` (to make
`order:5` and `5`, or `c5` and `5`, compare equal). Quote the source for the shell and the
query inside it with the other kind of quotes:

```yaml
invariants:
  - id: order.in_kafka_once
    msg: every ACKed order is in the Kafka topic exactly once
    cmd: >-
      hydo-check exactly-once --unreadable violation --left 'acked=hydo acked'
      --right 'kafka=kafka 127.0.0.1:9092 orders'
  - id: redis.cache_never_wrong
    type: always_or_unreachable
    cmd: >-
      hydo-check never-wrong-value
      --cache 'redis=redis 127.0.0.1:6379 scan "order:*" --strip-prefix order:'
      --truth 'mysql=mysql hydo:@tcp(127.0.0.1:3306)/ "SELECT id, amount FROM stack.orders" --key id --value amount'
```

The explanation names the first offending item in a fixed order (numbers numerically, then
strings bytewise) and the count, e.g. `disjoint violated: 1 item of told_failed is also in kafka: 11`
or `exactly-once violated: acked c4 is in categories 0 times (of 20 in acked); missing 1: c4`.
Options: `--unreadable violation` turns "could not read a source" into a violation (exit 1) --
for a final check after recovery, where an unreadable store is itself lost data; `--oracle` ends
with a `HYDO-ORACLE: OK|VIOLATION|ERROR <explanation>` line (for a program or script that is not
run by hydo); `--id <id> [--type <t>] [--msg <m>]` also prints a `HYDO-ASSERT-DECL` and a
`HYDO-ASSERT` record (`details`: `check`, `first`, `explanation`), on stdout or `--console
/dev/ttyS0`; `--show N` lists up to N offending items (default 5).

**In the test composer.** A check of a composed plan is the same command: a `test.checks` entry
`run: [hydo-check, count, --eq, "5", --in, 'accounts=redis 127.0.0.1:6379 scan "acct:*"']` (argv,
exec'd) or a string, or an executable `hydo/checks/<kind>_<name>` that ends with
`exec hydo-check ...`; exit status and last line mean the same there.
Example: `examples/redis-composed-read/hydo/`.

**Staging.** `hydo-build` copies the binary to `/bin/hydo-read` and adds the `/bin/hydo-check`
symlink only when some command of the manifest calls `hydo-read` or `hydo-check` (descriptions
and `msg:` do not count; `test:` entries count, and so does any file in the plan's `hydo/`
folder that contains the name, a script or a compiled program); every other manifest builds a
byte-identical image. Build the binary
first with `hydo/crates/hydo-read/build.sh` (Rust 1.90.0, static musl, byte-reproducible on a given
build host; it writes `build/hydo-read` for x86_64 and `build/hydo-read-arm64` for `--arch arm64`,
or point `HYDO_READ_BIN` / `HYDO_READ_BIN_ARM64` at them; the Linux release ships the x86_64 one and the Mac release the arm64 one as
`guest/hydo-read`); example `hydo/onboard/examples-mac/redis/hydo-read.yaml`. From a program under test (an SDK, not
an invariant), run the same binary with `--id`/`--console` so the record reaches the console.
Examples: `examples/stack/hydo-read.yaml`, `examples/miniflux/hydo-read.yaml`; tests against real
stores: `hydo/crates/hydo-read/native-test.sh`.

### gRPC faults (a fault proxy in front of a gRPC service)

A proxy with `protocol: grpc` (`proxies:`, above) sits between a gRPC client and a gRPC service. It is a streaming HTTP/2
proxy (cleartext HTTP/2 with prior knowledge, what gRPC clients speak without TLS): every call is
forwarded to the service as it arrives, message by message in both directions, so unary,
client-streaming, server-streaming and bidirectional calls all pass, and a fault can act after the
service has answered or in the middle of a stream. The client must dial the proxy's `port:`
(usually an environment variable or flag of the client); the service keeps its own port.

```yaml
proxies:
  - name: orders
    protocol: grpc
    port: 50052                 # the client dials this
    to: 127.0.0.1:50051         # or service: <name> (a service with a port:)
    ref: pb:1                   # the business reference: field 1 of the request message
    routes:                     # optional: name methods, so a fault can target <proxy>.<route>
      - {name: place, path: /hydo.OrderService/Place}
```

Faults are `H=` tokens (`H=<proxy>[.<route>]@<from>-<to>:<rule>[,<rule>...]`, on while workload
steps `[from,to)` run, off when fault injection ends), with these rules on a gRPC proxy:

| rule | what the client sees | did the server act? |
|---|---|---|
| `drop` | no answer; it waits until its deadline (or the fault ends, then its stream is reset) | yes: forwarded, the answer is discarded |
| `status=<code>` | that gRPC status, at once | no (not forwarded) |
| `status=<code>,effect=yes` | that status, after the server has finished | yes |
| `delay=<ms>` | the server's answer, ms of guest time late (past its deadline when ms exceeds it) | yes |
| `reset` (`reset=stream`) | its HTTP/2 stream reset (`INTERNAL`, RST_STREAM) when the server answers | yes |
| `reset=conn` | its TCP connection reset when the server answers: every call on it fails (`UNAVAILABLE`), the client reconnects | yes |
| `cut=<n>` | n response messages, then its stream reset (`dir=req`: n request messages reach the server, then both halves are cut) | partly |
| `hold=<n>` | n messages, then nothing more in that direction until the fault ends (then the stream continues) or the client gives up | partly |

`<code>` is a name (`UNAVAILABLE`, `DEADLINE_EXCEEDED`, `RESOURCE_EXHAUSTED`, `INTERNAL`,
`ABORTED`, or any other gRPC code name) or a number. `effect=no` on drop, reset or delay means the
call is not forwarded at all. `delay=` combines with any other rule (the delay comes first).
Which calls a rule acts on:

- `<proxy>.<route>`, or `rpc=<name>` on the proxy (`Method`, `Service/Method` or `/pkg.Service/Method`): one method;
- `call=<a>` or `call=<a>-<b>`: the a-th (to b-th) call of a method through this proxy, counted from 1
  since the guest booted (every call counts, faulted or not; the recovery boot after a power cut counts again from 1);
- `p=<1..100>` with an optional `seed=<n>`: that share of the matching calls; which ones is a hash of
  the token text and the call's index under the rule, so `seed=` picks another set.

Every decision is a pure function of the token and the order in which calls arrive, which hvx
makes deterministic: a schedule gives the same faults on every run. `rpc=`, `call=`, `cut=`,
`hold=`, `dir=` and `reset=conn` act on gRPC proxies only (hydo-world refuses them elsewhere);
on a gRPC fake (`fakes:` with `protocol: grpc`) select calls by route, with `status=`, `delay=`,
`drop` and `reset`.

**Records.** Each call gives two records in `/tmp/hydo/world.log`: at arrival `kind=req` (as for
every proxy, with `call=<k>`; `fx=1` = forwarded), and at its end

```
kind=call ep=orders route=place path=/hydo.OrderService/Place ref=7 call=8 req=<seq of the req record>
          status=<what the client got> server=<1|0|?> upstream=<the server's status> msgs=<in>/<out> out=fwd+drop
```

`status` is the gRPC status the client received (a number), `rst` (stream reset), `conn`
(connection reset) or `none` (the client gave up before any answer). `server=1`: the server
answered, so it acted; `0`: the call never reached it; `?`: forwarded, no answer from the server.
"The server acted, the client saw a failure" is `status` other than 0 with `server=1`; a history
or side-effect check can join these records with the client's own outcomes by `ref`.
`hydo-world check calls <proxy>[.<route>]` prints the four counts (answered OK; failed after the
server acted; failed before reaching it; failed, server's part unknown) as a HYDO-ORACLE OK line
(it always holds, so it can be an invariant that only reports). The console summary before the
verdict shows each `call` record.

**Explorer.** `hydo explore --grpc-faults` draws up to two such tokens per schedule on the
manifest's gRPC proxies, from its own random stream: without the
flag every schedule string is byte-identical. The shrinker drops a
token, narrows its window, and removes `call=`, `rpc=`, `p=`/`seed=`, `dir=req`, turns
`reset=conn` into `reset` and halves `cut=`/`hold=`. Example: `examples/stack-grpc/`.

**Code.** gRPC proxies are served by `grpc.rs` of `hydo/crates/hydo-world` (`serve_grpc_proxy`,
`call`), not by `handle()`; the gRPC-only rule keys are parsed in `rules.rs` (`parse_ext`), the rule
with the extra filters is picked by `grpc_rule` (`world.rs`), and `grpc.rs` implements `check
calls`. gRPC fakes still use `handle()`.

Limits: cleartext HTTP/2 only (no TLS); the client must be pointed at the proxy; a `ref:`/
`idempotency:` taken from the message (`pb:`) reads the call's first message before the decision
(a protobuf field holding its default value, such as an id of 0, is absent, so the ref is empty);
messages up to 64 MiB; compressed messages are passed through and counted, not decoded. A
known flaw, kept from the first version and to be fixed later (docs/OPEN-ITEMS.md open item 33): when the
real service answers a call trailers-only (an error status and no message), the proxy forwards
the status in the first headers and ends the stream without trailers, so the client probably
reports INTERNAL instead of the service's status; the call record's `status=` and `upstream=`
show the service's code.

## Error logs as findings (`errors:`, `hydo/known-errors.yaml`)

An invariant checks what you thought of. A service that writes an error line to its log while the
invariants still pass is often the first sign of a bug nobody wrote a check for. With `errors:` in
the manifest, hydo reports every KIND of error line a run produced, compares the kinds with a
reviewed list of expected ones, and reports the new ones as findings of their own.

**In the run** (only for a manifest with `errors:`; until M136 the shell extension
`hydo-init-errlog.sh` did this inside the guest, now the host controller reads the logs out of the
guest and computes the same records). Each covered service has its stdout/stderr log (captured
for every service; a restart's rotation into `<svc>.log.old` is followed), the output of its
`setup:` command, and the files in `errors.files` (MySQL's `log-error=` file, a Java service's own
log file). At the end of every boot -- just before the verdict line, or at a power cut just
before the frozen state is handed over (the services are stopped first) -- the error lines are
picked, each is reduced to a **template**, and one record is printed per (service, template):

```
HYDO-ERRLOG {"svc":"mysql","src":"/tmp/mysqld.err","n":2,"at":"12,end","tpl":"<time> # [ERROR] [MY-012592] [InnoDB] Operating system error number # in a file operation.","ex":"2026-01-01T00:00:12.345678Z 0 [ERROR] ..."}
HYDO-ERRLOG-SUM {"boot":"first","steps":30,"lines":3,"kinds":2,"shown":2}
```

- Which lines: `format: auto` (the default) takes an upper-case level word (`ERROR`, `FATAL`,
  `CRITICAL`, `PANIC`, `SEVERE`, glog's `ERRO`/`FATA`; MySQL `[ERROR]`, PostgreSQL `ERROR:`,
  log4j/logback), `Error:`/`[Error]`, logfmt and JSON levels (`level=error`, `"level":"error"`),
  bracketed `[error]`, Go's `panic:` and `fatal error:`, and exception lines (`x.y.FooException:
  ...`, Python's `ValueError: ...`) -- except an exception inside the stack trace of an error line
  just counted. `level: warning` adds warning lines. `format: redis` takes Redis's `#` lines (its
  most severe level). `format: none` takes only `match:`. `match:` adds lines, `ignore:` removes
  them (POSIX extended regular expressions, as busybox awk reads them). Lines starting with
  `HYDO-` are never errors.
- The template: user `normalize:` patterns first, then timestamps and dates (`<time>`, `<date>`),
  uuids (`<uuid>`), `0x...` and long hex runs (`<hex>`), ids (`<id>`), and numbers (`#`). An id
  is a mixed token of 16 characters or more; a token of 8 to 15 letters and digits that changes
  between digits, capitals and small letters at every second character (`qjGcd4lJvd`, not
  `thread12`); or the value after a trace, span, request or correlation key
  (`trace-id=FXkZAHyuua`, `'request_id':'r7Kd2xQ'`) of six characters or more with a digit or
  with capitals and small letters. Every number becomes `#`, except an error code after an
  upper-case prefix (`MY-012592`, `ORA-00942`), a number after `errno`/`code`/`error`/`status`, and a port below the ephemeral
  range after an IPv4 address, `localhost` or a service name (`127.0.0.1:3306` becomes
  `#.#.#.#:3306`; the client side `127.0.0.1:54321` becomes `#.#.#.#:#`). Lines that differ only
  in times, counters, ids and client ports give one template, and so one kind in every run.
- `at`: when the lines were written. `s` = before the workload (boot, provisioning; the same in
  every schedule), a number = the workload range that starts at that step (ranges are split at
  every fault boundary), `end` = after the last step (healing, retry, final invariants), `r` = the
  recovery boot after a power cut.
- Record text has no backslash, double quote or control character (written `/`, `'`, space) and
  no `hydo-`/`HYDO-` (written `hydo_`/`HYDO_`), so a log line can never look like a harness
  marker. At most `errors.max` (default 40) kinds per boot are printed; the summary says how many
  there were.

**On the host** (the hydo-errors crate, used by `hydo explore`, `hydo run`, `hydo repro`
and `hydo errors`). A kind's **signature** is the first 12 hex digits of
`sha256("<service>\n<template>")`. The known list is `hydo/known-errors.yaml` (or
`./known-errors.yaml`; `hydo explore --known-errors FILE`, `hydo run --known-errors FILE`). It is
NOT part of the image: accepting a kind changes no image and no fingerprint, and a run's findings
are a pure function of its consoles, its schedule and the list.

```yaml
format: 1
unknown: report            # report (default): a new kind is a finding of its own
                           # fail: it also turns an OK run into "VIOLATION error-log [svc] <template> (<sig>)"
known:
  - sig: 0c1f2e3d4a5b      # one kind (as `hydo errors list` prints it); or
    match: 'Connection to node # .* could not be established'   # a regular expression on the template
    service: kafka         # optional: only this service's kinds
    with: [C]              # optional: only in runs whose schedule has one of these faults
    during: [K=kafka]      # optional: only for lines written while one of these faults was on
    reason: "Kafka's clients retry while the broker restarts"   # required: why it is expected
    by: team              # optional: who decided (hydo errors accept writes it only with --by; it always writes date:)
```

Fault patterns: `K` (any kill), `K=mysql`, `P=redis`, `N=kafka`, `O=`, `X=`, `F=`, `H=payments`,
`C` (a power cut: `C=` or the flush cut `cf=`), `T` (a clock jump), `disk` / `disk=ioerr` (a disk
fault), and knob values such as `R=everysec`. A line is "during" a fault when its range lies
between the step the fault starts and the step it is lifted, inclusive -- so the range right after
a restart or a resume, where the service recovers, is part of it. A power cut or a clock jump
lasts to the end of the run, including the recovery boot; a disk fault covers the workload. A kind
is known when one entry covers every one of its occurrences in that run.

**The explorer** (`hydo explore`) adds, only for images with `errors:`, an `error-log` finding per
kind (status `new` or `known`) and the analysis (`error_logs`) to each run's record in
`events.jsonl`, the error kinds of the exploration to `exploration.json` (`error_kinds`), and a
section "Error logs" in `report.md`: each new kind with the number of runs, the first seed and
schedule that produced it, an example line, and -- unless `--no-shrink` -- the smallest schedule
in which the kind is still new (the shrinker that minimises violations, with "the kind is still
new" as its test; at most `--errors-shrink N` kinds, default 8), run twice (both fingerprints, and
whether the kind appeared in both). `--errors fail` (or `unknown: fail`) also makes each such run
a failure, grouped, reproduced and shrunk like a violation. A cached run (`HYDO_EXPLORE_CACHE`) is
compared again with the current list.

**Triage** (both release CLIs):

```
hydo errors list [DIR]                       # the kinds of an exploration (default hydo-out/explore) or a run dir
hydo errors accept 0c1f2e3d4a5b --reason "the startup banner" [--by NAME] [--with C] [--during K=kafka]
                   [--from DIR] [--file hydo/known-errors.yaml]
hydo errors check                            # validate the list
```

`accept` appends one entry per kind (with its template and an example line, for the reader) and
refuses to write a list that does not load. `hydo run` prints the run's new and known kinds and
reports them in `result.json` (`error-log` findings; `hydo errors list|accept --from <run dir>`
reads them there).

Limits: the guest scans the logs at the end of each boot, so a kind's lines are counted, not
timed within a range; a log written somewhere not listed in `files:` is not seen; a service that
rotates its own log files by renaming loses the renamed part; multi-line messages count by their
first matching line; the templates are heuristics (a project-specific id that does not look like
a number, hex or one of these ids needs a `normalize:` pattern).

## YAML subset

The build machine has no YAML library, so `hydo-build` parses a subset: block mappings and
sequences, `- key: value` mapping items, `|` / `|-` literal and `>` / `>-` folded blocks,
flow `[a, b]` and `{k: v}`, single- and double-quoted strings, integers, `true`/`false`,
comments. Since Milestone 316 it also reads anchors (`&name` before a value), aliases (`*name`
as a whole value) and `<<` merge keys, as PyYAML's `safe_load` does: a mapping's own keys win
over merged ones, and in `<<: [*a, *b]` the earlier mapping wins. An alias needs its anchor
earlier in the file. As in a Compose file, a top-level key that starts with `x-` is an
extension field: it can hold an anchor (`x-common: &common`), and hydo drops it before it reads
the manifest's keys. Not supported: tags, multiple documents, multi-line plain scalars. A
`.json` file with the same structure is accepted as well.
Quote values YAML would otherwise turn into numbers or booleans when you mean a string
(`"1"`, `"no"`).

## Building and running

```sh
# with a release: hydo build path/to/hydo.yaml, hydo run, hydo explore (the quickstarts).
# In the repository: the hydo-build program (cargo build --release -p hydo-build; it takes the
# command line of the Python tool it replaced); on the build machine tool paths default
# to build-stack.sh's pins
HYDO_SEEDRNG=~/hydo/build/hvx_seedrng hydo-build path/to/hydo.yaml
hydo-build path/to/hydo.yaml --set version=3.51.3   # a build parameter
hydo-build path/to/hydo.yaml --check         # validate only
hydo-build path/to/hydo.yaml --print-shell   # show the compiled manifest
# -> build/explore-ob-<name>-disk.img; copy it to ~/hydo/build on the bare-metal machine, then:
~/bin/hvx-run sudo target/release/hydo-hvx one ~/hydo/build/bzImage ~/hydo/build/initramfs-kafka.cpio.gz \
    ~/hydo/build/explore-ob-<name>-disk.img <outdir> "disk=none dseed=1 | run C=12"
hydo-explore --image explore-ob-<name>-disk.img --seeds 1-50 --out <dir>   # cargo build --release -p hydo-explore
```

Guest RAM: the explorer reads `guest.ram_mib` from the manifest inside the image (or from
`--manifest`) and starts the engine with `--ram-mib N`; `hydo explore --ram-mib N` overrides it.
The size is not part of a schedule, so a hand run of a non-default image needs the same flag:
`~/bin/hvx-run sudo target/release/hydo-hvx --ram-mib 2048 one ...` (the report's repro line
includes it; `hydo-hvx` is the run engine as a program, M137).
Out-of-range values are rejected by `hydo-build`, the explorer and both engines.

Guest CPU: `guest.cpu: v3` makes the explorer start the engine with `--cpu v3` (hvx flag
`HVX_VM_X86_64_V3`; on the KVM engine its v3 CPUID, on a host with AVX2): the guest sees AVX/AVX2,
FMA, BMI1/2, F16C, LZCNT, MOVBE and XSAVE (x87|SSE|AVX only, no AVX-512), which prebuilt x86-64-v3
binaries and images built for Haswell/Broadwell need.
`hydo explore --cpu v3|v2` overrides it. Like the RAM size it is not in the schedule, so a hand run
needs `--cpu v3` too (the report's repro line includes it). Without the key nothing changes.
`guest.cpu_cache` (the default since fingerprint epoch 2) adds `--cpu-cache on` to the engine's
options in the same way (hvx flag `HVX_VM_CPU_CACHE`; on the KVM engine its table with the cache
leaves). `hydo run`, `hydo repro` and `hydo explore` read it from the image's manifest, and an
absent key by the epoch in the image's record.

Several vCPUs (hvx; the KVM engine since Milestone 219, docs/design/kvm-vcpus.md): `hydo run
--vcpus N`, `hydo repro` and `hydo explain` take the count (1..8; default 1, or
`HVX_EXPLORE_VCPUS`), and on hvx `--turn-margin N` sets the scheduler's turn-end margin. On hvx the
vCPUs take turns of exactly `q=` guest branches; on KVM turns of `q=` VM exits (default 256), with
the SMP guest kernel `bzImage-kvm-smp`. `q=` is a host token of the schedule, so the turn length is
in the schedule and the vCPU count is not. A run's `result.json` records both
options (`engine.args`), so `hydo repro <run dir>` repeats them, and an exploration's "by hand"
lines carry them. `hydo explore --vcpus N --turns` draws turn lengths, and `--sweep turns`
searches the turn lengths of one schedule for the lengths where the verdict changes, on KVM in
exits since Milestone 227 (`hydo guide flaky-tests`). Since M205 several vCPUs run
with the host-call port: the engine reads the port's records at every return of a run call.

Inside the image: `/etc/hydo/hydo.yaml` (the manifest as written), `/etc/hydo/manifest.sh`
(compiled), `/etc/hydo/prelude.sh` (env + shell helpers), `/etc/hydo/control` (`agent 1`: boot
under the host's lock-step control), `/etc/hydo/image.json` (the guest kernel the image was built
for, by sha256, and the fingerprint epoch; since M155) and `/sbin/init` (the pinned `hydo-agent`;
on arm64 `/init`). Next to the image, `hydo build` writes `<image file>.json`: the hydo version
and commit that built it, the manifest's sha256 and the service images' digests. A run boots the
kernel the image names and refuses to run when this hydo does not have it (`hydo/PRODUCT.md`, "An
image keeps working after hydo is upgraded").

## Limits of v1

- The kernel command line is the explorer's. Guest RAM is per image (`guest.ram_mib`), at most
  8192 MiB on every engine. On x86_64 the first 3 GiB sit below the 4th-GiB MMIO hole and the
  rest from 4 GiB (the guest's e820 map says so; Milestone 179). Each running guest takes its
  whole `guest.ram_mib` of the host's memory: `hydo explore` sizes its pool from it and from the
  host's available memory (and keeps snapshots in files when they do not fit), and `hydo run`
  refuses a guest that does not fit.
- Images are files on the build machine (no registry pulls); one root per image service, not
  a merged root (with `root.share_images: true`, services of one image share its unpacked
  tree; `hydo compose` writes it for them, and it is opt-in because it changes the image's
  bytes). `hydo build` and `hydo build
  --check` estimate each image's unpacked size from its layers and warn, with the estimate in
  MiB, when the root partition and the data disk exceed the 4,096 MiB that hvx takes
  (Milestone 324; 32,768 MiB with a module that has the sparse disks of Milestone 451, and on
  the KVM and Mac engines since Milestone 505). On the Mac they warn when the whole root does not fit in the guest's RAM:
  the image services' trees, hydo's own files, and the compressed root, which the kernel holds
  while it unpacks the root into a tmpfs of half the RAM left (Milestone 338). `hydo build`
  also measures the staged root itself. No xattrs/capabilities or devices from layers (FIFOs
  since Milestone 316).
- An image's hard links stay links in the root from the fingerprint epoch 5 (Milestone 338).
  Before, each path of an arm64 root was a whole copy: the 400 applets of the busybox image
  took 446 MiB of guest RAM, and 14 MiB with the links.
- The guest console keeps 64 KiB per VM on hvx (the kernel module's buffer; `hydo run` warns
  when a run wrote more) and 4 MiB on the KVM engine and the Mac: a workload that prints every
  acknowledged id should print short ids, or the done marker can be lost.
- One data disk, ext4. The workload's step count is the unit of fault placement.

## From Docker Compose

A business stack usually ships a `docker-compose.yaml`. `hydo compose` (or the `hydo-compose`
program, the same options) turns it into a starting `hydo.yaml`, so onboarding begins from
what the team already runs:

```sh
hydo compose docker-compose.yml [--out hydo.yaml] [--images-dir images]
        [--env-file F ...] [--profile P ...] [--use-env] [--no-resolve] [--lock FILE]
        [--network bridge|loopback] [--no-addr] [--from-docker]
sh fetch-images.sh            # written next to hydo.yaml: copies every image by digest with hydo-fetch-image (network, once);
                              #   x86_64 on Linux, arm64 on a Mac; `sh fetch-images.sh all` for both
# write the workload and the invariants (the generated file marks them TODO), then hydo build
```

The importer needs network only to resolve image tags (it asks the registry directly, no
skopeo). A private registry gets the credential that `docker login` saved, found as Docker finds
it in `$DOCKER_CONFIG/config.json` (default `~/.docker/config.json`): the helper that
`credHelpers` names for the registry, else the `credsStore` helper, else an `auths` entry.
hydo-fetch-image uses the same credential, and neither prints or writes a secret. With
`--from-docker`, an image whose registry refuses or does not answer is saved from the local
Docker instead (`docker save --platform` for this machine's guest). Its lock entry
(`from_docker: true`) pins the file's digest, and `fetch-images.sh` saves a missing file again
with `hydo-fetch-image docker` and stops at another digest (`HYDO_ACCEPT_REBUILD=1` takes it, as
for a local build). A file that is there is compared with the local Docker's image under the
name (`docker image inspect --platform`). When a `docker build` or a pull gave the name another
image, the script saves it again and stops at the pin until `HYDO_ACCEPT_REBUILD=1`, and `hydo
build` warns with the command that does it. Everything it resolves is written to
`hydo-compose.lock.json`, so a second run needs no network and writes the same file; an image
that `fetch-images.sh` already copied is read from the file instead. It reads the Compose file
as YAML 1.1, as PyYAML's `safe_load` does (anchors, aliases and `<<` merge keys included); the
output of `docker compose config --format json` works as well. The written `hydo.yaml` sets
`guest.clock_start` to the day of the import, 00:00 UTC (`HYDO_INIT_CLOCK_START` names another
time), so that the guest's clock does not start before the images were built.
A bare `environment:` entry (`- POSTGRES_USER`) takes its value from `.env`, as in Compose. The generated manifest is checked with hydo-build's own
validator before it is written. Example: `examples/compose-voting/` (Docker's example voting app;
`hydo.generated.yaml` is the raw import, `hydo.yaml` the version with a workload and invariants).

A later run of the import over an existing `hydo.yaml` keeps the person's edits (Milestone 483).
The import keeps a copy of what it wrote beside the file, `.hydo.yaml.generated`, and merges the
new import with the file against that copy. A key that only the person changed keeps the person's
version, and a key that only the import changed takes the import's. A key that both changed is a
conflict between `<<<<<<<` and `>>>>>>>` lines, and the import exits with 1. A file without the copy
is not overwritten: `--base FILE` names the earlier import's file, and `--replace` writes the new
import and keeps the old file as `hydo.yaml.before-import`. The section "When the Compose file
changes" of `hydo guide workflow` gives the details.

| Compose | hydo.yaml |
|---|---|
| `services.<name>` | `services[]`, in Compose order. The name becomes `[a-z][a-z0-9_]*` (`my-api.v2` -> `my_api_v2`, used by fault tokens); the Compose name still resolves. Since Milestone 558 (tentative number), one note at the file's top lists the renamed services, the import prints it, and every message of the import names a renamed service by its hydo name with the Compose name in brackets (`service api_worker (Compose: api-worker): ...`; a pod of `hydo k8s`: `kv_0 (Kubernetes: kv-0)`). |
| `image:` | `image: {x86_64: images/<name>-<tag>-amd64.docker.tar, arm64: images/<name>-<tag>-arm64-oci}` + `image_ref: <name>:<tag>`. The tag is resolved to the index digest and the linux/amd64 and linux/arm64 manifest digests (recorded as comments and in the lock file); `fetch-images.sh` copies by those digests. An image given by digest (`name@sha256:...`) is checked against it. An image with only a linux/arm64 build (an image pushed from a Mac) takes its settings from that build. `hydo compose` warns that it runs on the Mac engine only, and fetch-images.sh stops on an x86_64 machine with that reason. |
| `command:`, `entrypoint:` | `cmd:`, `entrypoint:` as lists. A string is split into words as Compose does (no shell); `$$` is `$`. `entrypoint:` drops the image's CMD, as in Docker. |
| `environment:`, `env_file:` | `env:`. env files first (KEY=VALUE, `export`, quotes, comments; `required: false`), then `environment:`. A variable without a value (taken from the shell by Compose) is left out with a warning. A missing `env_file` with an example beside it (`<file>.docker` first, then `.example`, `.sample`, `.dist`, `.template`, `-sample` or `-example`, as Chatwoot keeps `.env.example`, Snipe-IT `.env.docker` and Joplin Server `.env-sample`, and `example.env` for `.env`, as Immich keeps it) gives the example's values, with a warning to check them (Milestones 437 and 499). A value of an env file is interpolated, from the file's own lines above it and the project's variables, as Compose does (`DATABASE_URL=postgresql://${POSTGRES_USER}:...`, Milestone 499). An app's empty secret that the documentation calls required or has a person generate gets a test secret, in Laravel's form (`base64:` and 32 bytes) when the documentation names `key:generate` (Milestone 499). Since Milestone 503 (tentative number), a missing env file without an example beside it takes the example of the same file name in the Compose file's folder, else in a folder above it up to the repository's top. Since Milestone 505 (tentative number), an example whose name goes on with the words of the Compose file's name counts too (`.env.docker.production` for `docker-compose.production.yml`; not an example of a `dev`, `local` or `test` setup that the Compose file's name lacks), and so does `.example.env`. A first administrator that the service's block leaves in comments (`# - DEFAULT_ADMIN_EMAIL=...` and `# - DEFAULT_ADMIN_PASSWORD=...`) gets hydo's test account: the user `hydodrive` (letters only, because Planka refuses a dash in a user name), `hydo-drive@example.com` and `Hydo-drive-pass-1`. This holds for a password variable whose prefix names an administrator or a first user, and for the variables of the same prefix that name the user. It does not hold for a database's or a mail server's variable, or in a store's image. |
| `${VAR}` interpolation | done with `.env` next to the Compose file (or `--env-file`): `${VAR:-d}`, `${VAR-d}`, `${VAR:?e}`, `${VAR:+r}`. The shell environment is NOT used (the manifest must not depend on who imports it); a variable found only there is reported. `--use-env` follows Compose. Without a `.env`, an example beside the Compose file (`.env.example` and the others above) gives the values, with a warning, as the project's guide copies it (Milestone 437). An unset application secret without a default (`ENCRYPTION_KEY`, `SECRET_KEY_BASE`, `APP_SECRET`, `JWT_SECRET` and the like, not the keys of other services such as `STRIPE_SECRET_KEY` or a `FALLBACK_` key) becomes the fixed test value `hydo-test-secret-<name>-0123456789abcdef0123456789abcdef`, with a warning: an empty one stopped Twenty's server. A required variable without a value (`${POSTGRES_USER:?err}`) that is no secret gets a test value by its name (Milestone 499). The value is `hydo`, a password, an address, or `http://localhost`. A required database URL points at the Compose file's PostgreSQL or MySQL service, with that service's user, password, and database. A default that holds another `${...}` is read to its matching brace. Since Milestone 505 (tentative number), a placeholder of the application's own secret in the example that stands for `.env` gets its test secret under the variable's own name, so that every service and a bound copy of the file see one value. A `.env` without any example, whose guide has a person write it one line at a time (`echo "KEY=..." >> .env` in the README), gets those variables with test values, for the interpolation and for each `env_file: .env`. |
| `working_dir:`, `user:` | `workdir:`, `user:`. A `user:` that a person must fill in is left out with a warning and a comment, and the service runs as its image's user: `UID:GID` (ntfy's file), a part in capitals that names a user or a group id (`PUID`, `MY_GID`), or an empty part from an unset `${UID}` (Docker Compose takes it from the shell of whoever runs it). A service whose user (its own or its image's) is not root gets a writable tmpfs on its home, `{tmpfs: true, dst: "~", copy_up: true}` (Milestone 427). Each of its folders on the data disk gets `owner: user`, so that an empty folder belongs to that user (Milestone 495, tentative number). |
| `ports:`, `expose:` | `port:` = the first CONTAINER port (`"8080:80"` -> 80). Without them, the port that the project names, in this order: the port that a service of the same image and command publishes first, when this service's words name it too; the port other services reach it on (`<name>:<port>` in their command, environment or mounted files); a port of the image's `EXPOSE` that its own command, environment or mounted files name; the port its healthcheck asks. Only then the image's first `EXPOSE`, except for a service that replaces the image's command when another service of the same image publishes that port, or when its command is a worker's (`sidekiq`, `celery`, `worker`, `queue`, `cron`, `scheduler` and the like): it gets no port (Chatwoot's Sidekiq got the port 3000 of Rails, Milestone 437). A comment says where the port came from. Network faults (`N=`/`O=`) act on that port. |
| (each service) | `network: bridge` and its own network namespace with `addr:` 10.89.0.11, .12, ... (see "Service networks"), and `/etc/hosts` (`root.text`, mounted into every image root) maps the Compose service names, `container_name`, `hostname`, network `aliases`, `links` aliases and `extra_hosts` to them (`host-gateway` -> 10.89.0.1). `--network loopback`: the Milestone 84 layout, one shared loopback network with `addr:` 127.0.0.11, .12, ... (link faults then act on nothing, see "Link faults"). `--no-addr`: one shared loopback network, every name -> 127.0.0.1, for a guest kernel without network namespaces. `hydo compose` passes it on no machine: on a Mac too it writes `network: bridge` and the addresses, and the build boots the Mac's second guest kernel, which has network namespaces ("On the Mac: the second guest kernel"). |
| `depends_on:` (list or map) | `depends_on:`. By default hydo starts a service only after the services before it passed their `ready:`, so `service_healthy` and `service_started` both hold. When every dependency in the long form says `condition: service_started`, the service also gets `start_after: started`: it starts once they have started, as in Compose (section "Starting services together"). Without `depends_on` (Milestone 435), a service depends on the services that its environment, command or entrypoint names as a host: `mongodb://mongodb:27017`, `db:5432`, `--host=db`, `user@db`, or the whole value of a key such as `DB_HOST`. Docker starts every service at once and starts a crashed one again until its database answers; hydo starts the database first. Services of one image (a cluster's nodes, which name each other) get no order from their words, and an order that would close a cycle is left out. A comment names the words. |
| `depends_on.<job>.condition: service_completed_successfully` | the job service idles (`/.hydo/busybox sleep`), has `job: true` (never a fault target, see "One-shot jobs"), and its command runs once per boot in the `setup:` of every service that waits for it (also before a restart and in crash recovery). |
| a one-shot container that no service waits for (Milestone 435) | a job too, when nothing marks it as a server: no service waits for it or names it, it has no `ports:`, `expose:` or `healthcheck:`, its restart policy lets it end (`on-failure`, `no`, or none), and a word of its name says what it does once (`init`, `setup`, `migrate`, `seed`, `fix`, `create`, `bootstrap`, `provision`, `prepare`). Its command runs in the `setup:` of each service that names a service the job names (`mongodb-init-container` runs in Rocket.Chat's setup, after MongoDB is ready), else of each service that shares a named volume with it (before that service starts; that service's mount of the volume then has no `copy_up`, because the job's own mount fills the empty volume from its image first, as Docker fills a new volume once), else in `provision:`. Such a job runs once for the data disk: a mark in `/data/.hydo/` keeps a recovery boot from running it again, as Docker never runs a finished one-shot container again. |
| `healthcheck:` (else the image's `HEALTHCHECK`) | `ready: timeout <t> hydo-oci <svc> <test>`: `CMD` as argv, `CMD-SHELL`/a string through `/bin/sh -c`, as the service's `user:` (busybox `chpst`), polled every second; `ready_timeout` = `start_period + interval x retries + 60` s (120..600). Without one: `nc -z -w 2 <addr> <port>`, or `true` (with a TODO) when there is no port. A service with `depends_on` and a check also gets `ready_while_output: 600` (Milestone 437): it runs its migrations at its first start, every hydo run starts from the image, and Twenty's server needed 194 polls of the 160 s that its healthcheck gave. |
| `volumes:` named / anonymous, the image's `VOLUME`s | a directory `/data/vol/<name>` on the data disk (the fault target; listed in `data.dirs`), mounted on the target with `copy_up` (on first use it gets the image's content, owner and mode, as a Docker named volume). Several services naming one volume share it. `external: true` starts empty (warning). A named or anonymous volume on `/data` gets `{src: /data/vol/<name>, dst: /data}`, a folder of its own, as Docker's volume is. Services that name one volume share it. Before Milestone 551 (tentative number), one service's only volume on `/data` was the data disk's root. The service saw the root's `lost+found` and hydo's own folders, and a file server listed them. A volume of a cluster's node, and one beside another service's named volume, had its own folder before too. The Redis image's entrypoint, for example, chowns everything under its `/data` to its own user. An image that works in `/data` (`WORKDIR /data`) without declaring it a volume counts as declaring it: Redis 8 dropped its `VOLUME /data` and kept the entrypoint that chowns its working directory (Milestone 437). Since Milestone 503 (tentative number) such a working folder always gets `{src: /data/vol/anon-<service>-data, dst: /data, copy_up: true}`, mounted before the service's other mounts under `/data/`: the image's own `/data` stays when it holds files (Linkwarden keeps its program in its `WORKDIR /data`), and an empty one is the data disk's folder. |
| a service that only holds settings that others merge (a YAML anchor, Milestone 437) | left out with a warning, when it has no `ports:`, `expose:`, `command:`, `healthcheck:`, restart policy, and no service waits for it. Docker starts it once with its image's own command, and it ends: Chatwoot's `base: &base`, which `rails` and `sidekiq` merge with `<<: *base`, stopped hydo's run when it ended. |
| known first-start settings (Milestone 437) | a key that a known image needs at its first start, added when the environment lacks it, with a comment: `UPTIME_KUMA_DB_TYPE=sqlite` for Uptime Kuma (version 2 otherwise serves only a page that asks a person for its database). A known one-time command of a guide runs in the service's `setup:` once for the data disk (`/data/.hydo/first.<service>.done`): Chatwoot's `bundle exec rails db:chatwoot_prepare` for its service that runs `rails s`, without which Rails stops because its database does not exist. A PostgreSQL image (also `pgvector`, `postgis`, `timescaledb`) whose `POSTGRES_PASSWORD` is empty gets `POSTGRES_HOST_AUTH_METHOD=trust`, with a warning: the image stops at its first start without a password (Chatwoot's file leaves it for a person to fill in). A MySQL or MariaDB image without a root password (and without `MYSQL_ALLOW_EMPTY_PASSWORD`, `MYSQL_RANDOM_ROOT_PASSWORD` or their `MARIADB_` forms) gets `MYSQL_ALLOW_EMPTY_PASSWORD=yes`, for the same reason (Milestone 499). |
| `volumes:` bind mount of an existing file or directory | copied into the read-only root (`root.files`, `/etc/hydo/compose/bind/<n>-<name>`) and mounted on the target; read-only in effect (a warning for a directory not marked `:ro`: if the program writes there, make it a named volume). A source that does not exist becomes an empty data-disk directory (Docker creates it). Since Milestone 505 (tentative number), a missing env file with an example is the example's text, with the import's test secrets, as a file on the data disk (`/data/vol/bind-<name>/<file>`), which the service's `setup:` copies there once from the root and which the program may write: LinkAce binds `./.env:/app/.env` and writes its new key there. For a service that does not run as root, the directory gets `owner: user` (Milestone 495, tentative number): Docker makes it as root, and an app's documentation has a person run `chown` on it before the first start. Host paths `/etc/localtime`, `/etc/timezone`, `/var/run/docker.sock`, `/proc`, `/sys`, `/dev`, ... are skipped with a warning. |
| `tmpfs:`, `type: tmpfs` | a tmpfs mount (mode 1777, `size=` kept) |
| `shm_size:` (Milestone 512, tentative number) | the size of the service's `/dev/shm` tmpfs (`128mb` -> `size: 128m`, a number of bytes in KiB, MiB or GiB), else Docker's 64 MiB; a value that is not a size keeps 64 MiB with a warning |
| `sysctls:` (Milestone 512, tentative number) | `sysctls:` of the service, from a mapping or a list of `name=value` (see "Kernel settings"); a wrong entry is left out with a warning |
| `ulimits:` (Milestone 428) | `ulimits:` of the service (see "Resource limits") |
| a service whose user is not root and that listens below 1024 (Milestone 512, tentative number) | `guest.container_sysctls: true`, with a comment that names the service, its user and its port: Docker lets it listen there (see "Kernel settings") |
| `secrets:` with `file:` or `environment:` | the file, copied into the root, mounted on `/run/secrets/<name>` (or `target:`). A secret from an environment variable becomes a file of the root (`root.text`) with the variable's value, or a test secret when it is unset (Milestone 499). A service that names secrets by `*_FILE` variables, and is no database image, gets `HYDO_BUGGIFY_FILE=/dev/null`: a program that reads every `*_FILE` variable stopped at hydo's BUGGIFY file, which exists only with BUGGIFY |
| (every image service) | `mounts:` also gives it a writable `/run` (a tmpfs with a copy of the image's `/run`), a `/dev/shm` of 64 MiB or the `shm_size:`, and since Milestone 427 a writable `/var/tmp` (a tmpfs with a copy of the image's `/var/tmp`; Mattermost removes its old socket there at every start): a container has a writable layer and its own `/dev/shm`, the hydo image root is read-only. |
| `restart:`, `deploy.restart_policy` | `restart:` with the same words (see "Restart policies"; `deploy.restart_policy.condition` `none` -> `no`, `any` -> `always`, `on-failure` with `max_attempts` -> `on-failure:<max>`, and it wins over `restart:` as in Compose; its `delay` and `window` are ignored with a warning, hydo waits Docker's own delays); a value that is not a policy is left out with a warning. `restart: "no"` also gives `recovery: false` (not started again after a power cut, as Docker does not restart it after a reboot); every other policy -> started in crash recovery. hydo's kill faults keep their own restart points whatever the policy. |
| `profiles:` | services in a profile are left out unless `--profile <p>` (as `docker compose up`). When every service is in a profile and no `--profile` is given, the profile with the fewest services is taken, with a warning (Milestone 499) |
| `deploy.replicas: 0` (Milestone 445) | the service is left out with a warning, as `docker compose up` starts none of it (Windmill's `windmill_indexer`, "set to 1 to enable"). A service that depends on it gets a warning. |
| a command that installs packages at each start (Milestone 445) | a warning that names the packages and the tool (`apk add`, `apt-get install`, `apt install`, `yum install`, `dnf install`): the guest reaches no package mirror, so the step fails. Firefly III's `cron` runs `apk add tzdata` at each start. |
| a service that runs as a user other than root (Milestone 445) | besides the tmpfs on the user's home, `setup:` starts with `touch "$HYDO_LOG" && chmod 0666 "$HYDO_LOG"`: the service's output file is writable for that user, as runc gives a container's output to its user. php-fpm as `www-data` opens `/proc/self/fd/2` for its log, which a file of root's refused. |
| `mem_limit:`, `deploy.resources.limits.memory` | counted in the `guest.ram_mib` guess |
| several services of one image | `root.share_images: true`, with a comment that names the services of each image (by its digest for each architecture, else by its file) and says what the key does: one unpacked copy of the image in the root, each service with its own `/tmp` and mounts. Without it, each service gets its own copy of the image's root, and on the Mac the root lives in the guest's RAM (Milestones 324 and 331). From Milestone 324 to 331 the line was commented out. The examples' manifests made before keep their own setting. |
| (images) | `guest.ram_mib`: 256 MiB + a per-image guess (PostgreSQL 384, MySQL/MongoDB 640, Redis 96, JVM services 1024, others 256), at least 1024, at most 8192. `guest.cpu: v3` when an image's linux/amd64 manifest has variant v3/v4, the image is known to need AVX2 (restatedev/restate), or it is MongoDB 5.0 or later (`mongo`, `mongodb-community-server`, `mongodb-enterprise-server`, by the tag's first number; a tag without one counts as new), which stops with SIGILL without AVX (Milestone 435); otherwise a commented line to uncomment if a service stops with "invalid opcode". `data.size_mib` from the volumes. |
| (workload, invariants) | a TODO skeleton that fails loudly (`exit 1` / `exit 2`), so nobody mistakes it for a passing test. The onboarding skill (`hydo guide skill`, `plugin/skills/onboard`) writes the real ones. |
| `faults:` | all kinds except `freeze` |
| `build:` (a service built locally) | Never pulled by its tag, and its tag is never looked up in a registry, so a stale registry login on the importing machine gives no warning. A lock entry that already pins a published image of the tag stays in use. Otherwise the image takes Docker Compose's name (`image:`, else `<project>-<service>`). When a Docker command answers (`docker`, else `podman`, or `--docker <cli>`), `hydo compose` builds the image of this machine's guest: linux/arm64 on a Mac, linux/amd64 elsewhere. It passes Compose's `context`, `dockerfile`, `args`, `target`, `labels`, `network`, `extra_hosts`, `shm_size`, `no_cache` and `pull`. `<cli> save` writes `images/<name>-<tag>-amd64.docker.tar` or `images/<name>-<tag>-arm64-oci`. The image's settings come from that file. The lock entry (`local_build: true`) pins each file's digest, the config digest of a `docker save` archive. A file whose digest differs from the pin is pinned again, with a warning. fetch-images.sh builds each missing file with `hydo-fetch-image build`. When the digest equals the pin or no pin exists yet, the file goes in place and the pin is recorded. Another digest keeps the build as `<file>.rebuilt` and stops; `HYDO_ACCEPT_REBUILD=1` takes it and records the new pin. Without Docker the script prints what to install and the two commands that make the file by hand. It still fetches the other images, then exits 1. With `--no-build`, `hydo compose` builds nothing. |

Reported as warnings, with what to do (the file's header repeats them): a local build that is
not pinned (no Docker command answered, `--no-build`, or the build failed; the warning names what to
install or the error), `build:` keys that `docker build` is not given (for example `ssh`,
`secrets`, `dockerfile_inline` and `additional_contexts`), non-default `networks:` (one bridge in the guest: isolation between Compose networks is not
modelled), `network_mode` (for `host`, the warning says that peers named as
`0.0.0.0:<port>` or `localhost:<port>` must become their `addr:`), `privileged`, `cap_add`/`cap_drop`, `devices`, `security_opt`,
`pid`/`ipc`/`uts`/`userns_mode`, `dns*`, `init`, `volumes_from`, `extends`,
`configs`, `scale`, `deploy.replicas` > 1 and other `deploy:` (Swarm) keys, GPU
reservations, `platform:` other than linux/amd64 or linux/arm64, an `include:`. Ignored silently:
`labels`, `logging`, `stdin_open`, `tty`, `stop_signal`, `stop_grace_period`, CPU shares and quotas,
`x-*` extension fields. With `--network loopback` or `--no-addr`, a **port collision** -- two
services listening on the same container port, which Compose keeps apart with one network namespace
per container -- is reported with each service's `addr:`: on one shared network only the first one
that binds `0.0.0.0:<port>` starts, so make each listen on its own address or move one
(`examples/compose-voting/hydo-loopback.yaml` moves `result` to 81). With `network: bridge` (the
default) there is no collision: each service has its own namespace.

### `services[].mounts` (image services)

The importer writes these; they can be written by hand too. Each entry is made by the image
service's launcher before every start and every `hydo-oci` call (once per boot, under a lock):

```yaml
    mounts:
      - {src: /etc/hosts, dst: /etc/hosts}                              # a file or dir of the guest
      - {src: /data/vol/pgdata, dst: /var/lib/postgresql/data, copy_up: true}   # a volume
      - {tmpfs: true, dst: /run, copy_up: true}                          # a writable copy of /run
      - {tmpfs: true, dst: /dev/shm, size: 64m}                          # an empty tmpfs, mode 1777
      - {tmpfs: true, dst: /var/tmp, copy_up: true}                      # a writable copy of /var/tmp
      - {tmpfs: true, dst: "~", copy_up: true}                           # a writable copy of the user's home
      - {src: /data/vol/bind-db, dst: /db, owner: user}                  # an empty folder for the service's user
```

`src:` is a path of the guest (the hydo root, or under `/data`); `copy_up: true` on a `src:` fills
an EMPTY directory from the image's `dst` (content, owner, mode) before mounting it; on a tmpfs it
copies the image's directory in. From the fingerprint epoch 10 (Milestone 543, tentative number) a
tmpfs with `copy_up` is an overlay on the image's directory instead, with the changes in the
tmpfs, when the guest kernel has overlayfs (the Mac and KVM kernels for containers). A file that
the service never changes then takes no RAM. Without overlayfs the copy stays, and a tmpfs too
small for it stops the start with a message that names the folder. From the same epoch the
service's own `/tmp` starts with the files of the image's `/tmp`. In an image built at the fingerprint epoch 8 or later (Milestone
447, tentative number) a `src:` is filled once, as Docker fills a named volume once: the first
mount that finds the image's `dst` fills it if it is empty and leaves a mark beside it
(`/data/vol/.pgdata.hydo-filled` for `/data/vol/pgdata`), and later mounts, of any service at any
boot, leave it as it is. Before epoch 8 every first mount of a boot filled an empty directory
again, so a folder whose owner a one-shot job had changed got the image's owner back. A `dst` the image lacks is created in the image root at build time
(below `/proc`, `/sys`, `/dev`, `/tmp`, `/data` at run time); a `dst` that is a symlink in the image
is resolved inside the image root, never through to the guest's own directory. Paths use
`[A-Za-z0-9._@+=,:/-]` only. From the fingerprint epoch 5 (Milestone 317) the launcher binds the
guest's `/proc`, `/sys`, `/dev` and `/data`, and the service's own `/tmp` (Milestone 331), into
the service's root in the same block, under the same lock and before the entries, so a `hydo-oci` call that starts with the service,
such as its readiness check, never binds one of them again over an entry such as the `/dev/shm`
tmpfs. An image built before keeps the launcher it was built with. `dst: /data` is allowed only for a `src:` below `/data` and without `copy_up` (Milestone
141): that data-disk directory becomes the service's `/data`, so the nodes of a cluster, each with
its own volume on `/data`, do not share one directory (`{src: /data/vol/n1-data, dst: /data}`). With
`copy_up: true` (Milestone 503, tentative number), an image whose own `/data` holds files keeps
that folder in place, which the guest's `/data` hides otherwise. It is writable when the root is
(`writable: overlay`), and nothing is copied. An empty one takes the `src:` folder. The import gives
this to an image that works in `/data` without declaring it a volume, because its program may be
there.

`owner:` on a `src:` folder (Milestone 495, tentative number) gives the folder an owner while it
is empty, after `copy_up`. The value `user` is the user and group that the service runs as. The
build reads their numbers from the image's `/etc/passwd` and `/etc/group`, because the guest does
not know the image's names. The value can also be numbers, `<uid>` or `<uid>:<gid>`. A user id
that the image does not name gets the group 0 from the fingerprint epoch 8, as the service does.
The import writes `owner: user` on each data-disk folder of a service that is not root. Docker
makes a bind folder that does not exist as root, and a folder of a volume that the image lacks
too. A service that runs as another user then cannot write there, and the app's documentation has
a person run `chown` before the first start. Vikunja's documentation says `chown 1000` of its
files and database folders. A folder that `copy_up` fills keeps the owner of the image's folder,
and a folder with files keeps its owner. A mount without `owner:` is the same as before, so an
image built before does not change.

A service that starts as root and switches to another user in its entrypoint script gets
`owner:` from `hydo onboard --auto` (Milestone 496, tentative number). The switch is a line that
runs `gosu`, `su-exec`, `setpriv --reuid`, `chpst -u`, `runuser -u` or `s6-setuidgid`.
`hydo build --check` reads the script and the image's `/etc/passwd` from the image's layers.
It names the user and its numbers, and `--auto` writes `owner: "<uid>:<gid>"` on each of the
service's data-disk folders. Many such images give their own folders to the user, but not a
folder that the Compose file puts elsewhere.

`dst: /tmp` takes the place of the service's own `/tmp` folder (Milestone 431): a tmpfs (Compose's
`tmpfs: /tmp`) or a volume under `/data`. The guest's `/tmp/hydo` and `/tmp` are bound on it as
on the folder, so `$HYDO_ACKED` and the other run files stay where they were. Without such a mount
the service's `/tmp` is the guest's folder `/tmp/oci/<service>`, as above.

`dst: "~"` (in quotes, because a bare `~` is YAML's null) is the home of the service's user, which
the build reads from the image's `/etc/passwd` (Milestone 427). It is allowed only on a tmpfs. The
build puts that mount before the mounts below the home. It leaves the mount out when the home is
`/`, a path no mount may take, a path on or below another mount, or a folder that holds more than
32 MiB in the image: Mattermost's user has the program's own folder `/mattermost` as its home,
and a copy of it into RAM at every start does not fit. The importer writes it for every
service whose user is not root, because such programs write to their home and Docker's writable
container layer lets them: Directus's process manager pm2 keeps `~/.pm2` there and does not start
on a read-only root.

### What a Compose stack does not get

- One bridge for every Compose network (no isolation between networks), one hostname (`hostname`
  inside a service is the guest's) and one PID namespace (services see each other's processes).
  Each service has its own network namespace only with `network: bridge`, the importer's default
  (on a Mac too, with the second guest kernel); with `--network loopback` or `--no-addr` link
  faults between services act on nothing.
- The image roots are read-only except for the `mounts:`: a program that writes elsewhere fails
  with "Read-only file system" (or `ENOENT`); add a `mounts:` entry (a volume or a tmpfs) for that
  path, or give the service a container's writable root with `writable: true` ("A writable root
  for image services").
- Healthchecks run through `hydo-oci`, as root unless the service has a `user:`; the image's own
  user for a healthcheck (Docker runs it as the container's user) is not looked up.
- No `build:`, no registry pulls at build time, no Swarm (`deploy:`), no GPUs or host devices.

## From Kubernetes manifests

A project without a Compose file often deploys with Kubernetes manifests, a Helm chart or a
Kustomize folder. `hydo k8s` (Milestone 243) turns them into a starting `hydo.yaml`, as `hydo
compose` does for a Compose file. Kubernetes does not run in the guest: each container of each
pod becomes a hydo service.

```sh
hydo k8s k8s/ --out hydo/hydo.yaml --images-dir images            # a folder of manifests
hydo k8s charts/app --values ci-values.yaml --out hydo/hydo.yaml  # a chart: helm template
hydo k8s overlays/test --out hydo/hydo.yaml                       # kustomization.yaml: kubectl kustomize
sh hydo/fetch-images.sh
```

The images are resolved and pinned as `hydo compose` pins them, in `hydo-k8s.lock.json`. A
StatefulSet of N replicas becomes N services, `<name>-0` to `<name>-N-1`, and a group of them
under `groups:`. The ConfigMaps a pod mounts are written to `k8s-import/configmap/`. The Secrets
are written to `k8s-import/secrets/`, which has a `.gitignore` of `*`, and their environment
values reach the services through `env_file:` ("Values from a file"). The mapping of every field,
and what is refused with a warning, is in `docs/design/k8s-import.md`.

## SQL systems: ready-made workloads and checks (`hydo sql-gen`, `hydo-sql`)

A system with a SQL database needs no hand-written client for the classic transactional
workloads, and no shell for its business rules over SQL tables. `hydo sql-gen` writes test-composer
commands and checks into the `hydo/` folder; they call the static guest program `hydo-sql`
(`hydo/crates/hydo-sql`, built like `hydo-read`, `docs/BUILD-PINS.md`), which `hydo build`
stages as `/bin/hydo-sql` when a command or a folder file names it (`HYDO_SQL_BIN`, default the
release's `guest/hydo-sql`; arm64 `HYDO_SQL_BIN_ARM64`). Design: docs/design/workloads.md
(Milestone 182). `hydo guide workloads` is the short form of this section.

```sh
hydo sql-gen --dialect postgres|mysql|libsql --endpoint NAME=ADDRESS[,replica] ... \
  [--workloads bank,list-append,register,set,counter|none] [--shapes batch,interactive] \
  [--route NAME,...] [--isolation serializable|repeatable-read|read-committed] \
  [--accounts 8] [--balance 100] [--keys 6] [--timeout-ms 3000] [--retries 2] [--out hydo] [--force]
```

**Endpoints.** The address is what the guest connects to: `host:port` of sqld's HTTP API (Hrana
over HTTP) for `libsql` (SQLite and libSQL), a DSN for `postgres` and `mysql`, as `hydo-read` takes
them. `,replica` marks an endpoint whose reads may be stale; every other endpoint is a primary.
Operations go to the endpoints of `--route` (default every endpoint), the seed choosing.

**Files written** (kept when they exist, unless `--force`):

| file | what |
|---|---|
| `workload/helper_sql.conf` | the configuration `hydo-sql` reads (`/hydo/workload/helper_sql.conf`, or `$HYDO_SQL_CONF`): `dialect`, `endpoint <name> <address> primary\|replica`, `isolation`, `workloads`, `route <workload\|*> <endpoint>...`, `accounts`, `balance`, `keys`, `timeout_ms`, `retries` |
| `workload/first_sql_init` | the workloads' tables (`hydo_accounts`, `hydo_lists`, `hydo_registers`, `hydo_set`, `hydo_counter`) and first rows on the first primary, then a wait until every endpoint has them |
| `workload/parallel_driver_sql_transfer`, `_itransfer` | a bank transfer, batch or interactive |
| `workload/parallel_driver_sql_txn`, `_itxn` | a list-append transaction (1 to 4 appends and whole-list reads), batch or interactive |
| `workload/parallel_driver_sql_register` | a read, write or compare-and-set of a register |
| `workload/parallel_driver_sql_set_add`, `_counter_add` | a unique insert; an increment |
| `checks/always_sql_bank_live`, `final_sql_bank_after`, `final_sql_no_negative_balance.sql` | the bank's total and no negative balance: on every endpoint while the workload runs, on the primary after the faults |
| `checks/list_append_sql.la` (and `.lap`) | hydo's list-append checker over history `la` (and `lap`) |
| `checks/linearizable_sql.rg` | hydo's linearizability checker (model `cas`) over history `rg` |
| `checks/final_sql_set`, `final_sql_counter` | every acknowledged element is there; the counter is at least the acknowledged increments |
| `checks/eventually_sql_replicas_converge` | with replicas: within 120 s of the heal every replica holds the primary's rows |

**Transaction shapes.** *batch*: statements fixed before the transaction starts, sent as one
request (PostgreSQL: one simple-query message `BEGIN ISOLATION LEVEL ...; ...; COMMIT`; libSQL: one
Hrana batch with conditional steps; MySQL's text protocol has none, so the statements follow each
other on one connection and a transfer is one multi-table `UPDATE`). *interactive*: one statement
per round trip, the client deciding in between (read both balances, write computed values).

**Outcomes** (`<id> ack|failed|unknown` to `$HYDO_OUTCOMES`; acknowledgements to `$HYDO_ACKED`:
`<id>`, `set-<element>`, `counter-<id>`): no connection = failed; a server error before or at
COMMIT = failed, retried as a new transaction (`retries`) when it is a transient conflict
(PostgreSQL 40001 and 40P01, MySQL 1213 and 1205, SQLite `SQLITE_BUSY`); an interactive
transaction that lost its connection before COMMIT = failed; COMMIT (or a one-request
transaction) sent and no complete answer (a timeout, a reset, an HTTP 5xx, PostgreSQL class
08/57/58/XX at COMMIT) = unknown.

**Histories and claims.** List-append transactions go to history `la`; with replicas on the route
also to `lap`: what a primary ran whole, and only the appends of what a replica served. `la`
claims the isolation level's real-time form when no replica is on the route
(`strict-serializable` for `serializable`, `strong-snapshot-isolation` for `repeatable-read`),
else the form without real time (`serializable`, `snapshot-isolation`), and `lap` the real-time
form: only a real-time claim sees an acknowledged write lost at a power cut. Register operations go
to history `rg`, without the reads a replica served. `read-committed` allows no list-append claim
(`hydo sql-gen` refuses the pair). Each attempt of a retried transaction is its own operation with
its own elements.

**`hydo-sql`'s commands** (the generated files call them; usable by hand):

| command | use |
|---|---|
| `hydo-sql init [--wait S]` | the tables and first rows; wait until every endpoint has them |
| `hydo-sql bank transfer`, `list-append txn` `[--shape batch\|interactive\|seed] [--on <endpoint>\|seed]` | one operation; exit 0 acknowledged, 1 failed or unknown |
| `hydo-sql register op`, `set add`, `counter add` `[--on ...]` | one operation |
| `hydo-sql bank check [<endpoint>...]`, `set check [<endpoint>]`, `counter check [<endpoint>]` | the workload's property: 0 holds, 1 violated, 2 cannot evaluate |
| `hydo-sql list-append read-all <endpoint> [process]`, `register read-all ...` | a history check's final read-back |
| `hydo-sql none <endpoint>[,...] '<query>'`, `none --file F [--on <endpoint>] [--msg M]` | a query that must return no rows: up to 5 offending rows, exit 1 when any |
| `hydo-sql dump <endpoint>` | the workloads' rows, one item per row |
| `hydo-sql read <store> ...`, `hydo-sql check <check> ...` | `hydo-read` and `hydo-check` (below, "Reading the stores") with the sources `sql <endpoint> '<query>'`, `libsql <host:port> '<query>'`, `dump <endpoint>` and `world <ep>.<route>\|<route>\|* [--all] [--log PATH]` |

**SQL checks.** A non-executable `checks/<final|always|eventually>_<name>.sql` file is a query
that must return no rows on the store its header names (an endpoint of `helper_sql.conf`; default
the first primary):

```sql
-- hydo: store=primary every=2
-- hydo-msg: no order is paid twice
SELECT order_id, count(*) FROM payment WHERE status = 'captured' GROUP BY order_id HAVING count(*) > 1
```

For a project's own tables, `hydo sql-gen --workloads none` writes only `helper_sql.conf`.

**The outside world as a source.** `world <target>` reads the fake outside world's record
(`/tmp/hydo/world.log`, "The record"): one record per request that took effect (`fx=1`) and per
event, `--all` every request, each with its fields (`seq`, `ep`, `route`, `ref`, `idem`, `fx`,
`out`, ...). So "the books and the provider agree" is one line:

```sh
hydo-sql check equal --left 'books=sql db "SELECT intent FROM payment WHERE captured"' \
                     --right 'stripe=world stripe.capture --field ref'
```

The record keeps no request fields beyond `ref` and `idem` (a refund's amount is not there; adding
fields changes `hydo-world`'s pinned bytes, so it waits for a release that re-pins it).

**Examples.** `examples/libsql-replica/` (a primary and a replica, both shapes; it reproduces the
durability findings of Milestone 173 with the generated files) and `examples/postgres-sql/` (the
voting app's PostgreSQL with all five workloads).

## A client without code (`hydo onboard --auto`, `hydo-drive`)

`hydo onboard --auto` gives a repository with a Compose file its first exploration without a
client program. After the import it writes the plan of hydo's ready-made client, `hydo-drive`,
into `hydo/workload/helper_drive.conf`, and the commands and checks that call it. Then it fetches
the images, builds the image, runs it once without faults, and explores 20 seeds of the process
strategy without shrinks. `hydo-build` stages `/bin/hydo-drive` only into an image whose commands
call it, so no other image changes. It takes the program from the release's `guest/hydo-drive`;
the variable `HYDO_DRIVE_BIN` (`HYDO_DRIVE_BIN_ARM64` for an arm64 image) names another file.

The plan names resources. Each is a place that `hydo-drive` writes its own items to and reads
them back from:

```text
settle 60                         # the read-back waits this long for a missing item
resource r0 redis 10.89.0.11:6379 # a Redis-compatible store
  service df1
  ack save                        # reply: the write's answer acknowledges it; save: SAVE's answer does
  replica 10.89.0.12:6379         # must hold what the primary holds after the heal
resource r1 http 10.89.0.14:7700  # an HTTP API
  header Authorization: Bearer k
  setup PUT /indexes/hydo {"primaryKey":"id"}             # once, by hydo-drive init
  write POST /indexes/hydo/documents [{"id":"{id}","v":"{v}"}]
  sid client                      # client: {id} names the item; json <field>; location
  read /indexes/hydo/documents/{id}                       # a GET; {id} or {sid}
  expect {v}                      # the read's answer holds this text
  guess                           # the generator guessed the write
```

`{id}` is the item's id, `<resource>-<entry>`, where the entry is the number of the composer's
command that writes it, and `{v}` its value, `hydo-<id>`. The plan writer of `hydo onboard
--auto` chooses a resource for each service from four sources, in this order:

1. The image. A Redis-compatible store (Redis, Valkey, KeyDB, Dragonfly, Garnet, Redict) is
   written with `SET` and read with `GET`. A store whose command line syncs each write
   (`--appendonly yes --appendfsync always`, `--aof-commit-wait`) acknowledges with the write's
   answer. Any other store acknowledges with the answer of `SAVE` after the write, because its
   documented promise is the snapshot. A service started with `--replicaof` or `--slaveof` is a
   replica of the resource it names. Meilisearch is written through its documents API.
2. The repository's OpenAPI description (`openapi.*` or `swagger.*`, or a JSON or YAML file whose
   top level has the `openapi` or `swagger` key, also after `components` and `info`; version
   2.0, 3.0 or 3.1), for the first
   service with a port that is no known store. A `POST` of a collection with a `GET` of
   `<collection>/{x}` takes the id from the answer's field that `{x}` names, else its `id` (or
   `ID`, `UID`, `uuid`). Only a description without such a `POST` gets a `PUT` of
   `<collection>/{x}` with a `GET`, which names the item by the client's id. The body comes from the request schema: strings hold
   `{v}`, numbers `1`, and enumerations their first value.
3. `hydo rules scan --kind writes`: the first `POST` route of the class `data` whose words say
   that it makes an item (`create`, `add`, `new`, `save`), else the first that does not remove
   one (`delete`, `remove`, `archive`). The body is `{"name":"{v}","title":"{v}","value":"{v}"}`,
   the id comes from the answer's `id`, and the read is at `<path>/{sid}`. Such a resource is
   marked `guess`.
4. Milestone 551 (tentative number): a write that the `README*` or a page under `docs/`, `doc/` or
   `documentation/` shows as a `curl` command or as an HTTP request in a code block. Only a
   request to the app counts: a loopback host, a placeholder host such as `<host>` or
   `your-domain.com`, a Compose service, or the app's port. The plan takes a `POST` or `PUT`
   whose path names no account and no removal, with the body of the example and `{v}` in its
   field of text (`name`, `title`, `text` and similar). A `PUT` that uploads a file (`curl -T`)
   or names one item gets `{id}` as its path's last part and is read back at that path. A `POST`
   is read back at `<path>/{sid}` when the guide reads one item there, else at `<path>` when the
   guide lists it there. A header of the example goes with every request; a header or a `-u`
   user that is a placeholder means that the write needs a sign-in. Dufs's README gives:

   ```text
   resource r0 http 10.89.0.11:5000
     service dufs
     write PUT /new-path/{id} {"item":"{v}"}
     sid client
     read /new-path/{id}
     expect {v}
   ```

Milestone 479 (tentative number): an app whose Compose file names an account signs in as that
user. The account is a pair such as `<P>_ADMIN_USER` and `<P>_ADMIN_PASSWORD`, or a
password alone such as `GOTIFY_DEFAULTUSER_PASS` with the user `admin`. A database's or a mail
server's account does not count. The plan's sign-in is, in this order:

- a `login` line for the description's sign-in operation (a `POST` of `.../session`,
  `.../login` or `.../signin` with a JSON body), with the token from its answer;
- Milestone 550 (tentative number): a token operation that alone takes basic authentication,
  while the description's own `security` asks for a token (SFTPGo's `GET /api/v2/token`). The
  plan gets a `header Authorization: Basic ...` line, a `login` line for that operation, and
  `token json` with the field of its answer. From hydo-drive's next pin, the token takes the
  place of the basic header after the sign-in;
- a `header Authorization: Basic ...` line when the description declares basic authentication
  for its operations (its own `security` names it, or it has none);
- a guess: a sign-in route of the scan, else basic authentication. A guessed sign-in leaves
  the write a comment of the plan beside other resources, as before.

Milestone 552 (tentative number): the authentication that the Compose file sets comes before
the description's sign-in operation. Dagu's Compose file sets `DAGU_AUTH_MODE=basic`
with `DAGU_AUTH_BASIC_USERNAME` and `DAGU_AUTH_BASIC_PASSWORD`, and its description's `POST
/api/v1/auth/login` then answers 401 with the message `Authentication is not enabled`. The
rules:

- A variable of the mode (`*_AUTH_MODE`, `*_AUTH_TYPE` or `*_AUTH_METHOD`) decides. `basic` gives
  a `header Authorization: Basic ...` line with the named account. `token`, `bearer` or
  `api_key` gives a header with the app's token. Any other value leaves the description's
  sign-in.
- Without a mode, a pair whose names say `BASIC` (`<P>_BASIC_USERNAME` and
  `<P>_BASIC_PASSWORD`) gives basic authentication.
- Else a variable of the app's own token (`*_TOKEN`, `*_API_KEY` whose name says `AUTH` or
  `API`, and no other program such as `GITHUB` or `OPENAI`) gives a header. That header is the
  API key's header that the description declares, else `Authorization: Bearer <token>`.

The run without faults can stop because the app answered that a way of signing in is off: its
answer says `not enabled` or `disabled`. `--auto` then changes that resource once, before it
leaves anything out. A refused `login` line gives way to basic authentication with the Compose file's account.
A refused basic authentication gives way to the description's sign-in operation.

Milestone 493 (tentative number): an app whose Compose file names no account gets the first user
that the repository says how to reach, with test values only (`hydo-drive`,
`hydo-drive@example.com`, `Hydo-drive-pass-1`). These are the sources, in this order:

1. The description's setup or sign-up operation: a `POST` whose last part is `setup`,
   `register`, `signup`, `install`, `init` or `onboard`, or whose tag is `setup`, `install` or
   `onboarding`, with a body that takes a password.
2. Such a route of the scan. A route of another service's sign-in, a second factor, or a
   password reset does not count.
3. The default account that a README or a page under `docs/` names, such as Umami's "a login
   user with username `admin` and password `umami`". A placeholder such as `<user>` or `your-password` does
   not count. Milestone 550 (tentative number): the account may be in a code block that starts
   within three lines after such a line, one name and value per line (Shiori's `username:
   shiori` and `password: gopher`).

Milestone 550 (tentative number): a setup wizard's step that finishes it, under a part of the
path that names the setup, counts as the setup's request (SilverBullet's `POST
/.setup/api/complete`). Its body comes from the serde struct of the Rust handler's `Json<T>` or
`Form<T>`, with `rename_all` and `rename`. A field whose name ends with `username` gets the user.
A route of another service's sign-in is never the first user. Its file or handler names
`oauth`, `oidc`, `saml` or `sso`. Nor is a route whose body registers an OAuth 2.0 client
(`redirect_uris`, `client_name`), such as SilverBullet's `POST /.auth/register`.

Milestone 550 (tentative number): some apps read an API key from a file and write a random key
there when the file is missing (Etherpad's `./APIKEY.txt`). When the Compose file binds a file of
that name into the service, the plan sends its key with every request. The header is the one
that the code names (`X-API-Key`), else `Authorization` when the code compares the key with it.
When nothing binds the file, `--auto` names the file and the place in the code.

Each account gets a `login` line, after a `firstuser` line for the request that makes it. `init`
signs in with the first that works, and `token auto` takes the session from the answer. The
body of each request comes from the code that validates it: a NestJS handler's `@Body()` class
with its class-validator decorators, or the zod object that a handler parses. A sign-in whose body
comes from the code or the description is no guess, so the app's write is a resource of the plan.

The trial write of the scan prefers a collection whose item the API reads back. That is a `POST
<path>` beside a route of `<path>/{x}`, or a `POST <col>/create` beside a `POST <col>/info` that
reads one item by the id in its body. The body comes from the route's code.

Milestone 496 (tentative number): of these collections, and of a description's, the plan takes
the one that looks most like the item that the app is about. Each collection gets a score:

- the number of routes under its path;
- 15 more when the README's first 80 lines name it, and 5 more when the README's title does;
- 3 more for a collection at the top of the API (`/api/pages`, not `/api/pages/labels`);
- up to 4 more for the fields of its create's body;
- 15 less for a collection of accounts, settings, parts of another item, or files (users,
  groups, labels, comments, uploads).

A required field that names another item's id (`spaceId`) gets that item from a `setup` line,
which makes one item through the create route of its collection, and `keep`, which keeps its id:

```text
  setup POST /api/spaces/create {"name":"{v}","description":"{v}","slug":"{v}"}
  keep space id
  write POST /api/pages/create {"title":"{v}","spaceId":"{space}"}
  sid json id
  read POST /api/pages/info {"pageId":"{sid}"}
```

A setup body may take a token that another request gives. Metabase's `POST /api/setup` takes
`token`, the `setup-token` of `GET /api/session/properties`. When the description's setup body
requires a text named like `token`, the plan reads it first with up to three `GET`s of the
description, each a `firstuser` line with a `keep`:

1. a `GET` whose answer's schema names the field;
2. a `GET` under the setup's own path;
3. a `GET` whose description says that it answers without a sign-in, with a last word such as
   `properties`, `settings` or `config`, then any `GET` with such a last word.

The field's name in the answer is the description's, else the spelling of `<setup><token>` that
the repository's code uses most, such as `setup-token`. `init` skips a `firstuser` line whose kept
names have values already, so the reads are alternatives. A body that names its user by an
address and by no user name signs in with the address:

```text
  firstuser GET /api/session/properties
  keep setup_token setup-token
  firstuser GET /api/setting
  keep setup_token setup-token
  firstuser POST /api/setup {"prefs":{"site_name":"hydo"},"token":"{setup_token}","user":{"email":"hydo-drive@example.com","password":"Hydo-drive-pass-1"}}
  login POST /api/session {"username":"hydo-drive@example.com","password":"Hydo-drive-pass-1"}
  token auto
```

```text
resource r1 http 10.89.0.12:3000
  service docmost
  firstuser POST /api/auth/setup {"email":"hydo-drive@example.com","password":"Hydo-drive-pass-1","name":"hydo-drive"}
  login POST /api/auth/login {"email":"hydo-drive@example.com","password":"Hydo-drive-pass-1"}
  login POST /api/auth/login {"username":"admin","password":"admin"}   # another account
  token auto                        # a token field (`token`, `access_token`, under `data` too),
                                    # else the cookies that the answer sets
  write POST /api/spaces/create {"name":"{v}","slug":"{v}"}
  sid json id
  read POST /api/spaces/info {"spaceId":"{sid}"}   # a read by POST, with a body
```

Milestone 505 (tentative number) added these sources of routes, bodies and sign-ins:

- Flask's `parent.register_blueprint(child, url_prefix="/p")`, whose prefix replaces the
  blueprint's own, also through a package that imports the blueprint again. Flask's converters
  read as `{name}` (`/<int:id>` is `/{id}`), and a rule without its first slash joins the prefix.
- Fastify's `app.register(plugin, { prefix: '/p' })`.
- A Flask route's body from the marshmallow schema that a decorator names
  (`@validate_args(OnboardSchema)`), with its `required=True` fields. Such a schema refuses a
  field that it does not declare.
- A sign-in route whose handler says so (`login`) at a path that does not (`POST /api/auth`), and
  a setup's or an onboarding's route before a sign-up's, which a setting may turn off. A sign-up
  in a file of another service's sign-in (`oauth`, `oidc`, `saml`, `sso`) does not count.
- The plan's first user is `hydodrive`, letters only, because some sign-ups refuse a dash. A plan
  written before keeps its own lines.

Milestone 503 (tentative number) added three sign-ins and two sources of routes:

- An account without a password. The sign-up takes no password and answers with a token, and a
  sign-in route takes that token as its only required field. A sign-up route counts by its path's
  last word, or by its handler's name (`signupUser`, `register`).
- A sign-in with a step first. A `POST` under the sign-in's path takes a pending token, which the
  sign-in's refusal carries, and fields that `GET` operations give. `init` keeps a field of a
  `4xx` answer when a `keep` line names it, and a `login` body takes kept names too.
- The description's sign-in by its summary or its id ("User login", `createAccessToken`), when its
  path does not say so. The answer's token is a text field that the description calls a token.
- An OpenAPI description in the code's `@swagger` or `@openapi` comments, as swagger-jsdoc reads
  it, with the server's path and the security of its definition.
- NestJS's URI versions: `app.enableVersioning({ type: VersioningType.URI, defaultVersion: '1' })`
  puts `/v1` after the global prefix, unless a route's own `@Version(...)` says otherwise.

```text
resource r0 http 10.89.0.11:3333
  service ghostfolio
  firstuser POST /api/v1/user {}
  keep accesstoken accessToken
  login POST /api/v1/auth/anonymous {"accessToken":"{accesstoken}"}
  token auto
  write POST /api/v1/accounts {"currency":"USD","name":"{v}","platformId":null}
  sid json id
  read /api/v1/accounts/{sid}
resource r1 http 10.89.0.11:1337
  service planka
  firstuser POST /api/access-tokens {"emailOrUsername":"hydodrive","password":"Hydo-drive-pass-1"}
  keep pendingtoken pendingToken
  firstuser GET /api/terms
  keep signature item.signature
  firstuser POST /api/access-tokens/accept-terms {"pendingToken":"{pendingtoken}","signature":"{signature}"}
  login POST /api/access-tokens {"emailOrUsername":"hydodrive","password":"Hydo-drive-pass-1"}
  token json item
  write POST /api/projects {"type":"private","name":"{v}"}
  sid json item.id
  read /api/projects/{sid}
```

A body's field that a currency validator checks gets `USD`, and a field that must be in the body
and may be `null` gets `null`.

The commands and checks:

| file | what it does |
|---|---|
| `workload/first_drive_init` | the plan's setup requests, then one trial write and read per resource. A write that the server refuses with `4xx`, or a read that does not show the write, stops the run with a line `hydo-drive: plan: ...` that names the line to fix. |
| `workload/parallel_driver_drive_write` | one write of a new item to the resource that `HYDO_SEED` chooses, recorded as a `send` of the messages history `drive`, with its outcome in `$HYDO_OUTCOMES` |
| `checks/eventually_drive_serves` | every resource takes a write and shows it within 180 s after the heal (a web app needs about 60 s after a power cut before it signs in again; Milestone 427) |
| `checks/eventually_drive_replicas` | every replica holds every item that its primary holds within 60 s after the heal |

The manifest gets a messages check `writes` with `history: drive`, `final: hydo-drive
readback`, and the claim `acked_outcome: {effect: recorded}`. The read-back reads each
acknowledged or unknown item until it is there or `settle` passes. It writes a `status` record
for each: `s=ok;f=1` when the item holds its value, `s=ok;f=0` when an acknowledged item is
missing, and `s=fail;f=0` when an item of unknown outcome is missing. So a lost acknowledged write
breaks `writes.acked-outcome`. The manifest also gets `errors: true`, `test:` with two writers a
round, and `guest.clock_after_cut: 60`.

The outcome of a write follows one rule. A connection that does not open means that the write
never left: it failed. A `4xx` answer or a Redis error failed too. A `2xx` answer, or `+OK` (and
`+OK` to `SAVE` with `ack save`), acknowledges it. Anything else, such as a reset, a timeout, or
a `5xx` answer, leaves the outcome unknown.

Some APIs answer every request with `200` and put a refusal in the body. Since Milestone 523
(tentative number), a `2xx` answer whose JSON body refuses the request fails the write, the
sign-in or the `setup` line. These bodies refuse: `"success": false`, `"ok": false`, `"status":
"error"` (or `fail`, `failed`, `failure`), a JSON-RPC answer with an `error`, and a GraphQL
answer with `errors` and no `data`.

Edit the plan when the trial write says so, and run `hydo onboard --auto` again: a `hydo/` folder
with a plan is kept, and the run goes on from the images.

#### An app with an install step

Some apps answer no API request until a person installs them. Until then, every request gets a
redirect to the install page, such as `/install`, `/setup` or `/installation`. Since Milestone
523 (tentative number), `hydo-drive init` names such an answer at once:

```text
hydo-drive: plan: resource r0 (10.89.0.11:80): the write failed: POST /answer/api/v1/question: the app answers 302 with its install page (/install): it needs its install step before its API answers. ...
```

Do the install step in a command that runs before `first_drive_init`. Command files run in name
order, so `workload/first_app_install` runs first. The app's documentation names its way:

- a setting of the image that installs at the start, such as an `AUTO_INSTALL` variable with the
  first administrator's name and password in the service's `env:`;
- a command of the app itself, run in its image with `hydo-oci <service> <command>`;
- the install form, sent by the command with the image's own tools (`curl`, `wget`, or the app's
  language), with its form fields and any token that the form page carries.

The same account then signs in with the plan's `login` line.

### More drivers: databases, brokers, object stores, and web apps (Milestone 427)

Since Milestone 427 (tentative number), the plan writer also knows these services by their
images:

| service | what the client does | the acknowledgement |
|---|---|---|
| PostgreSQL, MySQL, MariaDB, Percona | `hydo sql-gen`'s files for `hydo-sql` with the workloads `set` and `bank`, with the user, password and database of the image's environment (`POSTGRES_*`, `MYSQL_*`, `MARIADB_*`). A MySQL root without a password in the environment gets nothing. Only the first database is driven. | the answer of the `INSERT`; `checks/final_sql_set` reads every acknowledged row back |
| NATS started with JetStream (`-js`) | a stream `hydo` on file storage, with 3 replicas when the Compose file has three or more NATS servers; one subject per item | JetStream's answer with the stream's sequence |
| MinIO | a bucket `hydo` with the keys of `MINIO_ROOT_USER` and `MINIO_ROOT_PASSWORD`; a `PUT` carries its body's SHA-256, which the store checks | the `2xx` answer of the `PUT`; the read-back compares the bytes |
| Kafka (`apache/kafka`, `bitnami/kafka`, `cp-kafka`) and Redpanda | a topic `hydo` of one partition, replication factor 3 with three or more brokers; one record per item, produced with `acks=all` | the offset of the produce's answer; the read-back fetches that offset |
| Directus | items of its own collection, signed in as the image's `ADMIN_EMAIL` | the `2xx` answer with the item's id |
| Paperless-ngx | text documents uploaded as `PAPERLESS_ADMIN_USER`, found by title and read back as the original's bytes | the `2xx` answer of the upload (consumption comes later, so `settle` is 120 s) |
| Immich | PNG photos uploaded by an admin that `init` creates, read back as the original's bytes | the `2xx` answer with the asset's id |
| n8n | workflows written by an owner that `init` creates | the `2xx` answer with the workflow's id |
| Mattermost | teams created by a first user that `init` creates | the `2xx` answer with the team's id |
| Listmonk (Milestone 445) | subscribers added by the administrator of `LISTMONK_ADMIN_USER` and `LISTMONK_ADMIN_PASSWORD`, which `--auto` sets where the Compose file leaves them empty; the sign-in is the login page's form, whose redirect carries the `session` cookie. The subscribers' list and its `data.total` are compared with the items | the `2xx` answer with the subscriber's id |
| Mealie (Milestone 445) | recipes saved by the default administrator of a new Mealie (`changeme@example.com`), signed in with the token form of `POST /api/auth/token`, read by their slug and in the recipes' list | the `2xx` answer with the slug |
| Linkding (Milestone 445) | bookmarks saved through the REST API with a token that `workload/first_drive_0_linkding` makes with Django's shell in the image (the superuser `hydo-drive`), read by id and in the list with its `count` | the `2xx` answer with the bookmark's id |
| ntfy (Milestone 445) | messages published to a topic of their own (`PUT /hydo-<id>`) and read back with a poll of the topic; without a cache file its documented loss at a restart (above). `--auto` adds `NTFY_VISITOR_REQUEST_LIMIT_EXEMPT_HOSTS` for the guest's addresses: ntfy answers `429` after 60 requests at once from one visitor | the `2xx` answer of the publication |
| Windmill (Milestone 445) | variables in the workspace `admins`, saved by the first superadmin of a new Windmill (`admin@windmill.dev`), whose sign-in answers the token as its whole text; the server only (`MODE=server`) | the `2xx` answer of the creation |
| Grafana (Milestone 445) | whatever the plan's lines come from (its OpenAPI description), with the image's documented default administrator by basic authentication (`admin` and `admin`, or `GF_SECURITY_ADMIN_USER` and `GF_SECURITY_ADMIN_PASSWORD`) | as the plan's lines say |
| Rocket.Chat (Milestone 434) | messages in the room `GENERAL`, each with the item's id as its `_id`, sent by the admin of `ADMIN_USERNAME` and `ADMIN_PASS`; the sign-in's `data.userId` and `data.authToken` go into the headers `X-User-Id` and `X-Auth-Token`. The room's `msgs` is compared with its messages. `--auto` adds the admin, the finished setup wizard, no request limits, no sign-in code by e-mail and lists of 1000 to the service's `env:` when they are missing. An unlicensed Rocket.Chat 7 or later refuses every message in a guest without network (`hydo guide hazards`, "Programs that need their vendor") | the `2xx` answer of `chat.sendMessage` |

The plan's lines for these drivers:

```text
resource r2 http 10.89.0.5:8055
  setup POST /users {...}           # before `login`: without the session (an admin to create)
  login POST /auth/login {"email":"admin@example.com","password":"pw"}
  header Authorization: Basic ...   # (Milestone 550, from hydo-drive's next pin) a session
                                    # header takes the place of the plan's header of its name,
                                    # and a session cookie joins the plan's
  token json data.access_token      # json <path> or header <Name>: Authorization: Bearer;
                                    # cookie <name>: sent as a cookie (a login that answers
                                    # a redirect with it counts, Milestone 445); json <path> as <Header>
                                    # (Milestone 434): the field as it is in that header, and
                                    # several such lines send several headers
  setup POST /collections {...}     # after `login`: with the session
  write POST /files multipart title={v} file=@{id}.png   # name=value fields, name=@file files
  sid json data.id                  # a dotted path; `.` is the whole answer
  read /files?title={v}             # the reads run in order
  ref results.0.id                  # this read's field becomes {ref} in the next read
  read /files/{ref}/download
  expect file                       # the answer is the uploaded file's bytes
resource r3 nats 10.89.0.6:4222
  stream hydo 1                     # the stream and its replicas; init creates it
resource r4 s3 10.89.0.7:9000
  bucket hydo
  keys minioadmin minioadmin        # the access key and the secret key
  region us-east-1
resource r5 kafka 10.89.0.8:9092
  topic hydo 1                      # the topic and its replication factor; init creates it
```

`hydo-drive` keeps a session in `/tmp/hydo-drive` (the variable `HYDO_DRIVE_STATE` names another
folder), so each write does not sign in again. An answer `401` signs in once more and sends the
request again, because a `401` had no effect. A file's bytes come from the item's id: a `.png`
is a small image whose pixels differ for each item, and any other name is a text of 20 to 120
words that starts with the item's value. So two items never share their bytes, which matters
for a system that refuses duplicates.

Rules that the first measurement of these drivers added (Milestone 427):

- A Kafka node that reads a properties file of the repository has its listeners there. The plan
  writer reads `advertised.listeners` and `listeners` from the repository's `*.properties` files
  when the environment has none, and skips the listeners that `controller.listener.names`
  names: KRaft's controller listener refuses a client's requests. The other members of a Kafka
  cluster get `start_after: started`, because the controllers form their quorum together.
- The probes wait for the app: Directus's is `/server/ping` and n8n's is `/healthz/readiness`.
- Before the build, `--auto` runs `hydo build --check`. When the disk would be larger than the
  engine maps (4096 MiB on hvx without sparse disks), it makes `data.size_mib` smaller, down to 256 MiB, and then sets
  `root.size_mib` down to 1.08 times the root's content. One line says what changed.

### Lists, partial updates, jobs, and documented losses (Milestone 429)

Since Milestone 429 (tentative number), an HTTP resource of the plan can name four more
operations. Each is the general form of a finding that a hand-written client found and a plan of
reads by id did not reach:

```text
resource r2 http 10.89.0.5:8065
  setup POST /api/v4/teams {"name":"hydo","display_name":"hydo","type":"O"}
  keep team id                      # the setup's answer's field `id` becomes {team} in later lines
  setup POST /api/v4/channels {"team_id":"{team}","name":"hydo","display_name":"hydo","type":"O"}
  keep channel id
  write POST /api/v4/posts {"channel_id":"{channel}","message":"{v}"}
  sid json id
  read /api/v4/posts/{sid}
  list /api/v4/channels/{channel}/posts?per_page=200   # the collection's list
  patch PUT /api/v4/channels/{channel}/patch {"header":"{v}"}   # one field of the parent
  aggregate /api/v4/channels/{channel} total_msg_count          # a count that the API keeps
  children /api/v4/channels/{channel}/posts?per_page=200 order  # the list of what it counts
  job POST /webhook/hydo-drive {"item":"{id}"}   # work answered before it is done
  jid json executionId              # the job's id in the answer
  status /rest/executions/{jid}     # where the job's state is read
  done data.status success error crashed canceled   # the states that end a job
  ends 240                          # every job ends within this many seconds after the heal
resource r3 kafka 10.89.0.8:9092
  topic hydo 3
  documented cut Kafka does not call fsync by default   # a loss that the system documents
```

What each line adds:

| line | the command or check | what fails |
|---|---|---|
| `keep <name> <path>` after a `setup` line | `hydo-drive init` keeps the field as `{name}`, in `$HYDO_OUTCOMES` as `@<name>~<value> var`. The manifest gets `test.first_records: true`, so the run and the recovery boot after a power cut have it. Without that key, the workload's first `hydo-drive` command writes the kept names into the run's `$HYDO_OUTCOMES`, which a power cut carries (Milestone 521) | an answer without the field stops `init` with a line that names the `keep` line |
| `list <path>`, `count <path>` | `workload/parallel_driver_drive_list` reads the list as a client does. At the end the read-back reads it until every acknowledged item that its own read finds is in it, or `settle` passes | the assertion `drive.<id>.list_shows_acked` (and `drive.<id>.count_counts_acked` when the count is smaller than the number of those items) |
| `patch <METHOD> <path> <body>` | `workload/parallel_driver_drive_patch` sends it with the command's own `{v}`, while other commands write | the trial patch of `init`, when the server refuses it |
| `aggregate <path> <field>`, `children <path> <list>` | `init` keeps the field minus the number of children. At the end the read-back reads both until the difference is the same, or `settle` passes | the assertion `drive.<id>.aggregate_matches_children` |
| `job`, `jid`, `status`, `done`, `ends` | `workload/parallel_driver_drive_job` starts one job and keeps its id as `^<item>~<job id> job`; `checks/eventually_drive_jobs` (`within=<ends> after=heal`) reads every kept job's state | the check, when a job has not ended by then; a job whose record is gone (404) has not ended |
| `documented <faults> <reason>` | the read-back reads `$HYDO_FAULTS` (the manifest gets `guest.faults_file: true`). After one of the faults (`cut`: a power cut of the whole guest; `power-loss`: a power loss of the resource's service; since Milestone 445 also `kill`, `stop` and `restart` of the resource's service, for a store that keeps its data in memory) an acknowledged item that is gone is not a lost write: its status record is `s=ok` without `f=`, so the messages check does not judge its effect | the assertion `drive.<id>.documented_loss`, with the reason. `hydo onboard --auto` writes its finding key into `hydo/known-findings.yaml` and passes `--known-findings` to its exploration, so the exploration reports it as known and neither runs it again nor shrinks it |

The assertions are `HYDO-ASSERT` records of the type `always_or_unreachable`
(hydo/ASSERTIONS.md). An exploration names a run whose only failure is one of them
`VIOLATION assertion <id>`. A list or children's list with `per_page=`, `limit=` or `page_size=`
that comes back full is not judged, because a page cut there shows no more items.

The plan writer gives these lines from the images and from the repository's OpenAPI description:

- Directus: `list` and `count` of its collection, which its data cache serves.
- Mattermost: posts in a channel that `init` creates, `patch` of the channel's header, and the
  channel's `total_msg_count` against its posts.
- n8n: `list` of the workflows, and a workflow that `init` creates and publishes, whose webhook
  answers with its execution's id and then waits 2 s. Its executions are the jobs, with 240 s to
  end after the heal.
- Kafka (not Redpanda, which syncs by default): `documented cut`, unless
  `log.flush.interval.messages` is 1.
- Redis with the append-only file and its default `appendfsync everysec`: `ack reply` and
  `documented cut,power-loss`. Without the append-only file the acknowledgement stays the answer
  of `SAVE`.
- ntfy without a cache file (no `NTFY_CACHE_FILE`, no `--cache-file`): `documented
  kill,stop,restart,cut,power-loss`, because it keeps its messages in memory and its
  documentation says that a restart loses them (Milestone 445).
- An OpenAPI description: `list` when the collection has a `GET`, with `count` when its answer
  has an integer field such as `total` or `count`. A parent `<col>/{x}` whose answer has such a
  count and whose children `<col>/{x}/<sub>` have a `POST` and a `GET` gives the parent made by
  `init` (`keep parent`), its children as the items, a `PATCH` of the parent, and the count
  against the children.

### Rails routes, Mastodon, Strapi, and folders the image's user writes (Milestone 432)

Since Milestone 432 (tentative number), the plan writer reaches two kinds of API that the route
scan did not read, and `--auto` fixes two traps of the read-only root by itself:

- **Ruby on Rails.** `hydo rules scan --kind writes` reads `config/routes.rb` and the files that
  it loads with `draw` (`config/routes/<name>.rb`): `resources` and `resource` with `only:` and
  `except:`, nested resources, `member` and `collection` blocks, `namespace`, `scope` (`path:`,
  `module:`), and `post`, `put`, `patch`, `delete` and `match ... via:`. A route's handler is
  `<controller>#<action>`, found in `app/controllers/`. The plan's body for such a route holds the
  parameters that the controller permits (`params.permit(:status, ...)` gives
  `{"status":"{v}"}`; `params.require(:post).permit(:title, :body)` gives
  `{"post":{"title":"{v}","body":"{v}"}}`).
- **Mastodon** (`ghcr.io/mastodon/mastodon`, its web service with a port). Its API needs an
  access token, which only the sign-in flow of an app or a Rails console makes. So
  `workload/first_drive_0_mastodon` runs `rails runner` once in the web service's image, as the
  image's user `mastodon`: it makes a confirmed user `hydo_drive` with the plan's token. The
  items are replies to one thread that `init` posts, and the thread's `replies_count` is compared
  with its replies (`/api/v1/statuses/<id>/context`).
- **Strapi** (`@strapi/strapi` in the repository's `package.json`). Strapi makes its REST routes
  from its content types when it starts, so the scan finds none. The plan reads the content
  types (`src/api/<api>/content-types/<type>/schema.json`) and writes entries of the first
  collection type through the admin's content manager, signed in as the first administrator,
  whom `init` registers. A second resource uploads text files through the admin's upload route
  and reads their bytes back from `/uploads`. The import's bind mount of `public/uploads`, a copy
  in the read-only root, becomes a volume on the data disk (`vol/<service>-uploads`).
- **A folder that the image gives to its user.** `hydo build --check` warns about a folder that
  a build step gives to the user that the service runs as (`chown -R mastodon:mastodon
  /opt/mastodon/tmp`), outside the service's mounts: the program writes there. The warning names
  a mount line for each folder, and `--auto` adds a tmpfs with the image's content for each one,
  with one line that names it.
- **A run without faults that fails on the read-only root.** When the run's logs have errors
  such as `Errno::EROFS`, `EROFS: read-only file system` or `[Errno 30] Read-only file system`,
  `--auto` names each folder with the mount line to add.
- **SQL checks wait for the database.** The final checks that `hydo sql-gen` writes
  (`final_sql_set`, `final_sql_bank_after`, `final_sql_counter`) ask again while `hydo-sql` says
  that it cannot read (exit 2), for up to 180 s, so a database that recovers from a kill near the
  end is no error.

### Retries with the same key (Milestone 566)

Since Milestone 566 (tentative number), an HTTP resource can test an API that promises safe
retries. A request sent again with the same idempotency key or event id takes effect once, and
gets an answer. `docs/design/retry-tester.md` explains the choices.

```text
resource r0 http 10.89.0.13:80
  write POST /api/v1/organizers/hydo/events/e1/orders/ {"email":"{id}@hydo.test","comment":"{v}"}
  sid json code
  read /api/v1/organizers/hydo/events/e1/orders/?email={id}%40hydo.test
  idempotency header X-Idempotency-Key   # each write sends its item's id as its key
  retry 60 4                        # the read-back's retries: a 60 s window, every 4th acknowledged write
  dup 409                           # answers that say the key's effect is already there (optional)
  effects /api/v1/organizers/hydo/events/e1/orders/?email={id}%40hydo.test count   # counts an item's effects
```

What the lines do:

- `hydo-drive readback` first sends each write again whose outcome is unknown: no answer, a 5xx,
  or a first answer of 408, 425, 429, or 409 without the word `already`. It also sends every
  `<every>`-th acknowledged write once more. Each retry carries the same body and the same key.
  A resource without `idempotency header` keeps its key in the body, such as `"eventId":"{id}"`.
- A retry whose answer asks to try later goes again every 2 s until the window ends. One of
  these answers acknowledges the write, and the read-back reads it back: a 2xx, a `dup` status,
  or a 4xx whose body has the word `already` or `duplicate`.
- The assertion `drive.<id>.retry_answers` breaks when a retry still answers 408, 409, 425, or 429
  when the window ends, or answers a refusal or a 5xx while the item's effect is there. A retry
  without any HTTP answer is not judged.
- The read-back writes each item's count of effects as `f=<count>`: the `effects` read's number or
  list length, else 1 or 0 from the item's read. The claim `effects: at-most-one` of the messages
  check judges the counts (`hydo guide messages`).

`hydo onboard --auto --retries` writes `idempotency header` and `retry 60 4` for each HTTP
resource whose write is a `POST` with a key. It adds `effects: at-most-one` to the check. The key
is a header that the app's code or OpenAPI description reads (`Idempotency-Key`,
`X-Idempotency-Key`). Without one, it is a field of the write's body that holds the item's id
and names a key (`id`, `eventId`, `external_id`, `reference`, and others). A `POST` without a key gets no lines,
and the run's report says so. From the fingerprint epoch 12 the lines are the default
(`EpochDefaults::drive_retries`).

The variants `examples/pretix/retries`, `examples/svix/retries`, `examples/formance-ledger/retries`
and `examples/meilisearch/retries` run each example with these lines instead of its hand-written
client.

### The consistency workload of an API (Milestone 571, tentative number)

`hydo-drive api` sends creates, updates, reads, lists and deletes of a few objects from several
clients at once, and records every request in the history `api.<resource>`. The check `type:
api-consistency` judges what the clients saw: stale reads, reads that go back in time, deleted
objects that come back, lost updates of an API that claims versions, and a list that disagrees
with the reads after the faults heal (`hydo guide checks`; design `docs/design/api-consistency.md`).
An HTTP resource of the plan takes these lines:

```text
  update PUT /notes/{sid} {"title":"{v}"}   an update of one object: {sid}, {v}, {ver}
  delete DELETE /notes/{sid}                a delete (`delete /notes/{sid}` sends DELETE)
  field title                               the answer's field that holds the value (without it,
                                            the one hydo-<object>-... in the answer's text)
  version header ETag                       the app claims versions (json <path> | header <Name>):
                                            each update names the version that its client read,
                                            in If-Match for a header, and as {ver}
  consistency 3 12 3 150                    clients, operations per client, objects, pause in ms
```

The plan's `write` line creates an object, its first `read` line reads one by `{sid}`, and its
`list` line reads the list. One session of `hydo-drive api` creates `objects` objects and adds up
to `objects` of the objects of earlier sessions. Then each client thread sends its operations.
`hydo-drive api-final`, the check's `final:`, reads every object and then the list, after the
faults heal. The objects are kept in `$HYDO_OUTCOMES` as `&<object>~<id> api`, so a power cut
carries them into the recovery boot.

```yaml
checks:
  - id: api.r0
    type: api-consistency
    history: api.r0
    final: hydo-drive api-final --resource r0
```

`hydo onboard --auto --consistency` writes the lines for each HTTP
resource whose write creates and whose read takes the item's id. The update and the delete come
from the OpenAPI description, a `PUT` or `PATCH` and a `DELETE` of the read's path, else from the
write routes of the code. An update with an `If-Match` parameter or a `412` answer gets `version
header ETag`. It also writes the command `workload/parallel_driver_api_<resource>` and the check
`api.<resource>`. hvx keeps 64 KiB of a VM's console and a session writes about 6 KiB of records,
so a folder that runs on hvx limits the sessions (`test.max_commands`). The example is
`examples/api-consistency`.

### A plan from a recorded session (Milestone 573, tentative number)

`hydo onboard --from-har FILE` and `--from-postman FILE` write the plan from a recorded session
of the app, in the lines of the sections before:

- `firstuser`, `login` and `token` for the session's sign-in;
- `setup` and `keep` for the requests whose answers the write needs;
- `write`, `sid` and `read` for each write route that a later read of the session shows.

A plan from Gotify's web page, signed in by its cookie:

```text
resource r2 http 10.89.0.11:80
  service gotify
  header Authorization: Basic YWRtaW46YWRtaW4=
  header Content-Type: application/json
  login POST /auth/local/login {"name":"chrome 148.0.7778"}
  token cookie gotify-client-token
  setup POST /application {"name":"Groceries","description":"Shopping reminders","defaultPriority":0}
  keep applicationtoken token
  keep application id
  write POST /message?token={applicationtoken} {"title":"{v}","message":"{v}","priority":5}
  sid client
  read /application/{application}/message?since=0
```

The command also writes `checks/eventually_traffic_pages`. It checks that each page that the
session read without a sign-in answers `2xx` again after the faults end. The method is in
`docs/design/traffic-workloads.md`. The steps are in `hydo guide workflow`.

### The steps of a recorded session (Milestone 575, tentative number)

Since Milestone 575 (tentative number), a plan can repeat these steps of a recorded session, and
`--from-har` writes them:

```text
resource r0 http app:8080
  header X-CSRF-Token: {csrf}       the session's CSRF token (the `csrf` line below)
  header X-App-Key: {appkey}        a kept name; left out until `keep appkey` has a value
  firstuser POST /set-password form password1=pw&password2=pw
                                    an answer that redirects (302) ends a first-start request
  csrf GET /login html _token       before `login`: read before each sign-in, which sends it
  login POST /login multipart _token={csrf} username=admin password=pw
                                    a multipart body on a login, firstuser or setup line
  token cookie sid
  csrf GET /bootstrap json csrfToken
                                    after `login`: read with the session after each sign-in;
                                    `json <path>`, `cookie <name>` or `html <name>` (an <input>'s
                                    value or a <meta>'s content); the page's cookies join the
                                    session
  setup POST /api/app {"name":"hydo"}
  keep appkey key
  write POST /api/notes form _csrf={csrf}&title={v}
                                    `{csrf}` in a write, patch or job body (URL-encoded in a form)
```

A session token in a header of its own after a scheme word is `token json token as
x-nd-authorization Bearer` (Navidrome). The CSRF token is kept with the session in hydo-drive's
state folder, so each sign-in gets its own.
These lines need hydo-drive's build of Milestone 575; until the re-pin of the fingerprint epoch
12, run a plan that has them with `HYDO_DRIVE_BIN` set to that build. A recorded `Idempotency-Key`
header becomes the lines of "Retries with the same key" (`idempotency header Idempotency-Key`,
`retry 60 4`).

## gRPC services: generated drivers (`hydo-grpc-gen`)

A system whose inputs are gRPC endpoints needs no hand-written workload client.
`hydo-grpc-gen` reads the service definitions and writes a driver for every RPC: one static
client binary, `hydo-grpc`, with one subcommand per job, plus the project's schema and a plan.
The client sends valid random requests from a seeded stream, records every call's outcome, and
retries the way a careful client does. Source: `hydo/crates/hydo-grpc-gen` (the generator) and
`hydo/crates/hydo-grpc` (the client), Rust (Milestone 113; the Go version of Milestone 91 wrote
the same files).

```sh
hydo/onboard/hydo-grpc-gen <proto dir> [--hints hints.yaml] --out <dir>   # every .proto under the dir
hydo/onboard/hydo-grpc-gen --descriptor-set set.pb [--hints ...] --out <dir>   # protoc -o / buf build -o
hydo/onboard/hydo-grpc-gen --reflect 127.0.0.1:7070 [--hints ...] --out <dir> # a running server's reflection
#   -I <dir>      extra .proto import path (repeatable)    --target host:port   the address in the guest
#   --arch amd64,arm64   also copy hydo-grpc.arm64         --no-build           only the schema and plan
#   --steps N     workload.steps in the starter section     --rel <dir>          base of its relative paths
#   --client DIR  the prebuilt clients ($HYDO_GRPC_CLIENT)  $HYDO_GRPC_ARCH      the default of --arch
```

It writes, under `<dir>`:

| file | what |
|---|---|
| `grpc/desc.pb` | the schema: a `FileDescriptorSet`, dependencies first, no source info, deterministic bytes |
| `grpc/plan.json` | every RPC with its hints, checked against the schema (unknown fields, wrong types and bad paths are errors) |
| `hydo-grpc` | the static guest client for linux/amd64 (musl, rust-lld, host paths remapped: byte-identical from the same sources and toolchain on any machine); with `--arch amd64,arm64` also `hydo-grpc.arm64` for the Mac backend (example `hydo/grpcgen/demo/hydo-mac.yaml`); with `--arch arm64` alone the starter section stages `hydo-grpc.arm64` |
| `workload/parallel_driver_<rpc>` | one test-composer command per RPC with a weight (and per scenario), in the `hydo/workload/` layout, with a `# hydo: timeout=` header |
| `hydo.grpc.yaml` | a starter section to merge into `hydo.yaml`: files, `env:`, a `test:` section with the commands, `workload.retry`, and the numbered-steps `workload:` as a commented alternative |

The generator copies the clients from `--client DIR` (`$HYDO_GRPC_CLIENT`): `DIR/hydo-grpc` for
amd64 and `DIR/hydo-grpc.<arch>` for another architecture. In this repository
`hydo/onboard/hydo-grpc-gen` builds the generator for the host and the clients of `--arch` with
`hydo/grpcgen/build-client.sh` (the pinned Rust toolchain and the two `*-unknown-linux-musl`
targets, `docs/BUILD-PINS.md`), then runs it with `--client` pointing at them. (The Linux release ships the generator as
`bin/hydo-grpc-gen`, whose `--client` defaults to its `guest/` directory with the x86_64 client
`guest/hydo-grpc`; the Mac release does not ship it yet.) Put `grpc/` at `/etc/hydo/grpc` and the client at
`/bin/hydo-grpc` (the starter section does).

### What the client does

| command | use |
|---|---|
| `hydo-grpc steps $HYDO_FROM $HYDO_TO` | `workload.run`: each step runs `steps.calls` operations on each of `steps.concurrency` workers, the RPC (or scenario) drawn by weight |
| `hydo-grpc retry` | `workload.retry`: re-sends, with the identical request, every operation whose last outcome was unknown and whose RPC has `retry` |
| `hydo-grpc drive <rpc\|scenario> [N]` | one composer command: `drive.calls` (default 2, or N) operations; exit 0 if all ended ok, 1 if one ended failed or unknown (the composer records a failed operation; it never exits 100) |
| `hydo-grpc call <rpc> ['<json>'\|-]` | one call; prints the response as JSON; exit 0 ok, 1 definite failure, 2 unknown -- the invariant convention, for read-backs |
| `hydo-grpc gen <rpc> [N]` / `list` | print generated requests / the plan's RPCs |

Unary, server-streaming, client-streaming (`stream_len` messages) and bidirectional RPCs are
supported. Every attempt has a deadline (`deadline_ms`). An operation whose outcome is unknown is
retried at once with the same request up to `retry.attempts` times; a definite failure never is.

**Outcomes.** The gRPC status decides: OK is ok; INVALID_ARGUMENT, NOT_FOUND, ALREADY_EXISTS,
PERMISSION_DENIED, UNAUTHENTICATED, FAILED_PRECONDITION, OUT_OF_RANGE, ABORTED, UNIMPLEMENTED are
definite failures (the server rejected the request before acting); DEADLINE_EXCEEDED,
UNAVAILABLE, CANCELLED, UNKNOWN, INTERNAL, DATA_LOSS and RESOURCE_EXHAUSTED are unknown (the
request may have taken effect: a deadline passed while the server worked on, a connection
reset, a crash half-way). A non-status error is unknown. `classify:` overrides a code per RPC
for an API that documents a stronger promise.

**Records.** Every attempt is two lines in the history recorder's format (`HYDO-HIST`,
`hydo/HISTORIES.md`), history `grpc` (`record.history:`), in `/tmp/hydo/grpc/calls`
(`$HYDO_GRPC_CALLS`) with the bodies, and on the guest console without them (`record.console:
brief`, the default; `full` or `off`), so a few hundred calls fit in hvx's 64 KiB console:

```
HYDO-HIST grpc <process> invoke <time> <rpc> <op> <request JSON>
HYDO-HIST grpc <process> ok|fail|info <time> <rpc> <op> <CODE> <response JSON or status message>
HYDO-HIST grpc 0 invoke 13472685048 orders.v1.Orders/Create 11 {"request_id":"r11","customer":"bob",...}
HYDO-HIST grpc 0 info 14474532744 orders.v1.Orders/Create 11 DEADLINE_EXCEEDED context%20deadline%20exceeded
```

`<process>` is the worker (steps mode) or the OS pid (a composer command), with one operation in
flight; the operation `<f>` is the RPC; `<op>` the operation id, the same for its retries (each
retry is a new invocation with the same request); `<time>` guest nanoseconds since boot
(CLOCK_BOOTTIME, deterministic under hydo); bodies are compact protobuf JSON (proto field names);
every token is percent-encoded (`%20`, `%40` for `@`; `%` alone is empty). `hydo/history`'s parser
reads them; no ready-made checker has a model for arbitrary RPCs, so a `checks:` entry that names
history `grpc` needs RPCs that are reads and writes of a register (a future converter), and
otherwise the records are for reading a failing run. An RPC with `outcome_id:` also writes the
value of that request field to `$HYDO_ACKED` (ok) and `<id> ack|failed|unknown` to
`$HYDO_OUTCOMES`, the files invariants read. The first ok / definite failure / unknown outcome of
each RPC in a run is also a `HYDO-ASSERT` record of type `reachable` (`grpc.<rpc>.ok`, `.failed`,
`.unknown`).

**Determinism.** A request is a pure function of the seed and of where it runs -- under the
test composer the entry's `HYDO_SEED` (so the schedule token `W=`, which the explorer draws and
shrinks, decides the requests as well as the mix); in steps mode the step and the worker
(stream `splitmix64(seed, step, worker)`) -- plus values taken from earlier responses and a
run-wide counter for unique values; never host time. The seed is `--seed`, else
`$HYDO_GRPC_SEED` (the starter section sets it in `env:`), else the file `/tmp/hydo/grpc/seed`,
else `hydo_grpc_seed=` on the kernel command line, else the hints' `seed`.

### The hints file

Everything is optional; unknown keys are errors.

```yaml
target: 127.0.0.1:7070      # the server (default 127.0.0.1:50051); per RPC: target:
deadline_ms: 1000           # per-attempt deadline (default 2000); per RPC: deadline_ms:
seed: 1
services: [orders.v1.Orders]                 # only these services (default: every one)
steps: {calls: 2, concurrency: 1}            # per step: operations per worker, workers in parallel
drive: {calls: 4}
record: {console: brief, history: grpc}      # console: off | brief | full
defaults:                                    # where a field has no hint
  string_len: [1, 10]   bytes_len: [0, 16]   repeated_len: [0, 3]   map_len: [0, 2]
  depth: 4              message_prob: 0.85   optional_prob: 0.7     oneof_none: 0
rpcs:                       # key: Method, Service/Method or the full name
  Create:
    weight: 3               # relative frequency (default 1; 0 = never drawn)
    retry: {attempts: 4, backoff_ms: 100, at_end: true, end_tries: 8}
    outcome_id: request_id  # a single scalar request field
    classify: {ABORTED: info}                # code -> ok | fail | info
    oneofs: {payment: [card]}                # allowed members of a oneof
    stream_len: [1, 3]                       # client-streaming: messages per call
    fields:                 # request field paths; a repeated field's hint applies to each element;
                            # maps: <field>.key / <field>.value
      request_id: {unique: true, prefix: r}  # r1, r2, ... (an integer: range lo, lo+1, ...)
      customer: {choice: [alice, bob]}       # also enum value names, numbers, true/false
      amount_cents: {range: [1, 50000]}      # numbers, inclusive
      items: {len: [1, 3]}                   # strings/bytes: length; repeated/map: entries
      items.sku: {format: digits, len: [3, 3], prefix: sku-}   # alnum lower digits hex uuid
      note: {prob: 0.5}                      # presence of an optional / message field
      page_token: {omit: true}
      region: {value: eu-1}                  # a constant
  Cancel:
    fields:
      id: {from: Create.id}  # a value an earlier call returned: <rpc>.<path> (response),
                             # <rpc>.request.<path>; or {rpc:, path:, side:, pick: random|latest,
                             # fallback: skip|generate}. skip: the call waits until one exists.
scenarios:                   # optional fixed sequences, drawn like an RPC
  - {name: create_cancel, weight: 1, calls: [Create, Get, Cancel]}   # `from` takes this worker's latest
```

Without hints every value is still valid for its type: integers mostly small and non-negative,
with the edges (0, 1, the maximum) and a few negatives; finite floats; lowercase alphanumeric
strings; declared enum values without `*_UNSPECIFIED`; one member of each oneof; distinct map
keys; proto2 `required` fields always set; nesting bounded by `depth`; Timestamp in the 30 days
after 2026-01-01, Duration up to an hour, empty Any/Struct. What a server rejects for business
reasons (an amount of 0, an unknown id) needs a hint: those calls are recorded as definite
failures, which is valid input but rarely the interesting part.

Values for `from` are kept in pools under `/tmp/hydo/grpc/pool/` (request fields after an ok or
unknown outcome, response fields after an ok), shared by the processes of one run.

### With the test composer, or numbered steps

The starter section uses the test composer (MANIFEST "The test composer"): one
`parallel_driver` per RPC with a weight (`run: [/bin/hydo-grpc, drive, <rpc>]`, a `timeout:`
that bounds `drive.calls` operations whose every attempt runs into its deadline) and per
scenario, the same commands as files in `<out>/workload/` for a `hydo/` folder, and
`workload.retry: /bin/hydo-grpc retry` (hydo runs it after the faults heal; the
composer leaves `workload.retry` alone). The composer draws commands uniformly, so `weight:` only
matters in steps mode; give an RPC weight 0 to leave out its command. Without the composer, the
commented `workload:` in the starter section runs `hydo-grpc steps` per step range; a plan
whose invariants need one operation per step (the stack's ids 0..29) uses that mode.

### Example and evidence

`hydo/grpcgen/demo/`: an order service (`orders.v1.Orders`: Create, Get, Cancel, List) on Redis
with one planted bug, driven only by generated drivers under the test composer: `proto/`, `hints.yaml`, `hydo.yaml`
(`params: mode: buggy|fixed`), `build.sh`. The stack's front door has a `.proto` too
(`hydo/stack/proto/hydo/order.proto`, `hydo/stack/grpc-hints.yaml`), and
`examples/stack/hydo-grpcgen.yaml` is the stack manifest with the generated driver in place of
`hydostack place/retry` (numbered steps). Results: `docs/HISTORY.md`, Milestone 91.

Limits: a server that needs TLS, auth metadata or custom headers is not supported (plain-text
HTTP/2 only); `from` carries scalar and enum values, not whole messages; values a request needs
from another system (a payment token) must come from hints.
