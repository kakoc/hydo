# Use cases: what hydo serves and what it could serve

This page lists every use case that hydo serves today, and every idea for one that it does not
serve yet. Read it to see all of hydo's capabilities in one place, and to choose what to build
next. It is a reference: each row names a command or a key, and where its proof is.

hydo runs a whole system in one virtual machine (VM): the services, their databases, and a client
that uses them. An image is the built guest of one project. A schedule is one line of text that
names the faults of one run, for example `disk=none | run K=redis@11+1 C=24`. The same image and
the same schedule give a bit-identical run. A finding is a run that broke a check, shrunk to the
fewest faults that still break it.

Each row has one of these status words:

- `built`: the capability is in `main`, and a recorded run proves it. The row names the run.
- `partly built`: the capability is in `main`, with gaps that an open item or a milestone names.
- `idea`: the capability is not built. The section [The ideas](#the-ideas) describes it.

A row says "not hydo's job" when the technique needs something that a VM cannot give. Examples
are production traffic and real users. Every status comes from `docs/CURRENT-STATE.md`, a milestone of
`docs/HISTORY.md`, or an example's results page (`hydo/onboard/examples/<name>/RESULTS.md`).
"M238" is short for Milestone 238 of `docs/HISTORY.md`, and "open item 13" is item 13 of
`docs/OPEN-ITEMS.md`.

## The map against the testing stages

A common chart of testing sorts the techniques into four stages: before production, at deploy,
at release, and after release. The tables below take the chart's techniques in its order.

### Before production

| Technique | What hydo has | Status | Evidence |
|---|---|---|---|
| Unit tests | `workload.kind: test` runs a team's own test program in the VM as one step, with faults only when `faults:` lists them. The guide shows a Go and a Rust test program (M461), and each `hydo build --set` variant of the program keeps its own image. | built | M205; the examples `nats-flaky-8363`, `etcd-flaky-22796`, `qdrant-flaky-10200`, and `datafusion-flaky-20027` (M458, M461) |
| Functional tests | Commands in `hydo/workload/` use the system, and checks in `hydo/checks/` say what must hold after each run. | built | Every example; `docs/ONBOARD.md` |
| Component tests | One service runs against fakes of its outside services (`fakes:`), ready-made emulators (`emulators:` for Stripe, SMTP, and S3), or a fake from an OpenAPI description (`hydo fake from-openapi`). Emulators run on service networks (`network: bridge`) too since M316. The s3 emulator answers conditional writes 412 as S3 does, and `H=s3.put_if_absent@...:status=412` makes a lost race (M329). The s3 emulator writes its objects without an fsync, so a power cut of the whole guest loses objects it acknowledged (M343). Since M354 `durable: true` keeps them: the emulator's folders get ext4's attribute `S`. The s3 emulator answers conditional writes 412 as S3 does, and `H=s3.put_if_absent@...:status=412` makes a lost race (M329). The s3 proxy's request shapes and conditional routes ran in a VM on hvx, the Mac engine, and KVM in M341. | built | M89, M242 (`checkout`), M249 (`openapi-payouts`), M316, M329, M341 (`checkout/hydo-s3.yaml`), M343 (`greptimedb`), M354 (`checkout/hydo-s3-cut.yaml`); open item 171 |
| Fuzz tests | `hydo fuzz` calls a Rust function with generated inputs natively. `hydo fuzz --vm` makes the calls inside the VM under power cuts and disk errors, and under clock steps, pauses, and kills inside a call. `hydo explore` draws the faults of each run from a seed. | partly built | M275, M282, M289, M292, M296 (`fuzz-vm`), M307 (enumerations, trait methods, `build` lines), M308 (a third evaluation: 9 known upstream bugs reproduced), M318 and M326 (its findings fixed). M327: a fourth evaluation, and M333 its findings fixed. Open items 139 and 163. |
| Property-based tests | Function contracts (`// hydo: requires` and `ensures`) judge each generated input of `hydo fuzz`, and each call in a whole-system run. Value properties (`// hydo: keep`) judge a recorded value along its history. | partly built | M241, M255, M291 (`blnk`); open items 113 and 146 |
| Formal verification | Not hydo's job. A proof covers every state of a model, and hydo checks only the runs that it makes. | not hydo's job | |
| Static analysis | `hydo rules scan` lists a project's promises from its sources. `hydo rules scan --kind clock` lists the code that measures a duration with the wall clock. Both read text, not syntax. Since M324 the clock audit leaves out test code inside source files and ranks first the code of the Cargo and Go programs that the services of `hydo.yaml` run. Until M382 it did not follow a project's own clock function in Rust, such as GreptimeDB's `current_time_millis()` (M343). Since M350 it also lists a reading of the clock kept as the order or the version of data, such as the timestamp of Garage's CopyObject (M349). `hydo rules scan --kind writes` lists the routes of a project's API that write, each with its handler, from the router code of five languages, `.proto` files and OpenAPI files (M344). Since M350 it reads a Rust enumeration of endpoints too, and lists Garage's 42 write routes. It found no route in Kvrocks, whose commands are a C++ table (M351). The clock audit found no place in Kvrocks, which reads the wall clock through its own `util::GetTimeStamp` (M351). Since M355 the clock audit follows a C++ wrapper of the clock, Kvrocks's `util::GetTimeStamp`. The write scan reads the command tables of Redis-compatible servers in C and C++, 142 commands of Kvrocks. Since M381 `hydo rules scan --kind sync` lists the code that can answer a write before it is synced. On the tagged sources of 12 known places it listed all 12 as `high`. 25 of 30 sampled places were real. Since M382 the clock audit reads Erlang, Elixir, and bundled code (`vendor/`, `third_party/`, `deps/`, Bazel's external repositories), follows a project's own clock by data flow, and gives fallback schedules without a place. It names the clock findings' places of Typesense, VictoriaMetrics, Restate, GreptimeDB, RabbitMQ, and Prometheus. | partly built | M236, M248, M324, M343, M344, M349, M350, M351, M355, M381, M382; M342 (Prometheus's finding 2); open items 110, 117, 122, 166, 171, and 173 |
| Mutation tests | `hydo rules check --mutate` plants a change of the stored state and says whether each rule catches it. A change of the program is not built. | partly built | M236; open item 110 |
| Coverage | hvx traces the guest's code with Intel Processor Trace (`HVX_EXPLORE_PT_ELF`). A CI report names the properties that no run reached. Coverage-guided exploration found no bug sooner. `error_paths: true` records which error-handling places of a program ran, on the Mac engine, and `hydo report --paths` lists the places that only faults reached and the places never reached. `all_functions: true` records which functions of the program ran in each run and when, and `hydo explore --live` shows them on a map of the code while the exploration runs. Each function's first caller in a run is recorded too, and `--showcase` draws the calls as a tree from the program's entry points. | partly built | M40, M41, M44, M197, M306 (`blnk`), M394 (`blnk`, `contracts-ledger`), M397 (`blnk`); open items 155 and 201 |
| Benchmarks | `perf:` in the manifest counts the work of each workload step, and `hydo perf compare A B` says each change in words. The work is exact on hvx only. | partly built | M237 (`perf-kv`) |
| Contract tests | For functions, see the property-based row. For APIs, `hydo fake from-openapi` builds a fake from the provider's published description, so the client runs against that contract. | partly built | M241, M249 |
| Lint | Not hydo's job. A linter reads source text, and hydo runs programs. | not hydo's job | |
| Acceptance tests | Business rules are checks: a SQL query over the system's tables, or the generic rule over the client's acknowledged operations. `hydo rules check` validates proposed rules on runs without faults. Since M560 `hydo rules propose` proposes such checks from the tables and the code that the repository declares, and `hydo onboard --auto` writes them. Since M562 it also reads Rails, CodeIgniter, Knex, Kysely, Sequelize, TypeORM, Doctrine, Prisma, Drizzle, GORM, xorm, and Ecto, and SQLite files. | built | M215, M218, M224, M236, M251 (`blnk`, `lago`, `saleor`), M560 and M562 (tentative numbers; open items 322 and 323) |
| Regression tests | `hydo save` keeps a finding's schedule in `hydo/regressions/`, and `hydo repro --regressions` replays every saved one. A regression that needs other build parameters names them (`# params: k=v`), and is replayed only on an image built with them (M355). Since M360 `hydo save` writes that line for an image built with `--set`, and since M363 with the defaults too when the manifest has `params:`. It gives a second finding of one filename a file of its own. `hydo ci run` reports such a regression as left out. | built | M197, M269, M355, M360, M363 |
| Smoke tests | `hydo doctor` checks the machine, `hydo build --check` checks the project, and the schedule `disk=none \| run` runs the system once without faults. Since M407 `--check` refuses an x86_64 disk that hvx does not map, with the size of each part. Since M424 it warns about image services that miss the top-level `env:` or `/dev/shm`, that write outside their mounts, or whose PostgreSQL storage is smaller than its WAL. Since M523 (tentative number) `--check` gives no warning about a writable folder around a mounted data folder. It gives none about a data folder that the entrypoint gives to its user, and its arm64 root fit counts the measured tree once. | built | M239, M407, M424; the quickstarts |
| Usability tests | Not hydo's job. They need people who use the product. | not hydo's job | |
| UI and UX tests | `browser:` runs a team's Playwright tests in the VM and watches every page. `browser.explore` walks through the pages without tests, and `browser.read_back` checks that the pages show what the server acknowledged. `browser.screens: compare` compares screenshots pixel for pixel. The look and feel needs people. | partly built | M253, M254, M258, M273, M284, M334, M390 (`web-shop`, `memos`, `vikunja`); open items 124, 131, 145, and 167 |
| Penetration tests | Not hydo's job. They need an attacker's tools and goals. `hydo fuzz` of a decoder of untrusted input is the nearest capability (Qdrant's `decompress_sequence`, M275). | not hydo's job | |
| Threat modeling | Not hydo's job. It is a design review that people do. | not hydo's job | |
| Performance tests | `perf:` counts work per step, and `hydo run --memory` prints each service's peak memory. Since M485 it also suggests a `guest.ram_mib` that counts the root in RAM, because on the Mac a smaller guest runs faster. Since M487 each run reads the guest's memory at its end without a replay. `hydo run` and `hydo explore` name a guest that used far less than its size. `hydo onboard --auto` lowers a new manifest's size before any fingerprint is recorded. Time in the VM is virtual, so speed on real hardware is out of reach (`docs/LIMITS.md`). | partly built | M237, M239, M485, M487 (tentative numbers) |

### At deploy

| Technique | What hydo has | Status | Evidence |
|---|---|---|---|
| Integration tests | The whole system runs in one VM. `hydo onboard`, `hydo compose`, and `hydo k8s` start the project from a repository, a Compose file, or Kubernetes manifests. `hydo.yaml` reads YAML anchors and `<<` merge keys, and an image's FIFOs reach its root, since M316. Images of a private registry are fetched with the credential of `docker login`, and `--from-docker` takes an image from the local Docker, since M320. Since M317 (the fingerprint epoch 5) an image service mounts its system folders once per boot, so a readiness check cannot hide its `/dev/shm`. Since M324 `hydo build` warns when the roots do not fit in the Mac's guest RAM or hvx's disk. Since M331 (the fingerprint epoch 5) each image service has a `/tmp` of its own, as a container has. `hydo compose` then writes `root.share_images: true` for services of one image, so they share one copy of the image's root. Since M338 (the fingerprint epoch 5) an image's hard links stay links in the Mac's root. An image service then sees the cgroup2 files under `/sys/fs/cgroup`, on the Mac engine, hvx and KVM (M341), and the warning counts the whole root and its compressed archive. Since M363 the import's workload placeholder names the service that takes the writes. Since M374 it writes a group with `links: all` for the services of one image and one command, so the explorer cuts the links between a cluster's nodes. Also since M374 `hydo build` warns of a `storage:` file system that the image's user cannot write. Since M402 `hydo onboard --auto` writes a first client too. hydo's `hydo-drive` writes and reads back items of its own through a Redis-compatible store or an HTTP API, so the first exploration needs no code. Since M407 a service without `ports:` gets the port that the Compose project names, before the image's first `EXPOSE`. The import reads a sibling's published port, the others' `<name>:<port>`, its own command and mounted files, and its healthcheck. Since M413 `hydo build` reads zstd-compressed layers. Also since M413 a service's `restart:` policy is in force while hydo starts it again after a fault. A service that exits because its database is still down then comes back as under Docker. Since M421 the import leaves out a `user:` that a person must fill in, such as `UID:GID`, with a warning. Since M422 a service's own file system has an empty root, without `lost+found`, as a new Docker volume has. Since M428 the import writes Compose's `ulimits:`, which hydo sets before the service starts. Also since M428 `own_parent: true` gives an image service's program a parent of its own, as a container's process 1. It takes the signals a program sends its parent (gunicorn's SIGUSR1), and it is the default from the fingerprint epoch 8. Since M431 a name lookup that `/etc/hosts` cannot answer fails at once (`guest.resolv_conf`), a readiness check's `hydo-oci` runs as the service's user (`guest.ready_as_user`), as Docker's healthcheck does, both defaults from the fingerprint epoch 8. A mount may take a service's `/tmp`, and `aliases:` keeps a Compose name with a hyphen in `/etc/hosts`. Since M434 `writable: overlay` gives an image service a container's writable root that keeps only the changes. `drop:` leaves an image's build tools out of its root, so Zulip's published image fits hvx's disk. Since M485 `hydo build --check` names known large parts that a server does not run, such as MySQL Shell (491 MiB of `mysql:8.4`), with the `drop:` entry. The guide says how to seed a database whose first start is heavy. Since M435 a service without `depends_on` starts after the services that its environment or command names as a host. A one-shot container is a job that runs once, and MongoDB 5.0 and later get `guest.cpu: v3`. So `Rocket.Chat`'s own Compose files start as under Docker. Since M440 the Mac engine runs these keys too, and an arm64 image with `writable: overlay` boots the kernel for containers; since M443 KVM does too. `hydo onboard --auto` and the arm64 `hydo-drive` ran Directus and Mastodon there, after a person raised the import's `guest.ram_mib` (open item 241). Since M443 `pid_namespace: true` starts an image service as process 1 of a PID namespace of its own, as Docker does. s6-overlay's `/init`, in Karakeep's image and every image of `linuxserver.io`, then starts, and `hydo compose` writes the key for such an image. An image built at the fingerprint epoch 8 (M447) gets more of Docker's defaults without keys. Each image service has its own `/dev/shm` and parent process, and its readiness check runs as its user. A volume is filled once, and a user id without a name gets the group 0. Since M521 `fetch-images.sh` says how to make an image that `--from-docker` saved when another machine's Docker does not hold it, and the import warns when the folder has the Dockerfile. Since M535 the import expands `${VAR}` in a `.env` value. It takes the preceding lines, as Compose does. Since M551 (tentative number) every Compose volume on `/data` is a folder of its own, as Docker's volume is, and no longer the data disk's root. From the epoch 11 (M552; the default since M553, tentative number) each service's `/etc/resolv.conf` names a nameserver, as a container's does. PgBouncer's resolver needs one. Since M556 (tentative number), from the fingerprint epoch 12, the import starts the nodes of one cluster together (`start_after: started`), 2 s apart, as Docker does. A second `groups:` list then merges with the import's. KurrentDB's image gets room for its chunk files of 256 MiB. Since M558 (tentative number) an image whose start starts its daemons with `service` or `systemctl` gets `pid_namespace: true` from the import, `hydo build --check` or `--auto`, so QloApps' Apache starts. The import lists the services it renamed, and its messages name them as `api_worker (Compose: api-worker)`. | built | M84, M214, M229, M243, M316, M317, M320, M324, M331, M338, M341, M363, M374, M402, M407, M413, M421, M422, M428, M431, M434, M435, M440, M443, M447, M521 (tentative numbers); every example |
| Tap compare | `hydo compare-versions` runs the same schedules on two versions and compares the verdicts, the client's outcomes and histories, and the stored state (`services[].compare`). `hydo versions` replays one finding on several versions. | built | Milestone 298 (Redis settings, Formance Ledger v2.3.24 against v2.4.0); M221 |
| Load tests | `parallel_driver_` commands run copies of a workload command at once, so races show without faults. Since M559 (tentative number) `hydo explore --strategy races` starts as many commands together as the plan allows and holds the packets to the services' ports in lockstep slots (`slot,<ms>ms`), so the requests meet on purpose. Throughput is not hydo's job: time in the VM is virtual, and a guest has at most 8 GiB of RAM. | built for concurrency | M86; `formance-ledger`, `blnk`, `medusa`; `mattermost` (M414): 8 clients at once lost posts from a channel's message count when header changes ran beside them. |
| Shadowing | Not hydo's job. It sends copies of production traffic to a new version. The nearest command is `hydo compare-versions`, on schedules instead of traffic. | not hydo's job | |
| Configuration tests | Build parameters (`params:`, `hydo build --set k=v`) give one image per setting, and `hydo versions --param` replays a finding per setting. The idea [Configuration as an explored dimension](#configuration-as-an-explored-dimension) draws the settings. | partly built | `dragonfly` (`--set takeover=yes`), `swupdate` (`--set dio=1`); Milestone 299, being built; `iggy` (`hydo explore --configs` over the topics' `durability`, M314), `clickhouse` (`fsync`, three values, M311) |
| Soak tests | The idea [Soak tests with exact resource counts](#soak-tests-with-exact-resource-counts). `hydo run --memory` (M239), `perf:` (M237), and the resource account of each run (M406) are its first parts. | idea | |

### At release

| Technique | What hydo has | Status | Evidence |
|---|---|---|---|
| Canary releases | Not hydo's job. A canary needs a share of production traffic. The upgrade token `U=` tests the switch of a version itself, member by member, with rollbacks. | not hydo's job | M238 (`etcd-upgrade`) |
| Monitoring | Not hydo's job. It watches a live production system. | not hydo's job | |
| Traffic shaping | Not hydo's job in production. Inside the VM, `N=` (loss, delay, and partitions) and `O=` (one-way loss) shape the guest's traffic as faults. | not hydo's job | M24, M195 |
| Feature flags | Not hydo's job to serve flags. A flag can be a build parameter, and the idea [Configuration as an explored dimension](#configuration-as-an-explored-dimension) would draw its values. | not hydo's job | |
| Exception tracking | In production, not hydo's job. Before production, `errors: true` makes each error-level line of a service's log a finding until its kind is accepted. Since M523 (tentative number) a line in color is read without its color codes, with zerolog's `ERR`. | built | M94, M215 (`formance-ledger`, the only signal of ledger#2542) |

### After release

| Technique | What hydo has | Status | Evidence |
|---|---|---|---|
| Teeing | Not hydo's job. It copies production traffic. | not hydo's job | |
| Profiling | `perf:` gives the exact work of each step on hvx. The experiment `HYDO_COST` counted flushes, writes, and branches per phase. Exact profiles per function are the idea [Exact profiles](#exact-profiles). | partly built | M198, M237 |
| Logs and events | Each run keeps its control transcript and the services' logs (`<run>/logs/`). A failing workload command leaves its last lines in `one.log`, and the diagnosis writes its output beside the services' logs (M348). `hydo inspect events` shows the timeline, and `hydo report --html` shows a failure as one web page. Since M420 every run keeps each composed command's output in `commands/`, a passing run's too. Since M428 `guest.violation_logs` keeps the end of each service's log in `logs/` after a verdict that is not OK, without a replay. It is the default from the fingerprint epoch 8, and `hydo inspect logs` keeps the end of a long log. Since M440 it works on the Mac engine too. Since M449 a run that the engine ends, by its exit budget or a SPIN, keeps the end of each service's log too. The host reads the logs from the guest's memory at the engine's last stop, also in a boot. Since M463 a failed run also keeps the agent's events (`agent-events.jsonl`), which hvx's console does not carry, so its diagnosis needs no replay when the kept logs explain the failure. Since M484 `hydo inspect logs <run dir> <service>` answers a run without an ending from those logs. Since M558 (tentative number), from the fingerprint epoch 12, a long log keeps its start and the lines between that name an error, besides its end. The diagnosis of a failed check shows the lines that the check printed before its last one. | built | M178, M220, M228, M239, M348, M420, M428, M440, M449, M463, M484, M558 (tentative numbers) |
| Chaos tests | `hydo explore` draws kills, pauses, partitions, power cuts, disk faults, clock steps, storage faults, faults of the disk's blocks, and upgrades, and shrinks each failure to a replayable schedule. hydo does it in a VM before release, not in production. Since M374 a group may restart its killed members together, for a cluster whose readiness needs a quorum. Since M420 a member that cannot come back alone starts again with its peers that are down. Since M513 a restart's readiness check waits while a service it needs is paused, and since M518 also while it is down or cut off. Since M521 a power cut carries each line of `$HYDO_ACKED` as the workload wrote it, and `hydo explore` warns when `faults:` lists kinds that its strategy draws only with `--new-faults`. Since M530 the default strategies draw pauses, clock steps and one-way network faults for an image built at the fingerprint epoch 10 or later, without `--new-faults`. Since M526 a check that fails while a fault window could explain the failure is judged only after the window, for example during loss on the service's own port. A restart that no check judged is a warning of the run. Since M529 a restart under a delay fault on a path it needs gets more time, and a verdict that still fails names the delay. A restart by a service's own restart policy waits as a scheduled one does. | built | M38, M102, M195, M238, M245, M313, M374, M420, M513, M518, M521, M526, M529, M530. Every example, among them `greptimedb` (M343: region failover with the WAL in Kafka and the data on S3) |
| Monitoring | Not hydo's job. | not hydo's job | |
| A/B tests | Not hydo's job. They need real users. | not hydo's job | |
| Tracing | Value history (`// hydo: record`) records chosen values at every call without a change of the run. `HYDO_PREEMPT_RECORD=1` records each forced preemption point. `hydo diff` names where two runs first differ, and `hydo explain --why` names where the system first behaved differently, with the services' logs and stacks there. | partly built | M165, M208, M285, M412; open items 77, 146, and 212 |
| Dynamic exploration | `hydo explore` searches the fault space from seeds, and `browser.explore` walks through a web app's pages. `--shard I/N` and `--merge` spread one exploration over many machines. An exploration that refuses before its first run exits with status 5, so a script tells it from one that ran (M328). An option whose draws the engine refuses, or that has nothing to act on in the image, is refused then, one line each (M345). So is an option whose draws the manifest leaves nothing of (M348). Its `stats.json` and `hydo stats` show the curve of new behaviour, the cost, the faults drawn, and how many runs fit in a budget (M336). On the Mac engine the workers of one exploration share the snapshots' RAM, so more of them fit (M335). A run that the host's lack of memory ended is run again, then counted as not run, never as a failure (M420). On KVM the pool takes the threads that are free now, and it starts more workers when the first ones' memory allows. A runner of 4 threads makes about twice the runs per minute (M500, tentative number). The replays after an exploration run side by side (M504, tentative number). On hvx the pool keeps one more VM and 1 GiB free, and with `--workers` it prints the count the machine would give (M508, tentative number). Where it gives more workers, the hvx workers make one VM ahead between them; the four-service stack runs 4 workers instead of 3 (M516, tentative number). On hvx each worker resets its VM in place for every run, and explorations take 23 % to 29 % less time. The memory gate starts more hvx workers from what their snapshots hold, so the voting app runs 3 or 4 workers (M525, tentative number). On KVM the engine reads each run's resource account itself, and the host sleeps while the guest runs. Redis explores 9 % to 12 % faster, the voting app 5 % to 6 %, and the stack 3 % to 7 % (M534, tentative number). | built | M38, M102, M258, M304, M328, M335, M336, M345, M348, M420, M500, M504, M508, M516, M525, M534 |
| Real user monitoring | Not hydo's job. It needs real users. | not hydo's job | |
| Auditing | `hydo rules scan --kind clock` audits the code for durations on the wall clock, also in bundled libraries (M382). The control transcript records every command and fault of a run. An audit of access or compliance is not hydo's job. | partly built | M248 (`valkey`, valkey#5406), M382 |
| On-call experience | When an incident's cause is a fault that hydo can make, a schedule makes it again. `hydo inspect` opens the failed run at any stop, and `hydo report --html` says what broke in plain words. Paging and runbooks are not hydo's job. | partly built | M178, M228 |

## Use cases by who asks

Each section lists the questions of one type of team. The tables give hydo's answer today. The
last line names the ideas that would answer more.

### A backend team with a database or a queue

| The question | What hydo answers today | Status |
|---|---|---|
| Does an acknowledged write survive a power cut? | `C=` cuts the whole guest's power, and `cf=` cuts it at the k-th disk flush (hvx only). History checks and the messages check judge what survived. Since M353 (the fingerprint epoch 6) the recovery boot's `$HYDO_OUTCOMES` holds the first boot's last outcomes by default, so a check knows which ids had no answer. Since M528 (the fingerprint epoch 10) the recovery boot also has the files of `/tmp/hydo` that the test names. A sign-in that a `first_` command kept is one, and a check that reads it reports no false loss. Since M555 (tentative number) the diagnosis of a service that refused a file in the recovery boot reads the file's end. Zero bytes there are named as real ext4's doing, with `data.mount: "rw,data=journal"` as the way to test past it, and the verdict stays. | built; `nats-jetstream`, `vikunja`, `yugabyte`, `saleor`, `restate`, `iggy`, `clickhouse`, `prometheus` (samples in a listed block survive; a snapshot is read back at once and after the cut), `rabbitmq` (M370). On `outline` an upload is gone after a cut a few seconds later: the local storage answers before an fsync (M417). On `scylladb` an applied lightweight transaction is missing on two of three replicas after a cut, and the cause is not found (M417). The cut keeps only states that a real disk and ext4 can leave, and an appended file's zero tail is real ext4 behaviour (`append-sync`, M554). |
| Which bugs did the past runs find, and is each one still there? | `hydo findings record` keeps the findings of a `hydo run` or a `hydo explore` in one store, the format of `hydo ci record`. A finding seen again adds a sighting, and a passing `hydo run` of one of its schedules proves it fixed. `hydo findings list`, `show` and `history` read it, and `--json` gives the results document `findings` to other tools. | built; M365 (the Redis quickstart on the Mac engine); open item 187 |
| Does one node's damage lose data or stop the cluster? | `G=` damages one file of a service's storage, and `L=` cuts one service's power. `hydo explore --storage-faults` draws both. | built; `nats-jetstream/blocks`, `redpanda`, `surrealdb`, `iggy`, `victoriametrics` (replicas on two nodes), `rabbitmq` (M370). Weaviate's shard that no longer loads after a power loss (M403) |
| Does the storage engine survive a disk that tears or misplaces a write, cannot read a sector, or stops answering? | `torn=`, `mis=`, `lse=` and `hang=` on the data disk, and `G=<svc>@<at>:bad\|rot` under a file of a service's storage. `hydo explore --block-faults` draws them. | partly built; `disk-faults` on the Mac engine and on KVM (AMD and Intel); hvx refuses them (M313; open item 160) |
| Do the guest's timeouts fire on time late in a long, busy run? | On hvx an x86_64 image built at the fingerprint epoch 5 keeps time with its TSC (`guest.exact_tick`). Its clocks follow the virtual TSC at every uptime and read in steps of 2 µs. The Mac and KVM guest kernels read one counter for the clock and the timer. | built; `clickhouse` seed 20 (M319, M323), `docs/design/guest-clock.md` |
| Does a program that measures itself for a fixed time at start run in the guest? | The Mac and KVM engines move the guest's clock only at VM exits, so such a measurement takes far longer in host time. The KVM engine writes a line to `engine.log` when the clock crawls and ends the run as a SPIN after `HYDO_KVM_CRAWL_SECS`; `hydo guide hazards` names the hazard. The Mac engine has the same watcher since M469 (tentative number), `HVM_CRAWL_SECS`. | built on KVM and the Mac; Syncthing's hashing benchmark (M452, tentative number) ends as a SPIN that names it after 745 s on KVM. On the Mac a crawling loop ended after 338 s (M469, tentative number). A shell loop that crawled filled the guest's RAM and ended as a SPIN in the kernel's memory reclaim, which the watcher's line names since M471 (tentative number). Syncthing has no setting that turns the benchmark off, so it runs on the Mac and hvx only (open item 253) |
| Does a runtime whose helper thread loops through system calls while it waits for another thread start in the guest? | A system call is no VM exit, so the Mac and KVM engines' clocks do not move while such a thread loops. Then the guest kernel gets no tick to run the other thread. Erlang's auxiliary thread does this, so RabbitMQ ended as a SPIN. Since M498 the KVM engine's system-call clock moves the clock once per 64 system calls of a stretch without an exit, and since M507 the Mac engine's does too. It is the default from the fingerprint epoch 10, and `HYDO_KVM_SYSCALL_CLOCK` or `HVM_SYSCALL_CLOCK` turns it on for older images. hvx's clock counts branches and needs none. | partly built; one RabbitMQ node and a three-node cluster on KVM, the Mac and hvx (M498 and M507, tentative numbers). RabbitMQ's streams need SYN cookies, which the kernels of the epoch 10 have (M510, open item 295). Loops without system calls have the loop clock since M514 (next row) |
| Does a runtime whose thread spins in user code, without a system call, while it waits for another thread start in the guest? | Such a thread makes no VM exit and no system call, so the Mac and KVM engines' clocks do not move and no tick comes. Since M514 an engine that ends a run as a SPIN in user code names the loop's address, and the host runs the schedule again with `loop=<address>`. The engine then counts the arrivals there with a breakpoint, and 64 arrivals in a stretch without an exit move the clock. It is the default from the fingerprint epoch 10, and `HYDO_LOOP_CLOCK=1` turns it on for older images. hvx's clock counts branches and needs none. | built (M514, M517 and M546, tentative numbers). Pulsar's boot passes on KVM, the example `rocketchat` gives its recorded findings, and `ledger-loop` gives one value per schedule on KVM (AMD and Intel) and the Mac. Since M517 one run names every loop, and the Mac chooses among more than two addresses. Since M524 a search run ends at the end of its phase. An exploration's workers keep the loops that any run found and boot again once with them, and runs of the state search and of shrinks retry the same way. Every reported schedule carries its `loop=`. An exploration of `ledger-loop` took 33 s instead of 81 s on KVM and 92 s instead of 329 s on the Mac, with the same values. Since M536 a worker's boot that finds a loop boots again with it, and a failure's run again repeats its first run. On KVM the example `rocketchat` showed it on 1 and 2 workers, and Pulsar on 1 worker. Since M546 a run ends at its first loop, and the host adds the loops one round at a time. So one host gives a schedule one `loop=` and one value every time. Pulsar on KVM gave one value per host in 55 runs on 6 runners. A slow host can name another loop (open items 298, 301 and 311). Since M557 (tentative number) the KVM engine counts at three loops of one process from the fingerprint epoch 12, where it counted at two. Kestra's Java virtual machine with 4 vCPUs and turns needed three (open item 319) |
| Why does an exploration with drawn turns not get on? | On hvx a turn `q=` much shorter than the default makes each run of a CPU-heavy test slow. Each explorer worker prints a run that takes longer than 60 s with its schedule and turn. `--run-limit SECS` ends such a run with `ERROR host time`, which names the turn and counts as not run. On KVM and the Mac the same option ends a run whose guest clock moves less than a hundredth of the host time with `ERROR host time`. Without the option, these engines end a phase after 7,200 s since M469 (tentative number). | built on hvx; `datafusion-flaky-26354` (M461, tentative number). On KVM and the Mac since M462: a workload that crawled on KVM ended after 123 s instead of more than an hour (open item 263) |
| Does a program that times its own work start in the guest? | `guest.clock_jitter: true` moves the guest's clock by a seeded amount at each read, so entropy sources that time short work pass their start-up tests. Go's FIPS mode and AWS-LC's FIPS mode have such sources. Recent AWS-LC has one outside FIPS mode too (rustls' default provider `aws-lc-rs`). `hydo build --check` finds such programs in `root.files` and in the images before the first run, and `hydo onboard --auto` and `hydo compose` set the key in a manifest that they write. When a service or a workload command stops with SIGABRT and its log names no cause, the diagnosis finds AWS-LC's jitter source in its program and names the key. `guest.work_clock: true` makes the KVM engine's clock count the guest's branches between exits. A benchmark at start (Syncthing's hashing) then finishes, on Intel hosts with a counter of the guest's branches. | `clock_jitter` built on all three engines (hvx, KVM, the Mac). `work_clock` built on KVM only. `fips-entropy`, `rustls-entropy`, Syncthing (M454, M481 and M489, tentative numbers; open items 255 and 284) |
| Does a program that reads its own I/O counters at start run in the guest? | An image built at the fingerprint epoch 7 has `/proc/<pid>/io` on every engine: the Mac and KVM guest kernels have per-process I/O accounting since then, and hvx's always had it. `guest.proc_io: false` keeps the kernels of epoch 6. | built on KVM, and on the Mac without a run; `typesense` (brpc reads `/proc/self/io` at start; M373, M376) |
| Does a listener with a backlog of 0 get its connections in the guest? | A RabbitMQ stream replica listens so, and gets a connection only through SYN cookies. hvx's guest kernel has them. The Mac and KVM kernels have them for an image of the fingerprint epoch 10, which hydo builds since M522; a release ships the kernels after 0.14.0. | partly built; three RabbitMQ nodes with a stream, and the `rabbitmq` example, on KVM and the Mac at the epoch 10 (M510) |
| Does a program that reserves memory far up in its address space run in the guest? | TCMalloc, MongoDB 8.0's allocator, reserves memory at addresses up to 2^47. x86_64 guests give a program 47 bits. The Mac kernels give it 48 bits for an image of the fingerprint epoch 10, which hydo builds since M522, and 39 bits before. The diagnosis names the cause when such a program aborts. | partly built; `mongo:8.0` on hvx and KVM at the epoch 9, and on the Mac at the epoch 10 (M519, tentative number) |
| Does a backward clock step break a lease or a timeout? | `T=` steps the guest's wall clock. `hydo rules scan --kind clock` proposes the steps. | built; `valkey`, `temporal`, `dragonfly`, `river`, `restate`, `iggy` (a topic's message expiry), `victoriametrics` (a step back deletes a month, holds new samples in memory, and leaves one copy), `prometheus` (scrape times freeze after a step back: prometheus#8312), `typesense` (M366). Also `rabbitmq` (M370), and `weaviate` (an acknowledged re-insert removed later by the time-based resolution, and replication held back for the step; M403). A forward step too: `consul` (a server killed after a step of more than 7 days never starts again; M408) |
| Was the write lost by a bug, or by the power loss that the run made? | With `guest.faults_file: true` every check and command reads `$HYDO_FAULTS`: each fault of the run so far with its kind, target, step, and the guest's clocks before and after it. A check then judges a result by what was done to the system, without marks of its own. | built (M415); `prometheus` (a power loss of the server alone excuses only its unsynced samples). The Valkey, Iggy, Temporal and Dragonfly clients still write their own clock marks (open item 216) |
| Does a lease hold when one node's clock runs ahead of the others? | `clock: own` gives a service a wall clock of its own, and `T=<svc>@<at>:<change>` steps it or makes it drift, while the other services keep the guest's clock. `hydo explore --service-clocks` draws such steps and drifts, and the clock audit proposes them (M375). It ran on TiKV, Typesense, and Prometheus on hvx, and on KVM with `guest.kernel: containers` (M379). On CockroachDB one node's clock 1 s off stopped all three nodes, and 300 ms broke nothing (M377). On Weaviate one node's clock 20 ms ahead of another's removed an acknowledged re-insert of a deleted object (M403's follow-up). | partly built; `service-clocks` and the `skew/` folders of the TiKV, Typesense, Prometheus, CockroachDB and Weaviate examples on hvx, `service-clocks` and Prometheus's `skew/` on KVM (M372, M375, M377, M379; open items 190 and 197) |
| Is an event that a server buffers in memory written when its database restarts? | The client gives each event a key of its own and reads each key's count back through the product's own API. Kills, graceful stops and pauses of the database, and pauses of the server, test the flush. `guest.faults_file` exempts what a crash of the server loses by design. | built; `plausible` (M426, tentative number), finding 1. The server answers 202 and loses the events of a flush to ClickHouse that fails. A restart or a stall of ClickHouse makes it fail, and so does a pause of the server. |
| Does a user's last acknowledged action stand when the server finishes an earlier action in a background job? | The client records each user's acknowledged writes in order, including a write that undoes the one before it at once, and reads each user's state back at the end. A pause or a restart of the job runner makes the jobs late. | built; `mastodon` (M430, tentative number), finding 1. An unfavourite answers at once and leaves the delete to a Sidekiq job; a favourite given right after finds the old row, and the late job deletes it. It shows without any fault. |
| Do counters that the server keeps beside the rows stay equal to the rows when several clients write at once? | One command sends several writes of one item in parallel, as a popular post gets them. A check compares each counter with the rows that the API lists. No fault is needed. | built; `mastodon` (M430, tentative number), finding 2. `favourites_count` is read in Ruby and written back, so concurrent favourites lose increments. |
| Does a file that an upload API acknowledged keep its bytes after a power cut? | The client keeps each upload's checksum on the data disk and reads each file back after the recovery boot. A kill at the same moment is the contrast. | built; `strapi` (M430, tentative number), finding 1, and `paperless` (M423, tentative number). The file is written without an `fsync`, its database row is synced, and the file reads back empty. `nextcloud` (M446, tentative number), finding 1: a WebDAV upload that Nextcloud answered `201` is an empty file after a power cut 200 ms later. Nextcloud then lists and serves it with 0 bytes. |
| Does a `unique` attribute stay unique when a client sends a slow create again? | The create is sent again with the same value after a timeout; a final check counts the entries of each value. A loss of the database's answers makes the first request slow. | built; `strapi` (M430, tentative number), finding 2. The check of uniqueness is a read before the insert, without a lock or an index, so both requests commit. |
| Does a send that the API refused stay out of the room, and does a resend with the same id answer with the stored message? | The client gives each message its own `_id` and sends it again while the answer is not certain. A check compares each room's counters with its messages, and another reports each stored message whose resend was refused. A kill of the database or a loss of its answers lands between the insert and the updates after it. | built; `rocketchat` (M433, tentative number), finding 1. The API answers 400 after the insert, the message stays uncounted, and the resend fails on the missing return value. |
| Does a member's unread count stay right when a message arrives while the member marks the room read? | One command sends into a direct room while the other member marks the room read 0 to 40 ms later. A check counts each member's messages after the last read. No fault is needed. | built; `rocketchat` (M433, tentative number), finding 2. The increment after the insert does not test the last read, so a read between them is undone. |
| Does the API stay usable after the server's clock steps back? | `T=<round>:-<seconds>` steps the guest's clock back while users write; the commands log each `HTTP 429`, and an `eventually` check sends one message after the heal. A step forward is the contrast. | built; `zulip` (M433, tentative number), finding 1. The rate limiter keeps each user's next allowed time in Redis's clock, so every recently active user is refused for the step's length. |
| Does work that the server queues after a commit reach its consumer when the database stalls? | A mention of an outgoing webhook bot is sent while the database is paused; the webhook receiver keeps each call, and an `eventually` check matches calls to acknowledged mentions. | built; `zulip` (M433, tentative number), finding 2. The worker's 30 s timeout writes the event to an error file, and nothing sends it later. |
| Does an item that a SQLite-backed server acknowledged survive a power cut? | The client keeps each write's outcome in a synced journal on the data disk and reads every item back after the recovery boot. The same schedule with `PRAGMA synchronous = FULL` (a setting or one mounted file) and a kill at the same round are the contrasts. | built; `vaultwarden` and `uptime-kuma` (M436, tentative number), and `trilium` and `navidrome` (M444, tentative number), finding 1 of each. All four run SQLite in WAL mode with `synchronous = NORMAL`, so the commits of the last seconds before the cut roll back, although each was answered. Trilium gets that level from better-sqlite3's build, and Navidrome from the Go driver `mattn/go-sqlite3`. `gotify` and `grafana` (M444) keep the rollback journal and lost nothing. |
| Does a resolved support conversation open again when its customer writes? | One command resolves a conversation through the agent API and then sends the contact's message through the inbox's client API. A final check finds each conversation whose message after an acknowledged resolve is stored and reads its status. `hydo explore --reactive-at` kills the server 0 to 120 ms after the message leaves. | built; `chatwoot` (M436, tentative number), finding 1. The reopen is a callback after the message's commit, so a kill 16 to 32 ms after the message leaves it stored in a resolved conversation; a graceful stop passes. |
| Does a write that the API answered with a client error (4xx) stay out of the database? | A one-way loss of the database's answers to the server (`O=db-server@<rounds>:resp:loss,<p>%`) makes the server time out while the statement runs; the read-back judges each refused write's effect. The same workload without the loss is the contrast. | built; `twenty` (M436, tentative number), finding 1. Twenty answers a database read timeout with 400, and the rename or delete had committed. |
| How far does `hydo onboard --auto` get on a famous app's own Compose file? | `--auto` in a copy of the release tag, timed step by step; each stop gets the smallest fix that the project's guide names, and the run goes on. | built; M436 (tentative number). Vaultwarden, Uptime Kuma, Chatwoot and Twenty all stopped at step 4 or before it (open item 239). M437 (tentative number): three of the four reach their exploration. Vaultwarden's finds its power-cut loss in 6 of 20 schedules, 3 minutes from the start. Uptime Kuma stops at step 1 (open item 240). In M438 (tentative number) Firefly III and ntfy reached the exploration after fixes by hand. Listmonk stopped at step 4, and Windmill at step 3 (open item 248). In M444 (tentative number) Gotify, Trilium, Navidrome and Grafana stopped at step 4 after 1 to 6 minutes (open item 243). In M445 (tentative number) four apps of campaigns L and M reach their exploration through their own APIs: ntfy, Listmonk, Mealie, and Linkding. ntfy's documented loss at a restart is known in 18 of 20 schedules. Actual Budget, Firefly III, Windmill and Karakeep still stop before it (open item 245). In M448 (tentative number) Metabase, Baserow and Appsmith stopped at step 4 after 6 to 14 minutes. Payload stopped at step 1 (open item 249). Since M452 (tentative number) `--auto` sizes guest RAM from its run without faults. The kills of Twenty's server failed because the guest ran out of memory at the import's guess (open item 253). In M477 (tentative number) Umami, Docmost and PhotoPrism stopped at step 4 after 2.5 to 5 minutes. Their image builds took 40 to 140 s for roots of 1.6 to 3.7 GiB. Umami's stop was a fault of hydo: a Compose healthcheck of a non-root image never passes at the fingerprint epoch 8 (open item 277). In M479 (tentative number) the run without faults passed without a hand edit on Umami (104 s), Docmost (216 s), Gotify (43 s), Metabase (590 s), and PhotoPrism (178 s). The fixes are general: test secrets for placeholders, and a container's writable root after system writes or an exit without a named cause. More RAM comes after an out-of-memory error, and the Compose file's administrator signs in. The plan reads Swagger 2.0, Next.js, and NestJS routes (open item 279). In M493 (tentative number) the plan makes an app's first user through a setup or sign-up request, or signs in as the README's default account. Docmost's and Umami's own APIs are steps of their first runs (Umami 106 s, Docmost 402 s; open item 288). In M495 (tentative number) a service that is not root owns its empty data folders, and create bodies leave out the fields that the server sets. Vikunja's first run passed after 23 s with no hand edit, writing labels through its own API. In M496 (tentative number) the plan reads a setup token from another request and writes the app's main item. A service that switches users in its entrypoint owns its data folders. Metabase's first run passed after 489 s writing dashboards, and Docmost's after 457 s writing pages. In M499 (tentative number) 12 apps that hydo had never onboarded ran on GitHub's KVM runners: the run without faults passed on 7, against 1 before. The fixes fill in what the guides have a person write, take a local build again, fit the disk again, and raise `guest.cpu` after a SIGILL. Only Audiobookshelf's plan writes through its own API (open item 293). In M501 (tentative number) the plan makes an item under another item's path after its parents. Vikunja's first run writes tasks in a project, and its `--auto` with 10 seeds took 78 s on KVM. A setup token comes from the code's `GET` routes without a description. In M503 (tentative number) the plan signs in through a sign-up that answers a token, a commented first administrator, and a step with a pending token. The run without faults passed on 9 of those 12 apps, and Planka's and Ghostfolio's plans write through their own APIs too. 12 more new apps stayed at 4 passes and no own-API write (open item 293). In M505 (tentative number) the fixes of those 12 apps' general causes raised them to 7 passes, with KitchenOwl's plan writing through its own API. A third set of 12 apps that hydo had never seen stayed at 2 passes and no own-API write (open item 294). M523 (tentative number): the plan's API goes to the service that serves it, not to a one-shot job (Flagsmith, Formbricks, Wekan). A `200` answer that refuses in its body fails the write. A redirect to an install page names the install step. M540 (tentative number): a sweep of the 36 apps found 19 passes. A resource that the app refuses now goes out of the plan, and a plan without a resource runs without a workload. So 7 more apps pass their first run, without a test of their writes (open item 309). M543 (tentative number): a Compose variable that a service needs gets one test value in every use, and from the epoch 10 a writable folder starts with the image's files. DocuSeal and Flagsmith pass their first run (open item 309). M545 (tentative number): every folder of `--auto` checks that each service's port answers after the faults, so Hi Events's first run with a dead web server no longer passes. The import keeps a documented `base64:` before Laravel's key, and hydo-drive judges a read that ends early (open item 312). M550 (tentative number): the plan signs in through a token operation that takes basic authentication. It finds a default account in a code block, a setup wizard of a Rust server, and an API key from a bound key file. Shiori's first run passed with 18 tags written through its own API, where it wrote nothing before. SFTPGo, SilverBullet and Etherpad got past their sign-in problem and stop at the next cause (open item 313). M551 (tentative number): a write that the README or the docs show as a `curl` command or an HTTP request is the plan's write when nothing else gives one. Dufs's first run then writes through its own API. A run that passed while no write went through the app's own API says so in its last line (open item 314). M547 (tentative number): from the epoch 11 hvx has overlayfs for such a folder too, so Joplin Server's home is writable on all three engines. M553 (tentative number) made the epoch 11 the default. M552 (tentative number): the authentication that the Compose environment sets comes first (`*_AUTH_MODE`, a `BASIC` pair, the app's token). A sign-in that the app says is off gives way to the other one. A create's answer without an id gives its key. Dagu passes with a resource (open item 315) |
| Can the workload come from a recorded session of the app instead of a hand-written client? | `hydo onboard --from-har FILE` or `--from-postman FILE` turns the session into hydo-drive's plan. A HAR file comes from a browser, or from Playwright's `recordHar` in a team's end-to-end tests. The session's sign-in is made again. The ids that one answer gave the next request become `setup` and `keep` lines. Each write route that a later read shows becomes a resource with the item's own value. A check makes the pages read without a sign-in answer `2xx` again after the faults. | built; M573 (tentative number). Of five onboarded web apps, Gotify, Mealie, and ntfy ran with no hand edit. Gotify found its known loss of users and apps after a power cut in 6 of 20 seeds, and ntfy a candidate loss of its last message. Navidrome and Trilium need plan lines that hydo-drive cannot say yet; their hand variants found their known losses (open items 327 and 328) |
| How long does `hydo onboard --auto` take to its first answer? | Its steps print their seconds. Since M453 its run without faults runs on the first exploration's first worker (`hydo explore --first-run`), so the guest boots and provisions once for both. On the Chatwoot example its steps 4 and 5 took about 100 s less, the boot of the exploration's worker. Since M463 a failed run's diagnosis reads the kept logs instead of booting the guest again. The build check names the folder that the Rails server makes, so Chatwoot's `--auto` has no failed try (975 and 771 seconds instead of 1,131 and 1,045 seconds). Since M472 the KVM engine's looks for exit-free loops no longer write-protect guest RAM, and its dumps write runs of pages. Twenty's run without faults on KVM took 285 s to 392 s instead of 714 s to 1,242 s, and Vaultwarden's `--auto` about 97 s instead of 117 s. The import no longer puts `chpst -u` before a readiness check that epoch 8 runs as the service's user, so Twenty's server gets ready. An exit budget used up at the import's guess of guest RAM raises the RAM, as a SPIN does. Twenty's `--auto` then reached its exploration on KVM, in 2,319 s and 2,467 s with 2 seeds. Since M555 the run without faults has 900 s of host time per phase. When its services repeat one error and nothing names memory, `--auto` stops with that line. Before, it raised guest RAM and ran again. | built; M453, M463, M472, M555 (tentative numbers); the Chatwoot example's steps 4 and 5 on hvx (open item 254); Twenty and Vaultwarden on KVM (open item 272) |
| How far does a coding agent with the onboarding skill get on an app it has never seen? | Claude Code runs in headless mode, with the release's plugin as its only skill and hydo on the Mac engine. It gets a fresh clone of the release tag and two goals: a run without faults that passes, and writes through the app's own API. A wrapper logs every hydo call and its wait for the VM lock. Since M509 `hydo guide TOPIC --outline` and `hydo guide TOPIC <heading words>` print one section of a long topic, and failed setup and provisioning commands are quoted from their own output. | partly built; M509 (tentative number): 14 sessions ended by themselves. Each passed with own-API writes after 70 s to 533 s of active time, and `--auto` passed on 5 of these apps. The disk stopped 6 apps and left 16 unrun (open item 300) |
| How long does an image build take, and where does it spend the time? | `HYDO_BUILD_TIMES=1 hydo build` prints each step's seconds. Since M450 the disk is assembled and hashed in one pass, and the trees' sizes counted from the layers are kept for the next build or `--check`. The Chatwoot example's image took 172.6 s instead of 253.8 s, with the same bytes. Since M453 an x86_64 build keeps the unpacked layers in its folder and links them in the next build. It also makes the file systems in their partitions of the disk. The Chatwoot example's image then took 164.7 s and 173.7 s instead of 257.6 s to 311.0 s, with the same bytes. Since M456 `mke2fs` and `debugfs` run without waiting for the disk. The layers are decompressed in parallel threads, and the long hashes use the CPU's faster code. Four builds of the Chatwoot image took 38.8 s to 127.4 s instead of 112.2 s to 160.8 s, with the same bytes. Since M473 the Mac's arm64 build prints its steps too, and makes the disk and unpacks the images while it compresses. Two builds of the voting example took 193 s instead of 233 s, with the same bytes. From the fingerprint epoch 9 the initramfs is compressed on every thread, and the two builds took 30 s. Since M475 the Mac writes the empty data file systems and volumes itself, with the bytes of the helper VM's `mke2fs`, and boots no helper VM for them. | built; M450 (tentative number); the Chatwoot and Uptime Kuma examples on hvx (open item 251). M453 (tentative number): the Chatwoot example and five recorded images on hvx (open item 254). M456 (tentative number): the Chatwoot example on hvx (open item 257). M473 (tentative number): eight recorded Mac images, and a test build at the epoch 9. M475 (tentative number): 312 sizes against the helper VM, all 21 recorded Mac images |
| Where does the host time of a many-service run go on hvx and KVM? | Each output line stamped with its seconds, a logging `debugfs` first on `PATH`, `strace`, and the engine's `HVX_EXPLORE_PHASES=1`. Since M490 `hydo` reads an x86_64 image's `/etc/hydo` with two `debugfs` starts per process instead of one per file; each start calls `fsync` on the whole image. A run of a 16-service example on hvx took 29.6 s to 33.3 s instead of 32.9 s to 55.0 s, with the same fingerprint. On a KVM runner a start costs 3 ms, so a run gains about 0.17 s. | built; M490 (tentative number): `hydo/onboard/examples/many-services` on hvx and on GitHub's KVM runners. The fingerprints' RAM hashes, the snapshots and a cold first read are left (open item 278) |
| Where does the host time of a many-service run go on the Mac? | `sample` of the `hydo` process and of the engine, and the exit counts in a run's `control.boot.jsonl`. Since M486 `hydo` reads an arm64 image's own files in one pass per process instead of decompressing the whole initramfs for each file. A run of a 16-service example took 57.3 s and 40.8 s instead of 101.8 s and 105.8 s, with the same fingerprint. An exploration of three seeds gave its report after 581 s instead of 703 s. | built; M486 (tentative number): `hydo/onboard/examples-mac/many-services` on the Mac. The snapshots, the dump of guest RAM, MySQL's first start and the serial starts are left (open item 282) |
| How long does a boot take on hvx, and where does it spend the time? | `HVX_EXPLORE_PHASES=1` makes the engine print each boot's parts (`PHASES <tag> boot`) and a line at each stop with lines (`BOOTSTOP`). Since M467 the hvx engine goes on without the host at the stops where the host would only go on (`QUIET`). A boot copies and scans on up to four threads. The Vaultwarden example's boot took 5.5 s instead of 8.2 s; Chatwoot's is the guest's own work. Since M468 the KVM engine and the Mac engine skip such stops too. They make about 410 stops in a boot and run of the Redis example. So they gain 0.01 s and 0.002 s per run. | built; M467 (tentative number). M468 (tentative number): KVM on GitHub's runners and the Mac engine. M470 (tentative number) removes the kernel's waits for the CMOS clock and hashes RAM by its tree from the fingerprint epoch 9. M476 (tentative number) lands most ticks at the guest's exits from that epoch, without single steps, and prints the landing counters in `PHASES`. That epoch needs the main module's reload (open item 270) |
| Does a store that a server makes at the first write of a new object survive a crash in its first milliseconds? | The client writes an event just before the first write into a new object. `hydo explore --reactive-at <event>` kills the server 0 to 60 ms later, and `A=<event>+<ms>:cut` cuts the power. A final check uses every object. | built; `actual` (M442, tentative number), finding 1. Actual Budget's sync server creates a budget's message store file, then its two tables in two commits, and makes the tables only when the file is missing. A kill at 3 ms or a power cut at 1 to 4 ms leaves the budget unable to sync from any device. |
| Does a search index follow every change of a record, also a change made while the record's index job runs? | The client saves records and edits them 0.2 to 1 s later. An `eventually` check searches each record by a word of its current text and of its older text. It prints what the index holds. The same run with 5 s before each edit is the contrast. | built; `karakeep` (M442, tentative number), finding 1. Every index job of a bookmark has one idempotency key. The queue drops the edit's job while the save's job runs, so the index keeps the old text without any fault. |
| Does a search index catch up after its search engine was down for a few seconds? | `K=<search engine>@<round>+<rounds>` while records are saved and edited, with the same `eventually` search check. The run without the kill is the contrast. `hydo inspect logs` reads the worker's whole log. | built; `karakeep` (M442, tentative number), finding 2. The queue retries an index job 5 times without a pause and keeps no failed job. So the changes made during a 1 s kill of Meilisearch and its start never reach the index. |
| Do two saves of the same new page at the same moment make one record? | One command sends two creates of one new URL at the same moment. Two devices do it, or a client that sends a save again after a timeout. A final check counts the records of each URL. Pauses of the server in the process strategy queue such saves too. | built; `linkding` (M442, tentative number), finding 1. Linkding looks the URL up and inserts in two statements without a lock or a unique constraint, so 13 of 19 pairs made two bookmarks. |
| Do two additions of the same item to a shopping list at once both count? | One command sends two additions of one unit of a shared item at the same moment. A final check asks that the item is one row. Its quantity must count every acknowledged addition. | built; `mealie` (M442, tentative number): 76 paired additions all counted, and 20 schedules of the process strategy held. |
| Does an interrupted write of a double-entry ledger leave half of a transaction? | A final check reads the ledger's rows. Every journal that is not deleted has two legs that sum to zero, and the workload's two accounts keep the money that they opened with. `hydo explore --reactive-at` kills the web server 0 to 300 ms after a create, a change of an amount, or a delete leaves the client. | built; `firefly-iii` (M438, tentative number), finding 1. A kill 60 to 70 ms after a delete leaves the journal and its group without legs, because Firefly III runs no write in a database transaction. The API shows the transfer as deleted, and the balances are right. |
| Does a push server's subscriber get every message that the server acknowledged? | Each command opens a topic's stream, publishes two to five messages one after the other, and opens the stream again with `since=<the last id>` when it breaks. A final check finds a stream that delivered a later message without an earlier acknowledged one; the read-back polls the cache. | built; `ntfy` (M438, tentative number): 220 schedules of kills, pauses, network faults, power cuts and clock steps, and no stream skipped a message. |
| Does a newsletter's count of sent emails match what its SMTP server took? | The example's own SMTP server keeps one line for each email. Under faults of the app and of that server, a final check compares each finished campaign's `sent` with the emails that the server took. | built; `listmonk` (M438, tentative number). The SMTP server's faults made campaigns finish with fewer emails, and their `sent` said so. Kills of the app after a campaign started passed; issue #3022 reports the skip of a fetched batch in 6.2.0. |
| Does a save that names the version it read get refused when another save came first? | Several commands read one shared object, add one to a counter in it, and save it with the version they read. A final check compares the counter with the acknowledged saves and finds two acknowledged saves that started from the same version. The same workload with one command at a time is the contrast. | built; `grafana` (M444, tentative number), finding 1. Grafana 13.4.0 checks the version and then updates without a precondition, so two overlapping saves of a dashboard both get `200` and one change is lost, without any fault. |
| Does a revoked token, or the token of a deleted or deactivated user, stop working at once? Does a live token keep working until it expires? | The client probes each token and judges the answer by the token's state when the probe starts; a final check probes every token once more. A short token lifetime puts the expiry inside the run. | built; `authentik` (M426, tentative number): every probe answered as the token's state says, under kills, pauses, power cuts and clock steps past the tokens' expiry |
| Does a count or a rollup over linked rows stay right when two rows are linked to one row at once? | Two clients at once each create a row linked to one shared row. A final check compares the shared row's count field with the rows that its link field lists. The same workload with the two creates one after the other, one command at a time, is the contrast. | built; `baserow` (M448, tentative number), finding 1. Baserow 3.0.1 stores the count and updates it in the create's transaction from that transaction's snapshot. So one of two links at once is not counted, without any fault. |
| Does an endpoint that returns the existing object or makes one hand out one object when two requests come at once? | Two clients at once ask for the public link of one dashboard. A final check finds the answers for one dashboard that name different links, and opens every acknowledged link. | built; `metabase` (M448, tentative number), finding 1. Metabase 0.66.1 reads the stored link and writes a new one with no condition, so both requests get `200` with different links, and all but the last answer `404`. |
| Does a uniqueness check refuse the second of two creates of one name at once? | Two clients at once create a query with one new name on one page. A final check lists the page's queries and finds a name held twice, and a name whose two creates were both acknowledged. | built; `appsmith` (M448, tentative number), finding 1. Appsmith 2.8.2 checks the name with a read and then saves, so both creates succeed. `umami` (M477, tentative number), finding 1. Umami 3.5.1 checks a caller's id with reads of every table and then inserts, so a website and a link get one id. |
| Do two updates of different fields of one record both stay when they run at once? | Two clients at once each send a `PATCH` that names one field of a new note; the command reads the note after both answers, and a final check reads it again. | built; `payload` (M448, tentative number), finding 1. Payload 3.97.0 merges each request with the stored document and writes the whole document, so one change is lost. Two logins of one user at once lose a session the same way (issue #18132). `photoprism` (M477, tentative number), finding 1. PhotoPrism reads an album before its lock and saves every column, so one of two edits of one album is lost. |
| Does a revoked token, or the token of a deleted or deactivated user, stop working at once? Does a live token keep working until it expires? | The client probes each token and judges the answer by the token's state when the probe starts; a final check probes every token once more. A short token lifetime puts the expiry inside the run. | built; `authentik` (M426, tentative number): every probe answered as the token's state says, under kills, pauses, power cuts and clock steps past the tokens' expiry |
| Is every page view that an analytics server acknowledged counted once? | Each command sends page views with paths of its own, one after the other, and logs each answer. A final check lists the site's events and finds an acknowledged path missing, a path counted twice, and a refused path counted. | built; `umami` (M477, tentative number). Umami 3.5.1 counted every acknowledged page view once without faults; EXPLORATION_UMAMI |
| Does an append to a shared document through the API stay when two clients append at once? | Two clients at once append a paragraph of their own to one page, and two commands in a row meet on one page. A final check reads the page as Markdown and finds an acknowledged paragraph missing or a paragraph held twice. | built; `docmost` (M477, tentative number). Docmost 0.98.1 kept every acknowledged append once, without faults and under the faults of the process strategy. |
| Does an acknowledged job run, and run once? | A `type: messages` check declares the claims. Kills of the process that holds the work test them. A durable execution's journaled steps append to an effects file, and a rule finds a step that runs again. Since M360 `no-loss` with a `lease` counts a received message that no acknowledgement accepted and that never came back as lost. | built; `hatchet`, `river`, `redpanda`, `restate`, `iggy`; `nsq`, from the NSQ trial (M359, M360, M362: a kill of `nsqd` in a new topic's first seconds loses its messages); `rabbitmq` (M370). Also `n8n` (M408): a restart of its PostgreSQL leaves acknowledged webhook executions running for good. Also `kafka` (M414): three KRaft nodes held every acknowledged record, transaction, and offset commit. A power cut of all three loses them, as Kafka's default flush settings say. Also `paperless` (M423, tentative number): a document that the API accepted is lost when the Celery worker stops during its consumption, because Celery acknowledged the task when it started it. Also `plane` (M425, tentative number): during a RabbitMQ outage a create answers 500 but saves its work item, and the task that writes its activity is never sent. |
| Does a crash between two commits of one operation run it twice? | `A=<event>+<ms>:kill-now-<svc>` kills the service at the moment the client writes an event, or a number of milliseconds later, before any thread of the service runs on. `A=<event>#<k>...` acts at the k-th record of the event. `hydo explore --reactive-at <event>` tries every delay from 0 to 50 ms, each with `kill-now-<svc>`, `kill-<svc>` and a power cut. It runs one schedule per seed. `hydo explore --reactive fault --kill-now` draws such kills at random. It draws them also on a project with one service. | built; `meilisearch` finding 1 on the Mac engine and hvx (M305). Found blind on the Mac engine (M309), and by the aimed grid at schedule 29 of 153 (M345; open items 154 and 173) |
| Does a node start again after a power loss that follows a failover? | The client fails over as Sentinel does and writes once more to the old master. So the old master and its replicas rejoin by a full synchronization. `hydo explore --reactive-at <the failover's event> --react-actions cut` cuts the power seconds later. A `WAIT` check after the heal tells a replica that holds the data from one that acknowledged it. | built; `kvrocks` findings 1 and 2 on the Mac engine (M351; open item 179) |
| Is a retried write stored once, and on every replica? | The client retries each write with the same data on any replica and records every try. A messages check with one group per replica (`fan_out: every-group`) and one delivery per stored copy judges loss, duplicates and replication; `type: messages` needs no queue. | built; `clickhouse` (M311); `immich` (M423, tentative number): an upload sent again with the same bytes after an uncertain answer gives one asset, and the read-back fails two assets with one photo's bytes. Also `plane` (M425, tentative number): a create sent again with the same `external_id` while the first one still runs makes a second work item. Its check `final_unique` also judges the creates whose answer was not certain |
| Does a worker that stops past the failure detector's timeout, and comes back as itself, stay marked dead? | `P=<svc>@<step>+<n>` pauses a service, which keeps its identity. `hydo explore --new-faults` draws such pauses, and from the fingerprint epoch 10 `hydo explore` draws them by default (M530). `hydo guide strategies` says to outlast the failure detector's timeout and to run production's replica counts and features. | built; a user's onboarding of a distributed query engine, where a pause of one worker for 8 s left queries running forever (M330). Ballista 56.0.0 held such a pause with an executor timeout of 20 s (`ballista`, M458). |
| Does an acknowledged write end as acknowledged, or fail or vanish later by itself? | The claim `acked_outcome` of a `type: messages` check. The check's `final:` reads back each acknowledged send's final state and the system's error. Where it can, it also reads whether the effect is there. A failure with an error that the project names as the client's keeps the claim. A send with an unknown outcome may end in any state. The reference is the section "Read back the final states" of `hydo guide messages`. | built; `meilisearch` on the Mac engine (M346; open item 174), and `garage`'s writes of an object store, each judged by whether the key holds its value (M349; open item 177). The `kvrocks` example judges writes of strings, hashes, lists, sets, sorted sets, transactions and scripts (M351; open item 179). The `nsq` example judges each message by whether a consumer finished it with `FIN` (M362; open item 184). The `scylladb` example judges writes at QUORUM and ALL, logged batches, and lightweight transactions by the order of their applied ids. The `outline` example judges a wiki's documents and uploads through its API (M417; open item 218). Also `mattermost` (M414): a post answered 201 whose separate counter update failed after the commit is never counted as unread. From the fingerprint epoch 11 (M550, tentative number) an acknowledged write whose read-back got no answer keeps the run from passing, also when others were read back. The epoch 11 is the default since M553. Before, Papra's power cuts of seeds 35 and 37 passed with 5 and 4 such documents (open item 313). |
| Does a request sent again with its id, after a timeout or twice at once, take effect at most once? | The claim `effects: at-most-one` of a `type: messages` check. The check's `final:` counts each id's records in `f=<count>` of a status record, and an id with two or more breaks the claim, whatever answers its sends got. The reference is the section "At most one effect per request" of `hydo guide checks`. | built (M431, tentative number); history tests only. Plane's example still judges it with its own `final_unique` check (open item 233). Since M555 (tentative number) a run with nothing acknowledged and nothing read back holds vacuously instead of ending in an ERROR (Dagu's seed 23 on KVM). |
| Does a listing or a scan show what a read of each key shows, after a replica comes back? | A `final_` check lists the keys, then reads each one, and names every key that differs. A kill, a pause or a power loss of one node, while the workload deletes, makes a stale replica. | built; `garage` finding 2 on the Mac engine, a listing of deleted keys and of aborted uploads (M349; open item 177) |
| Does a node that replays its log after a restart end with the leader's data? | An `eventually_` check compares every node's documents with the leader's after the heal. A kill of one follower makes it replay its log at the next start. The workload runs operations that the system splits into steps, such as a delete by a filter in batches, and writes the same documents after them. | built; `typesense` finding 1 on hvx, a follower without acknowledged documents after a restart (M366; open item 188) |
| Does a replica follow its primary again after the primary restarts? | A kill of one primary of a sharded cluster, and an `eventually_` check that compares each primary with its replica, shard by shard, after the heal. The check also names keys of a slot that moved away and stayed on a node. | built; `garnet` finding 1 on hvx, a replica that never replicates again after its primary's restart and reports its link up; replayed with hydo 0.7.0 (M371; open item 192) |
| Does a sharded cluster serve every slot after the control plane's steps? | The client plays the control plane: `serial_driver_` commands move slots and fail shards over, and the composition puts them next to each other. An `eventually_` check asks every node for every slot's owner and requires one owner that is a primary. | built; `garnet` finding 2 on KVM and hvx, a failover right after a migration that leaves the slot without an owner. Gossip never repairs it, and hydo 0.7.0 replayed it (M371; open item 192) |
| Does every accepted operation end, and does a completed result stay readable? | An `eventually_` check for each type of outcome that the client records as unknown, with `within=` longer than the system's own timeout. A second check reads each completed result after the heal (`hydo guide strategies`, "How each unknown outcome ends"). | built; the same onboarding, where the two checks found both bugs (M330) |
| Does a change of the workload or of the client program need a full build of the image? | No, with `client.partition: true`. The test client's files are on a partition of their own, and a build whose other inputs did not change writes only that partition. The image is byte for byte a full build's. A finding of an older client is replayed by building that client again, in seconds (M422, `hydo guide workflow`). Since M552 a client file may take the path of a busybox command, such as `/bin/svc`. Since M556 (tentative number) the client partition counts the file system's journal and inodes: a static client of 12 MiB builds. The new size is the default from the fingerprint epoch 12. | built; M409 (tentative number), M422 (tentative number), M552 (tentative number), M556 (tentative number), open item 210 |
| Which checks and faults should a new project start with? | The section "The first hour of exploring" of `hydo guide workflow` gives the order that found most of 105 bugs in 47 onboardings. It starts with production's shape and the default checks before the first run. Then come 20 seeds of the process strategy without shrinks, the operator's actions, aimed reactions, and the audits as reading aids. `hydo guide strategies` ranks the techniques and the checks by their yield, with each one's evidence, its cost, and its false findings. Since M402 `hydo onboard --auto` runs the first of these steps by itself: the default checks over a generated client, a run without faults, and 20 seeds of the process strategy. Since M427 its client also drives SQL databases (through `hydo sql-gen`), NATS JetStream, S3, Kafka, and five web apps with their sign-in. On Directus, n8n, Mattermost and Kafka it reached a clean run 3 to 5 minutes after the start, but no finding of the hand-written clients (open item 229). Since M429 the plan also reads lists, changes a parent while children are written, follows jobs to their end, and reports a loss that the system documents as known. Then n8n's and Mattermost's findings came in 10 and 7 minutes, Kafka's power-cut losses were known, and Directus's stale lists were not reached (open item 231). Since M432 the route scan reads Ruby on Rails, and `--auto` drives Mastodon and Strapi through their own APIs. Strapi's acknowledged uploads that a power cut empties came in 7 of 20 schedules, 10 minutes after the start. Mastodon's run found a thread whose `replies_count` lost replies in 1 of 20 schedules after 102 minutes. That is the counter code of the example's lost favourite counts; the favourite findings were not reached (open item 234). Since M434 `hydo-drive` signs in into named headers and `--auto` drives `Rocket.Chat`. On the example's services its plan found a stored message that the room never counted in 2 of 20 schedules within 10 minutes. From the Compose files alone the run without faults stopped, because the import starts `Rocket.Chat` before MongoDB (open item 236). Since M435 the import starts MongoDB first. With a bind mount of the changed air-gapped file, `--auto` on the Compose files found the uncounted message in 1 of 20 schedules, 41 minutes from the start. Since M443 `--auto` raises `guest.ram_mib` on the Mac when the root does not fit, and the import starts s6-overlay's `/init` as process 1. On Karakeep's own Compose file `--auto` then booted every service without a hand edit. Since M442 (tentative number) `--auto` ran on the Mac engine, on the four SQLite apps of campaign M. Each stopped at step 4. First the root did not fit the guest's RAM. Then each stopped at a route under a prefix that the scan does not read, or at s6-overlay (open item 244). | built; M293, M330, M380, M386, M402, M427, M429, M432, M434, M435, M442, M443 |
| Which code of the program have the runs reached so far, and what did only the faults reach? | `all_functions: true` in a `contracts:` entry, and `hydo explore --live` or `hydo report --live`. They serve a page with a map of the program's code by module, by file, and by function. Its color says whether a run reached each function before its first fault, only under faults, or never. It shows the runs in seed order and the curve of functions reached, and names the run that first reached a function with its `hydo run` command. `--showcase` serves a page for people new to hydo. It has the map and the tree of first calls from each entry point (each route that `hydo rules scan --kind writes` lists, `main`, the background work). It also has the runs with their faults, and each bug in one sentence with its replay command. | partly built; the Mac engine, on Blnk and the Rust ledger of `contracts-ledger` (M394, M397; open item 201) |
| Can an exploration leave out a fault kind or a known bug, without a copy of the manifest? | `hydo explore --without <kind>` draws no fault of the kinds it names, and the shrinker never adds one. `--known-findings hydo/known-findings.yaml` counts the failures of the keys it names as known and neither re-runs nor shrinks them. An item of `faults:` and a messages check's claim may be a build parameter, which `hydo explore` reads with the image's values. | built; on the scripted engine and the explorer's corpus with the VictoriaMetrics, Pulsar, SurrealDB, Dragonfly, RabbitMQ, Garnet and RocketMQ manifests (M400) |
| Has the exploration seen enough, or should it run longer? | `hydo stats` prints the curve of new behaviour: the distinct verdicts, property outcomes, error kinds, and error paths after each run in seed order. It says whether the last quarter of the runs showed anything new. It also lists the fault kinds that `faults:` allows and no schedule drew; since M360 a reaction counts as the fault that its action makes. | built; the Redis quickstart on the Mac engine (M336), and on hvx and KVM, also as two shards merged (M341) |
| Do the books still match the client's operations? | The generic rule and domain rules, proposed by `hydo rules scan` and validated by `hydo rules check`. | built; `blnk`, `lago`, `formance-ledger` |
| Does the app keep the promises that its own tables declare: no stock below zero, a form's limit, one booking per room and night, one vote in a single-choice poll? | `hydo rules propose [DIR]` (promise mining) reads the schema of the repository's SQL, migrations and models, and proposes a check per promise with its evidence and confidence. `--write` and `hydo onboard --auto` write them as checks. | built; M560 (tentative number): 9 of 13 hand-written checks of nine campaign examples proposed, and the runnable ones caught their known bugs on KVM (`evershop`, `kimai`, `qloapps`, `indico`, `opnform`, `misskey`, `zipline`, `pretix`; open item 322). M562 (tentative number) reads limits through a second table, counts in arrays, eleven more schema frameworks, and SQLite files, with a planted change per rule. It proposes 13 of 14 hand-written checks, with `easyappointments` and `papra` (open item 323) |
| Does the workload call every operation that writes? | `hydo rules scan --kind writes` lists the API's write routes and RPC methods, each with its handler, grouped by resource and ranked from durable data to logins and metrics. The onboarding skill gives each route of class `data` or `admin` a workload command. | partly built; on six examples' sources every known write of the RESULTS pages was listed, and 109 of 114 sampled routes were writes (M344; open item 175). On Garage it listed none (M349); since M350 it lists 42, every write of Garage's workload among them. Since M355 it lists the 142 write commands of Kvrocks's command tables. Since M368 it reads C and C++ route registrations, and lists 54 of Typesense's 57 routes as writes and the other 3 as reads by their names. Since M445 (tentative number) it reads the prefixes of mounted Express routers and of FastAPI's included routers. It also reads Django's path converters and REST framework routers, Laravel's routes files, gin routes at the end of a group's chain, and an OpenAPI 3 description's `servers:` path. Since M523 (tentative number) it gives a router mounted in another file its prefix. Such routers are a gin group passed to a function, class controllers mounted with `this.use`, and a Hono router mounted with `app.route` |
| Which code answers a write before the write is on the disk? | `hydo rules scan --kind sync` lists each place with the sync that is missing and the answer that follows it. It aims one service's power loss and a power cut of the guest right after that answer. | partly built; on the sources of 12 known places of hydo's findings, every one was listed as `high` (M381; open item 193). Since M384 its schedules ran on hvx at the new places of four projects. They reproduced three known bugs. The bugs are Garage #1571 with SQLite, ClickHouse #111348, and Meilisearch #4584, which its maintainers never reproduced |
| Where did a wrong value come from? | Value history and value properties on the Mac engine. | partly built; `blnk` (M285, M291) |
| Did the faults reach the error handling at all? | `error_paths: true` records which `if err != nil` bodies, `Err` returns, `?` branches, panics and retry functions ran in each run. `hydo report --paths` lists what only faults reached, against `hydo explore --no-faults`, and what no run reached. | partly built; `blnk` on the Mac engine (M306; open item 155) |
| What is the smallest schedule after which a service never starts again? | `hydo explore` shrinks a service that does not start again (`ERROR <svc> restart failed`) and a workload or a check that does not end (`TIMEOUT workload`, the Mac engine's `exit budget exhausted`) by the error's signature, as it shrinks a violation. A system's detection of the damage that hydo made is shrunk only with `--shrink-detected-damage`. | built; M339; the Redis quickstart on the Mac engine, hvx and KVM, the scripted engine; TIMEOUT shrinks on hvx and exit-budget shrinks on KVM (M341) |
| Does the cluster upgrade in place? | `U=` switches a member's version during a run, and `hydo explore --upgrades` draws it. | built; `etcd-upgrade` (M238) |
| Does a planned restart keep what the service answered? | With `term` in `faults:`, `K=<svc>@<at>+<down>:term` stops a service gracefully before a step (SIGTERM, and SIGKILL 10 s later), and `A=<event>+<ms>:term-<svc>` right after an event. The explorer draws both. | built; `rqlite/faults` finding 2 found blind on hvx, NSQ's `nsqd` drains on SIGTERM (M401; open item 204); SIGTERM to the main process only, as `docker stop` (M424) |
| Does the cluster take a node back that an operator removed while it was down? | `groups[].remove:` and `add:` name the system's own commands, and `J=<member>@<at>[+<back>]` runs them before a step. `hydo explore --cluster-faults` draws removals, half of them of a member that the schedule has down then. | partly built; `rqlite/faults` reached finding 3 blind on hvx, and its shrink kept five other faults (M401; open item 204) |
| Can hydo run the team's images from a private registry? | `hydo compose` and fetch-images.sh log in with the credential that `docker login` saved: an `auths` entry, or the helper that `credHelpers` or `credsStore` names. `hydo compose --from-docker` saves an image from the local Docker when hydo cannot log in, and pins its digest. fetch-images.sh saves such an image again after a local `docker build` under its name, and `hydo build` warns about the old file (M482). | built; tests with a registry in the test process and Docker's `registry:2` (M320, M482; open item 165). No real private registry ran. |
| Can the team change the Compose file after the manifest was edited? | `hydo compose` again: a three-way merge against the copy of its last output (`.hydo.yaml.generated`) keeps every edit of `hydo.yaml` and applies the Compose file's changes. An edit and a change of the same key are a conflict with both versions in the file. `hydo k8s` does the same. | built; M483 (tentative number), on Docker's voting app (`compose-voting`) on hvx |
| Do the team's programs start in the guest as they start in a container? | The guest's `/etc/hosts` names the guest's own host name, as Docker names a container's (`hydo compose` writes it; `guest.hosts_own_name`). `hydo build --check` warns when a manifest's own file lacks it, and the diagnosis names the failed lookup. | built; a one-broker Kafka on hvx and the Mac engine (M482) |
| Does a cluster form when its members advertise their own host names? | With `network: bridge`, each service has its own host name in a UTS namespace of its own, at its own address, as Docker gives each container one. The key is `guest.service_hostnames`, the default from the fingerprint epoch 9, with `hostname:`. `hydo compose` writes Compose's `hostname:`. | built; a three-broker Kafka cluster in KRaft mode on hvx and the Mac engine (M488). A three-node RabbitMQ cluster whose nodes are `rabbit@<host name>` on hvx and KVM, and every `network: bridge` example with the key on hvx and KVM (M492). |
| Does a program that runs as a user that is not root start on a port below 1024, as under Docker? | `guest.container_sysctls` writes Docker's `net.ipv4.ip_unprivileged_port_start=0` and `ping_group_range` in each service's network namespace, the default from the fingerprint epoch 10. A service's `sysctls:` and Compose's `sysctls:` and `shm_size:` reach the guest, and `guest.hostname_env` gives an image service Docker's `HOSTNAME`. `hydo compose` writes `guest.container_sysctls: true` for such a service, and `hydo build` warns without it. | built; LinkAce 2.6.5's Caddy as `www-data` on port 80 on KVM (M512, tentative number) |
| Does a run use the team's newest local build? | fetch-images.sh builds a Compose `build:` service's image again when its file is there and keeps the file when Docker's cache gives the same image. `hydo build` warns when the build context or the local Docker's image changed after the file was built. | built; Docker on the Mac and a test with a fake Docker command (M488) |
| Does `hydo compose` import a service that the Compose file builds, with an `image:` tag, without a registry? | The import takes such a service as a local build and never looks up its tag in a registry. Before, it asked the registry first, and a stale login on the importing machine put a credential warning into `hydo.yaml`. | built; M557 (tentative number), EverShop's import on GitHub's KVM runners under `strace` |

Ideas that would answer more:

- [Configuration as an explored dimension](#configuration-as-an-explored-dimension);
- [Soak tests with exact resource counts](#soak-tests-with-exact-resource-counts);
- [Value properties over two values and over call order](#value-properties-over-two-values-and-over-call-order);
- [Clocks per service](#clocks-per-service);
- [A fault that repeats](#a-fault-that-repeats);
- [Resource limits per service](#resource-limits-per-service);
- [Faults of the disk's blocks on hvx and on added disks](#faults-of-the-disks-blocks-on-hvx-and-on-added-disks); and
- [Transactions across messages](#transactions-across-messages).
| Does a page that a person saved show the saved text after the server stops during the save? | The client reads each page three ways at the end: its source, its stored render, and the view that a reader gets. `K=<svc>@<round>` and `K=<svc>@<round>:term` stop the server while pages are saved. | built; `wikijs` (M446, tentative number), finding 1. Wiki.js saves the source and then renders it in a child process. A stop between the two leaves the old text, or a `500` for a new page, until the page is edited again. |
| Do read and starred marks sent through a sync API stay, and do the unread counts stay right? | The client marks articles one at a time and many at once through FreshRSS's Google Reader API and reads the read and starred streams back. A check compares each feed's unread count with its unread articles. A fake feed server (`fakes:`) gives the feeds. | built; `freshrss` (M446, tentative number): 16 schedules of the process strategy, the parallel-writes composition, and a power cut held. |
| Does an image of the LinuxServer project run under hydo as under Docker? | `pid_namespace: true` (M443) starts s6-overlay's `/init` as process 1 of a PID namespace. `hydo compose` writes the key, and `--auto` fits the Mac's guest RAM. | built; M443 (Syncthing), M446 (Wiki.js, FreshRSS, Nextcloud and MariaDB of the LinuxServer project, and Firefly III's image). `--auto` started s6-overlay in each image and fit the guest RAM without a hand edit. A first start that copies the app into its root needs `writable: overlay` (open item 246). Since M451 (tentative number) `--auto` adds it on the Mac when the run without faults finds no room. |
| Does an image whose start script starts its daemons with `service` or `systemctl` run under hydo as under Docker? | `pid_namespace: true` makes the start process 1 of its own PID namespace, where systemctl does not ignore the start (M558, tentative number). `hydo compose` writes the key for a Compose or image command that does so, `hydo build --check` names an entrypoint script that does so, `--auto` adds the key, and the diagnosis quotes `Running in chroot, ignoring command 'start'`. | built; M558 (QloApps' image with its own entrypoint, which starts MySQL and Apache with `service ... start`). |
| Does a project whose image is larger than 4 GiB run on hvx? | A module with sparse disks (`HVX_DISK_SPARSE`, M451, tentative number) maps a disk of up to 32 GiB, whose pages take host memory at their first write. The engine asks for one for a disk larger than 4 GiB, and `hydo build` allows such a disk when the module says so. | partly built; the Redis example with a data disk of 6,144 MiB on the side module `hvxbd`, each schedule twice the same (M451). Since M527 (tentative number) a VM of such an image reads its disk from the image file as the guest needs it (`HVX_SET_DISK_BASE`). It does so from the epoch 10, or with `HYDO_HVX_DISK_BASE=1`. In a run, Flowise's disk of 6,209 MiB held 538 MiB of host memory and gave the fingerprint of the copy. The main module has it since its reload on 2026-12-23 (open item 304). |
| Does a project whose image is larger than 4 GiB build and run on a KVM host without the hvx module? | `hydo build` takes the disk limit of the engine that `hydo run` takes on the machine. Without `HYDO_BACKEND`, that is KVM on a host with `/dev/kvm` and without the hvx device, and the KVM engine maps a disk of up to 32 GiB. | built; M505 with `HYDO_BACKEND=kvm`, and without it since M535 (tentative numbers). Novu's image built so on GitHub's KVM runners (`hydo/onboard/examples/novu`). |
| Does a notification that the API acknowledged reach its subscriber's inbox when the API or its database restarts? | The client records each acknowledged trigger as a message to its subscriber (`type: messages`). At the end it reads every in-app inbox back until the inboxes stop changing for 150 s. `K=api@<round>`, `K=mongodb@<round>`, and slow requests to the API (`O=api-*@<rounds>:req:delay,<ms>`) restart them while steps run. | built; `novu` (M535, tentative number), one candidate: the worker sets the in-app step failed when its request to the API's bridge endpoint fails, and no later attempt follows. |
| Do two requests that arrive at the same moment both pass a check that only one may pass (a stock, a limit, a booking, a single vote)? | `hydo explore --strategy races` draws no fault. It starts as many commands together as the plan allows, and puts lockstep slots (`slot,<ms>ms`, netem's `slot`) on a front's and a store's port, so every request reads before any request writes. The shrink names the fewest commands and slots that still fail. | built; M559 (tentative number): on plain workloads of `kimai`, `qloapps`, `indico` and `evershop` it hit the race in 14 to 20 of 20 runs. The default strategy hit it in 2 to 8 of 20, and the serial contrasts held in 40 runs (docs/design/race-finder.md); open item 321 |

### A team with a web app

| The question | What hydo answers today | Status |
|---|---|---|
| Why is one of the team's Playwright tests flaky? | `browser:` runs the tests in the VM, and an `H=` delay of the API makes the flaky test fail on every run. | built; `web-shop` (M253) |
| Does a page show an uncaught error, a spinner that stays, or a failed request it never shows? | Five invariants watch every page that a test or a walk opens. A spinner ends with its document, so a page that the walk leaves is not a stuck spinner. | built; `web-shop` (M253, M301) |
| Can hydo test the pages without the team's tests? | `browser.explore` and the token `I=` walk through the pages from a seed, and each run leaves the walk as a Playwright test. Every run keeps a screenshot of every action, and a failing run the Playwright trace of every step, also across a power cut; `hydo report --html` shows them as the run's timeline. Since M390 the walk signs in again when its session ends (`explore.sign_in`), and clicks a checkbox that its label covers. It drags between lists (`explore.drag`) and chooses among a list's alike controls by the text of their row. | partly built; `memos`, `vikunja`, `gitea` (M258, M273, M301, M334, M389, M390); open items 124, 131, 167, and 198 |
| Does the page show an error when the server refuses a write in the middle of what the user does? | A reaction to the walk's own records kills, pauses or cuts the power at the k-th action of a step (`A=walk.action#<k>@<step>`) or right after an acknowledged write (`A=walk.write_acked`). `hydo explore` draws one for 40 % of a walking image's schedules. | partly built; `vikunja` (M390); no network fault inside a step |
| Does the page still show what the server said it saved? | `browser.read_back` opens the pages at the end of the run and after a power cut, and looks for every object whose id the server returned in an acknowledged write. | built; `vikunja`, `web-shop` (M334); both on KVM (M341); `directus` finding 1, a rule over the data studio's own reads after Redis restarts (M404); open items 168 and 207 |
| Is a saved object still saved after a crash? | A rule over the database, with power cuts of the whole guest. | built; `vikunja` finding 1 (M273), `gitea` finding 2, a repository's branch (M389). Also `outline` finding 2, an uploaded file on local storage, read back through the API (M417). Also `paperless` finding 2, a consumed document's original that downloads as an empty file after a power cut (M423, tentative number). `immich` held every acknowledged upload across power cuts: its upload stream syncs the file (M423). Also `nocodb` finding 1, an attachment on NocoDB's default local storage that downloads as an empty file after a power cut (M425, tentative number). |
| Does an upload sent again after a delete get stored again? | The client deletes an object for good and uploads its bytes again; the read-back finds the object by its bytes. A probe in the setup measures the answer for several waits on the quiet system. | built; `immich` (M423, tentative number): within 10 s of a permanent delete the server answers "duplicate" with the deleted asset, which its deletion job then removes, without faults |
| Does the app's history keep every saved version? | An `eventually_` check that reads the history through the app's API after the heal, for each live object. | built; `outline` (M417): an edit that a delete and a restore follow within 5 minutes never gets a revision, without faults |
| Does what the walk's setup made survive a power cut right after it? | The walker writes `walk.setup_acked` after each write of the setup steps, and `hydo explore --setup-faults` draws a power cut or a kill right after the k-th of them. A form's redirect and a JSON `redirect` name the new object's id. | built; `gitea` finding 2 found blind on hvx (M401; open item 204) |
| Does the page keep a value that the server did not store, or miss one that it stored? | `explore.reload_check` loads the page again in a second page after a drawn share of the walk's actions, and compares the texts and the links to the walk's objects (`<browser>.reload_same`). | partly built; `web-shop`, `vikunja` (M396); open item 202 |
| Can one user see or overwrite another user's data? | `explore.second` walks a second account beside the first, its actions interleaved by the seed, with a share of an object between them. Three checks: no leak of a private object, a saved change reaches the other account after a reload, and no lost update of a field. | partly built; `web-shop`, `vikunja` (M396); open item 202 |
| Does a date that a user in one time zone saves mean the same day for the server? | `explore.zone` gives each browser a time zone and a locale, and `second.twin` repeats the walk in a second zone; `<browser>.zones_agree` compares the dates both saved as local times. | partly built; `web-shop`, `vikunja` (M396); open item 202 |
| Did a page change visually? | `browser.screens: compare` compares each page with a recorded screenshot. | partly built; M254; the Mac engine ran no comparison (open item 145) |
| Does the frontend behave when a payment API fails? | Fakes, emulators, and `hydo explore --protocol-cover`. | built; `web-shop`, `openapi-payouts` (M257) |
| Do the open pages survive a deploy of the backend? | The backend's next version is a version of its image service. `U=<svc>@<at>~<ms>:<version>` switches it while the walk's pages are open, so the old frontend talks to the new API. The page invariants and `browser.read_back` judge it. `hydo explore --upgrades` draws such switches for a manifest with `browser:`. | partly built; `vikunja/upgrade` (M392); open item 199 |
| Does a page show the newest answer when an older one comes last? | `H=...:order=<k>` holds the answers of a route's requests and gives them in another order, on a fake or on an HTTP proxy in front of the app's own backend. `browser.watch.answers` fails a page that shows an older answer than the newest one it asked for, and `hydo explore --answer-faults` draws the rule. | built; `web-shop`'s search box on hvx, `vikunja` through a proxy (M393; open item 200) |
| Does a double submit or a retry act twice? | `H=...:twice` sends each matching request to the server twice, and the fake's record or the project's rules judge it. | built; `web-shop` (M393; open item 200) |
| Does the page behave while it is offline, and after the network comes back? | `N=<browser>@<at>~<off>:<dur>` cuts the browser's link while a walk step runs; the page checks and `browser.read_back` judge it, and `hydo explore --link-cuts` draws it. | built; `web-shop`, `vikunja` on hvx (M393; open item 200) |
| Can the team show a finding to someone who does not know hydo? | `browser.explore.film: full` keeps a frame of 1920 by 1080 pixels with the element's box and click point after every action, and `show` opens the pages after a power cut, signed in. `hydo report --video <run dir>` makes an MP4 of the run from its own screenshots. It shows the actions with a pointer, a caption for each, the fault as a card, and the failing page zoomed. A captions file chooses the lines and the words. | partly built; `gitea`, `vikunja` and `web-shop` (M399); open item 203 |

Ideas that would answer more:

- [A walk that follows the page](#a-walk-that-follows-the-page);
- [Faults inside a step](#faults-inside-a-step);
- [Stateful emulators](#stateful-emulators);
- [A reload check for web pages](#a-reload-check-for-web-pages), partly built since M396;
- [Two browsers in one run](#two-browsers-in-one-run), partly built since M396;
- [A browser's own time zone](#a-browsers-own-time-zone), partly built since M396; and
- [Fast typing and a refused write in a walk](#fast-typing-and-a-refused-write-in-a-walk).

### A library author in Rust

| The question | What hydo answers today | Status |
|---|---|---|
| Does a function keep its contract for every valid input? | `hydo fuzz` generates inputs from `requires` and `input` lines, judges each call by `ensures`, and shrinks a failure. Since M307 also enumerations, trait methods on a named type, and types that a constructor builds, such as bytes' `Bytes`. Since M318 also const generic parameters, `&'static` parameters, closures, and `Self::Owned` results. Since M326 also bit operators, two lists of one length, `&'static mut` parameters, and closures of two arguments and of sorts, and a test module that does not build names its cause. A fourth evaluation (M327) fuzzed 71 of 88 contracted functions of six new crates. Since M333 hydo also takes a type parameter's `A::Item`, an error type with private fields, and generic structures with public fields. A constructor may take no argument or return a `Result`, so all 88 build without a helper. A constructor with builder methods still needs one. | partly built; M275, M282, M289, M307, M308, M318, M326, M327, M333; open items 139 and 163 |
| Does a function that writes files keep its promise under a power cut? | `hydo fuzz --vm` with a `// hydo: durable` check, which runs again in the recovery boot. | partly built; `fuzz-vm` on hvx (M292) and on the Mac engine (M296, M297) |
| Does a function that measures a timeout or waits for a thread keep its contract? | `hydo fuzz --vm` steps the clock, pauses the call or its thread, or kills it, a few milliseconds after the call's start (`E=` and `A=fuzz.call+<ms>:<action>`). | partly built; `fuzz-vm` and rs-snowflake on hvx and the Mac engine (M296) |
| Does a contract hold inside the running system? | `contracts:` in the manifest checks every call at hardware breakpoints, without a change of the run. | partly built; the Mac engine and KVM (M241, M255) |
| Is a flaky test a real race? | `workload.kind: test` with a pause of one thread (`P=workload/<thread>@...`). Since M338 (the fingerprint epoch 5) the pause leaves out a thread that ended before its move and finds the workload behind busybox's `timeout`. A race of two async tasks on two runtime threads fails with forced ticks (`--preempt --timing`) on one vCPU that runs more runtime threads than it has CPUs. A turn sweep on several vCPUs found nothing there (M458). Since M461 `hydo explore` draws `--preempt --timing` by default for a test program on one vCPU, and the guide starts with that setting. | built; `qdrant-flaky-10200` (M226, M338), `datafusion-flaky-20027` (M458, M461); open item 262 |

Ideas that would answer more:

- [Active property tests from a snapshot](#active-property-tests-from-a-snapshot); and
- [Function fuzzing in more languages](#function-fuzzing-in-more-languages).

### An embedded or device team

| The question | What hydo answers today | Status |
|---|---|---|
| Does a power cut during an update leave a bootable slot of an allowed version? | Reactions at the update's console events (`A=...:cut`), `C=`, and `cf=`. | built; `swupdate`, `mender`, `rauc` (M259, M272) |
| Does the update hold with real reboots and separate storage chips? | `guest.reboot: true` and `guest.disks`, each disk with its own write cache. | partly built; added disks on the Mac engine and KVM only (M263; open item 128) |
| Where exactly in a commit does a cut break the device? | One run per delay of a reaction, written as a shell loop. | partly built; `mender` (M276; open item 136) |

Ideas that would answer more:

- [Added disks on hvx](#added-disks-on-hvx);
- [A built-in search of a reaction's delay](#a-built-in-search-of-a-reactions-delay); and
- [A device's boot details](#a-devices-boot-details).

### A team that adopts hydo in CI

| The question | What hydo answers today | Status |
|---|---|---|
| Did this pull request add a failure? | `hydo ci run` decides each finding against the base by replay: `new`, `pre-existing`, `fixed`, and more. | built; M197; a GitHub trial in a private repository (open item 67) |
| Can a known bug stay without failing every pull request? | `hydo ci accept` writes the finding into `hydo/known-findings.yaml`. | built; M223 |
| Can the run fit a time budget? | `budget:`, `--shard I/N` with `hydo ci merge`, and `seeds_from: history`. `hydo stats --budget 2h --workers N --shards N` estimates the runs that fit from an exploration's own measures (M336). | built; M223, M286, M336; ran on the Mac only (open item 67) |
| What is the history of each finding? | `hydo ci record` keeps a store, and `hydo ci page` writes it as one web page. Its headline counts the open findings of every branch, and each run shows when it started. Since M365 the page also shows the records of `hydo findings record`, each with its command. | built; M286, M301, M365; not run on GitHub |
| Can the pull request show only what it changed? | `hydo ci run` writes `comment.md`, which the GitHub action posts and edits. | built; M286 |
| Can a script tell a failed run from a passing one by its exit status? | `hydo run` exits 0 for an OK verdict, 1 for a VIOLATION, and 2 for an ERROR or a stop before a verdict. `hydo repro` and `hydo explore` exit 2 when they stop, so status 1 always means a broken property. `--exit-zero` and `HYDO_RUN_EXIT_ZERO=1` keep the status 0 of hydo 0.14 for scripts that expect it. | built; M506 (tentative number), real runs on hvx |
| Does every command use the same exit statuses? | Yes, since M520: 0 done and nothing wrong, 1 the command's check failed, 2 hydo could not do what was asked. A command that checks nothing, such as `hydo build`, `hydo onboard` or `hydo inspect`, never exits 1. Since M532 the libraries behind `hydo compose`, `hydo k8s` and `hydo fake` return 2 for a stop themselves. `HYDO_STOP_STATUS=1` gives the stops their status 1 of hydo 0.14. The section "Exit statuses" of `hydo guide workflow` lists every command. | built; M520 (tentative number), real runs on hvx; M532 (tentative number), tests of the libraries |
| Can a nightly exploration fail its job on a problem the project does not know yet? | `hydo explore --fail-on new` exits 1 when the exploration found a problem that neither `hydo/known-findings.yaml` accepts nor the findings store holds. `--fail-on present,reappeared` also fails on known problems. `hydo ci run` stays the command that compares with a base commit. | built; M520 (tentative number); real runs on hvx and on the scripted engine |
| Does a nightly exploration fail only on what a system has to survive? | A problem seen only with a failing disk (`disk=ioerr`, `disk=lying`, `torn=`, `mis=`, `lse=`, `hang=`, `G=`) does not fail `hydo explore --fail-on new`; the last line counts it. `--fail-on-failing-disk` makes it fail too. | built; M531 (tentative number); scripted engine and real explorations of bug campaigns S and T |
| Does a pull request fail only on what a system has to survive? | A finding of `hydo ci run` seen only with a failing disk does not fail the run, also when the base commit did not have it, as with `hydo explore --fail-on`. `report.md`, `comment.md`, the page and `junit.xml` (a skipped test) show it apart, under the heading "Expected under a failing disk" of its own. Since M542 the page of the history store (`hydo ci page`) lists such findings after the others and counts them apart in its title. `--fail-on-failing-disk` or `fail_on_failing_disk: true` in `hydo/ci.yaml` makes it fail. Error kinds get the classes of the runs in which they were new. | built; M533 and M542 (tentative numbers); scripted findings, `hydo ci run` on Wallos and Wallabag on KVM runners, and the history store of those runs |
| Which commit introduced a finding? | `hydo versions --git A..B` replays it per commit, by hand. | partly built; M221 |
| Does an exploration spend VMs on runs it already ran? | A first run or a shrink candidate whose schedule the exploration already ran takes the earlier result without a VM. `exploration.json` counts `repeats` and `repeats_saved_s`. Since M450 one failure of each finding runs again to check that it repeats, not every failure. A later one gets `same_as`, and `--repro-each` runs every one. In campaigns K to O such re-runs took up to 40% of an exploration. | built; M339; the Redis quickstart on the Mac engine, and on hvx and KVM (M341). M450 (tentative number): the Vaultwarden example on hvx, re-runs from 6 to 1 |
| How soon does an exploration show what failed? | `hydo explore` writes its report once its first runs and the re-runs of each failure are done, before any shrink ends. A problem without its minimal schedule shows its failing run, its replay command, and a mark that it is not shrunk yet. The report is written again as each shrink ends. `--shrink-later` shrinks nothing, and `hydo shrink <explore dir> --problem N` shrinks one problem later in the same folder. Since M450 a first run that fails with a new finding prints one line at once, with its replay command. On the Vaultwarden example it came 18.4 s after the start, and the report after 114 s. | built; M387; the scripted engine (shrinks made later equal shrinks made as the exploration went, and a stopped exploration keeps its report) and the Redis example on hvx. M450 (tentative number): the Vaultwarden example on hvx |
| Can a shrink candidate skip the part it shares with an earlier candidate? | `hydo explore --shrink-from-snapshots`: the reruns and the candidates snapshot where a step range or a composed round starts, and a later candidate on the same worker continues from the deepest one it reaches. `--check-continued` compares each with its run from S1. | built on KVM, on by default (four GitHub runners, the Redis example); M340; exact on the Mac engine too, but slower there, so off (open item 172). Since M563 (tentative number) these runs take their resource account, the same bytes as their runs from S1. |
| Can a first run skip the part it shares with an earlier first run? | A first run would continue from a snapshot that an earlier first run of its worker took before their faults. Both runs need the same host part and the same first fault step. A prototype gave every run's results of its run from S1. Only 3 to 8 of 40 first runs share such a part, and on hvx a snapshot costs more than the part. | measured, not built (M561, tentative number): on hvx it costs time, on KVM seeds 1-40 gain nothing and Redis's seeds 1-400 7.5 % (open item 291) |
| Which problems did all the rounds of exploration find? | `hydo report A B C` and `hydo report --html A B C` read several explorations of one image, made with different options. They list each problem once by its class and signature, and name every exploration and seed that showed it. | built; M345 (the Meilisearch example's aimed and blind rounds on the Mac engine) |
| Which failures are real bugs, and which follow from a failing disk? | The summary, `hydo report`, the web page, `hydo findings list`, the technical `report.md` (since M533), `hydo report A B` (since M533) and the history page `hydo ci page` (since M542) show the problems with a working disk first. The problems seen only with a failing disk come after them, under the label `Expected under a failing disk`. New error lines of such runs are a problem of their own there. | built; M531, M533 and M542 (tentative numbers); real explorations of Wallabag, Flagsmith, Snipe-IT, changedetection.io, and InvoiceShelf |
| Can a long exploration run on many machines at once? | `hydo explore --shard I/N` explores one part of the seeds, and `hydo explore --merge` makes one exploration of the parts. hydo's workflow `explore.yml` runs up to 20 parts on GitHub's KVM runners. Parts explored with `--shrink-later` leave each problem of the merged list to one shrink, which `explore.yml` runs on one runner per problem (`hydo shrink --problem N`, then `--fold`). | built; M304 (Redis, Redpanda, and Dragonfly on GitHub's runners), M310, M405 |
| Can more workers of one exploration fit on one Mac? | The Mac engine's workers map guest RAM from the snapshots' shared RAM bases, and each holds only the pages its runs write. The explorer counts the bases once and lets as many workers boot at once as fit. | built on the Mac engine; Redis and Meilisearch (M335); hvx and KVM do not share between workers (open item 36). On macOS 27 the bases are off (M395), and a worker counts twice its guest's RAM. Since M487 (tentative number) `hydo explore` names a guest that used far less than its size, with the workers a smaller size allows. The snapshots without bases hold only the pages the guest wrote. |

Ideas that would answer more:

- [CI stage 3](#ci-stage-3-bisection-the-object-store-and-one-shrink-across-shards); and
- [Cost per operation in CI](#cost-per-operation-in-ci).

### A maintainer who receives a bug report

| The question | What hydo answers today | Status |
|---|---|---|
| Can the maintainer see it fail? | `hydo run <image> '<schedule>'` repeats the run bit for bit, and `hydo repro` replays a run directory. On KVM a run recorded with `HYDO_KVM_PORTABLE_FP=1` repeats with its fingerprint on AMD and Intel hosts (M457), also on 2 and 4 vCPUs and at x86-64-v3 (M460). For an image of the fingerprint epoch 9 this portable form is the default (M474). The epoch is 9 since M497, and every recorded KVM value is the same on AMD and Intel runners. Since M464 the stack's reproducers run on 2 and 4 vCPUs too. They give one portable fingerprint on both vendors. `hydo repro` compares a run of the host's form from the other vendor by its verdict, also in an exploration merged from both vendors. On the Mac every build of the engine shows the guest the same CPU features since M549, whichever Xcode built it. | built; every example; across CPU vendors on KVM: the Redis quickstart, the stack's reproducers and two v3 images on GitHub's runners (M457 and M460, tentative numbers; open item 261). The default from the epoch 9 (M474), and the epoch is 9 since M497 (tentative numbers): the KVM list re-recorded on five AMD and one Intel runner gave one list. The stack's reproducers on 2 and 4 vCPUs (M464, tentative number; open item 265). Kicks at a guest's write of its debug registers keep the value since M515 (tentative number): thousands of boots with a kick storm on AMD and Intel runners. The voting app's exploration of the seeds 1 to 40 gives one list on AMD and Intel runners from the epoch 10 (M538, tentative number). At the epoch 9 it gives one list per vendor (open item 261). Pulsar's runs give one value per vendor, with the same `ctl` and verdicts. M548 (tentative number) found no fix at the source on stock KVM (open item 261). Since M549 (tentative number) a Mac engine built on a GitHub runner gives the release build's values. Before, the framework hid two CPU features from it (open item 310, closed by M549) |
| Can the maintainer watch the failing run? | For a web app's walk with `browser.explore.film: full`, `hydo report --video` makes an MP4 of the run's own screenshots, with the fault, the pages after a restart, and the replay command on its end card. | partly built; M399; open item 203 |
| Why did it fail? | `hydo report --html`, `hydo inspect` at any stop of the run, `hydo diff`, and `hydo explain`. The report names a step by the schedule's number. A service that its environment stopped in a recovery boot is not said to have lost data (M316). `hydo inspect diagnose <explore dir> --problem N` diagnoses an exploration's problem, and the report prints the `hydo run ... --out` that makes its run directory (M324). A root too big for guest RAM gets a verdict that names the sizes (M328). A run that used up the engine's exit budget names the check that ran, or gives the check's violation (M328). `hydo inspect stop --all` frees the guests of forgotten sessions (M328). On hvx a boot whose agent lines pass 16 MiB ends with a verdict that names the error-log scan (M348). A service that dies of SIGILL is named with the guest's CPU level and what it lacks, and a CPU check's message with the features it names (M422). A service log with a FIPS mode's entropy failure (AWS-LC, Go) or a refused signal to its parent names the cause and what to do (M428). A service log that says `No space left on device` names a full file system and where an image service writes its root (M449). Since M451 (tentative number) a Mac image whose root the engine cannot load names `guest.ram_mib` and `guest.root: disk`, and hvx's refusal of a large disk names the module's limit. Since M484 a run that used up the Mac or KVM engine's exit budget says whether the guest was busy or no timer interrupt reached it (likely a hydo bug). It names the services not ready yet, the kinds of its last exits and their named addresses, and the setting to raise. Since M491 a phase that ran out of hvx's time limit says the same, from the module's record of the guest's last exits: `TIMEOUT <phase> (the guest was busy)` or `(no timer interrupt reached the guest: likely a hydo bug)`, with the services not ready yet. Since M556 (tentative number) a readiness check that did not pass names its whole wait and the lines of the kept service log that name the cause. A write to the read-only root names `writable: overlay`, and `because the disk was full` names a full disk. | built; M165, M178, M220, M228, M301, M324, M328, M348, M422, M428, M449, M451, M484, M491, M556 (tentative numbers) |
| A service hangs and its logs stop: which lock do its threads wait on, held by which function? | `hydo inspect stacks` reads every guest thread's user and kernel stack at any stop of the run, and a Go program's goroutines. It names the locks they wait on with their likely holders, and the cycles of waits. The engine writes the stop's state and the host reads it, so the run does not change (`--check-run` proves it). The releases ship the kernels' symbol files, so an installed hydo reads the stacks (M419). Since M466 a run that the engine ended keeps every thread's stack from that stop: a SPIN, the exit budget, or hvx's time limit. The answer and the diagnosis name what each vCPU ran and the threads that waited for a vCPU. | partly built. `deadlock` on hvx, KVM and the Mac (M383, M398, M418), installed releases (M419). MySQL's hung starts on KVM and the Mac, and hvx's time limit (M466, tentative number). Open items 194, 219, and 220 |
| What did each service use when it failed: a full disk, threads that never end? | Each run's resource account (`result.json` `resources`). At each service's exit and at the verdict, the host reads each service's threads, resident memory, and open files from guest memory. It also reads each `storage:` file system's use. The diagnosis names a full file system, a `no space left on device` with room left, and a service with far more threads than its peers. No fingerprint moves. The releases ship the kernels' symbol files, so an installed hydo takes the account by default (M419). Since M511 the Mac engine reads the account from guest RAM itself: a Redis exploration took 13 s instead of 24 s to 27 s. The KVM engine does so since M534 (tentative number). Since M537 hvx does too: explorations of the stack took 155 s instead of 222 s, and of Redis 22 s instead of 39 s. A source-tree hydo fetches the symbol files with the kernel. Since M563 (tentative number) the reruns of a failure and the shrink candidates that run through the shrinks' snapshots have their accounts too. Before, they were empty on KVM. | partly built. On hvx: `garnet` (M406), `cockroachdb` and `prometheus`. On the Mac: the release's Redis example and a service that fills its file system (M418). Installed releases on hvx and the Mac (M419); KVM explorations of Redis and the voting app (M534); open items 211, 219, and 220 |
| The run fails, and without one fault it passes: what did the system do differently? | `hydo explain --why` names the first thing the system did differently beyond the schedule's own faults. It shows where each service's log first differs and the lines only one run's log has. Since M421 `--lines N` shows more of those lines, and a log with more of them shows the lines that name what the other run's lines name. It reads every thread's stack at that stop in both runs. | partly built; RabbitMQ, Garnet and rqlite on hvx (M412, M421; open item 212) |
| Is it a bug of the system or of the setup? | Each failure class has a label and advice (`hydo_explore::advice`). Since M328 a failure without a power cut has a class named for its fault families (`process`, `network+clock`). A script under Docker in the example's `native/` folder confirms the cause outside hydo. | built; M228, M328; `redpanda/native`, `saleor/native` |
| Which versions have it? | `hydo versions` bisects over versions, assuming one change point. | built; `formance-ledger` (M221) |
| Is the fix complete? | The same schedule on the fixed build, and the saved regression in CI. | built; `blnk`, `qdrant-flaky-10200` |
| Which hvx module did a run use? | The engine prints the device it opened and its module's srcversion, and `hydo run` writes both into `result.json` (`engine.device`, `engine.module_srcversion`). A run whose engine opened another device than `HVX_DEV` names stops before it is recorded. `--device PATH` of `hydo run` and `hydo explore` names the device on the command line, and the explorer stops when a worker's engine opened another device. | built; the four pinned reproducers on the side module `hvxdp` (M494, tentative number); `--device` and the explorer's check (M502, tentative number) |

Ideas that would answer more:

- [Deeper explanations of where two runs differ](#deeper-explanations-of-where-two-runs-differ);
- [An MCP server for hydo inspect](#an-mcp-server-for-hydo-inspect); and
- [A preemption record on hvx](#a-preemption-record-on-hvx).

### Someone who evaluates an upgrade or a dependency bump

| The question | What hydo answers today | Status |
|---|---|---|
| Does the new version pass every saved regression? | `hydo repro --regressions` on an image of the new version, or `hydo ci run`. | built; M197 |
| Is a known finding still there in the new version? | `hydo versions` with `--param`, `--git`, or `--images`. | built; M221 |
| Does a rolling upgrade, or a rollback, keep the data? | `U=<target>@<at>:<version>`, with `+<back>` for a rollback. | built; `etcd-upgrade`, `surrealdb/upgrade` (M238, M277) |
| Does an upgrade of a service from a Docker image keep its data? | Each version of an image service names its image, and `U=` starts the new image on the service's data and mounts. `hydo compose --upgrade-to` pins the second image. | built; `vikunja/upgrade` (M392) |
| Does the new version answer as the old one did? | `hydo compare-versions` runs the same schedules on both versions and names the first difference. | built; Milestone 298 |
| Does each operation cost more after the bump? | `perf:` and `hydo perf compare`, exact on hvx. | partly built; M237 |
| Did the bump change a default setting that matters? | Not answered today. | idea; [Configuration as an explored dimension](#configuration-as-an-explored-dimension) |

### Someone who keeps hydo and its skill current

| The question | What hydo answers today | Status |
|---|---|---|
| Is a newer hydo or a newer onboarding skill out? | `hydo update --check` names each part with its version and the newest release's (exit status 3 when one is newer). `hydo doctor` prints one line about a newer hydo, at most once a day. With a GitHub token (`GH_TOKEN`, `GITHUB_TOKEN` or `gh auth login`), GitHub's limit for requests without a login does not apply. At that limit the commands say so with the reset time, and they exit with status 4. | built; M315 (a fake release in tests; the real `--check` against GitHub), M322 (the limit and the token against the fake release only) |
| Can one command update hydo and every copy of the skill? | `hydo update --yes` updates hydo the way it was installed (Homebrew, cargo, the release archive, the install cache). It updates the skill in the known folders, in every Claude Code configuration folder, and in every folder where hydo wrote it, and Claude Code's plugin `hydo@hydo`. Since M332 the skill has hydo's version and comes from the same release, and a skill of the old line 1.0.0 to 2.4.0 counts as older. | partly built; M315, M332, M485; only fake brew and cargo programs ran it (open item 161). Since M485 it reads the plugin's installed version back and fails when Claude Code's marketplace still lists an older release; the real `claude` ran it in a temporary configuration folder |
| Which skill goes with the installed hydo? | The skill of the same version: from 0.5.0 on, each hydo release `v<version>` carries `hydo-skill-<version>.tar.gz`, and the skill's step 0 asks for the hydo of its version (`metadata.hydo-min`). | built; M332 (a fake release in tests; no release carries the skill yet) |

## The ideas

Each idea says what it is, why it matters, what it would need, and where it came from. An idea
that a milestone builds moves into the tables of this page with its new status.

### Configuration as an explored dimension

- **What it is.** The explorer draws a system's settings as it draws faults, and the shrinker
  removes the settings that a failure does not need.
- **Why it matters.** Many findings depend on one setting: Redis's `appendfsync`, libSQL's
  durability, Dragonfly's `takeover`. Today each setting is a separate image, chosen by hand.
- **What it needs.** Settings that change without a new image, or one image per drawn setting,
  and a schedule token that names them.
- **Where it came from.** The user's chart of testing stages; being built as Milestone 299
  (tentative number), not in `main` on 2026-11-17.

### Soak tests with exact resource counts

- **What it is.** A long run that counts memory, open files, disk use, and work per operation
  at every step, and fails when a count grows without a bound.
- **Why it matters.** A leak shows only after hours. In a deterministic run, every count is
  exact, so a growth of one page per operation is visible.
- **What it needs.** The guest-side counters of `docs/design/cost-tracking.md` section 6, read at
  every step, and runs longer than the 65,536 messages of one run (`hydo_engine_proto::MAX_SENDS`).
- **Where it came from.** A conversation with the user; the cost experiment (M198), `hydo run
  --memory` (M239), and `perf:` (M237). Milestone 406 built the account at each service's exit and
  at the verdict (`docs/design/resource-account.md`). Counts at chosen stops of a run come next.

### A check that an error path is reached under faults

- **What it is.** A declaration that a panic, an error branch, or a recovery path must run in at
  least one run of an exploration. hydo reports the paths that no run reached.
- **Why it matters.** Static architecture rules, such as those of the cargo-pup lint tool, say
  where errors may go. Only a run shows that the error handling runs at all under real faults.
- **What is built.** Milestone 306 records which error paths ran, on the Mac engine, and lists
  the paths never reached (`hydo guide error-paths`). The declaration that a path must run, which
  fails an exploration, is not built (open item 155).
- **What it needs.** A property that an exploration breaks, not one run, and the error paths
  on KVM and hvx.
- **Where it came from.** A conversation with the user about static architecture rules, and the
  user's direction to observe the code that runs under faults.

### Value properties over two values and over call order

- **What it is.** A `keep` line that compares two recorded names, a value with a constant, or the
  order in which functions ran.
- **Why it matters.** Blnk's overdraft limit had two copies, one in the transaction and one in its
  metadata. A property over both names states the bug directly.
- **What it needs.** A wider language of `// hydo: keep`, the property table of `result.json`
  with the `keep` lines, and `hydo rules check` that runs them.
- **Where it came from.** Open item 146; the section "Next steps" of `docs/design/value-history.md`.

### Function fuzzing in more languages

- **What it is.** `hydo fuzz` for Go and other languages, beside Rust.
- **Why it matters.** Many of the onboarded systems are Go. Build it only if an evaluation shows
  that the language holds users back: the user's direction is Rust and the experience first.
- **What it needs.** A harness writer and a value reader per language. Before that, a fresh
  user's evaluation of the kind that M280 and M288 made must show the need.
- **Where it came from.** Open item 139; the user's direction on function fuzzing.

### Active property tests from a snapshot

- **What it is.** From a snapshot at a function's entry inside a running system, hydo calls the
  function with inputs from its `input` domains, in branches that leave the run as it was.
- **Why it matters.** It tests a function in the real state of the system, not in a copy of the
  crate.
- **What it needs.** Branches from a mid-run snapshot on the Mac engine or KVM, and a call
  injected at a breakpoint.
- **Where it came from.** The section "Next steps" of `docs/design/contracts.md`.

### Contracts for interpreted languages

- **What it is.** Contracts and value history for interpreted and JIT-compiled programs.
- **Why it matters.** Lago, Saleor, and Ghost run on Ruby, Python, and Node. Today contracts read
  only compiled Rust and Go through their debug information.
- **What it needs.** A stop in each interpreter's call path, and reads of the interpreter's own
  structures.
- **Where it came from.** The section "Next steps" of `docs/design/contracts.md`.

### A guest counter for loops without exits on the Mac engine

- **What it is.** A counter of the guest's branches on the Mac, so that the engine can stop a
  loop that makes no VM exits.
- **Why it matters.** k3s's kine loops without exits, so k3s does not start on the Mac engine.
  KVM has `guest.branch_tick` for this (M274).
- **What it needs.** An M2 has no such counter. The guest PMU that macOS 15 emulates with guest
  EL2 on M3 and later chips was not measured.
- **Where it came from.** Open items 13 and 119; `docs/design/exit-free-loops.md`.

### Breakpoints for contracts and value history on hvx

- **What it is.** Hardware breakpoints in the hvx module, so that contracts and value history run
  on hvx as on the Mac engine and KVM.
- **Why it matters.** hvx is the reference engine and runs the most examples. uprobes changed the
  fingerprint (M241).
- **What it needs.** The side module of the section "The hvx design" of `docs/design/contracts.md`, the full
  suite on it, and then a reload of the main module.
- **Where it came from.** Open items 113 and 146.

### CI stage 3: bisection, the object store, and one shrink across shards

- **What it is.** The commit that introduced each new finding (`hydo bisect`), `hydo ci
  reproduce` on a laptop, and an object-store backend for the history. One shrink per problem
  across the shards of `hydo explore` is built (M405); `hydo ci run`'s shards still shrink their
  own findings.
- **Why it matters.** A team with many shards and a long history needs the commit that caused a
  finding, and a store that is not a directory.
- **What it needs.** About four to six milestones, mostly independent of each other
  (`docs/design/ci.md` section 9).
- **Where it came from.** `docs/design/ci.md`; open item 67.

### Cost per operation in CI

- **What it is.** A pull request comment that names exact changes of cost, such as flushes per
  acknowledged write, base against head.
- **Why it matters.** A timing benchmark in CI is noisy. A count from a replayable run is exact.
- **What it needs.** A `cost` object in `result.json` from the host-side counters, and the
  guest-side counters for marked schedules.
- **Where it came from.** `docs/design/cost-tracking.md` section 6 (M198).

### Exact profiles

- **What it is.** The work of each function of a service, counted exactly in a run under faults.
- **Why it matters.** A profile that repeats bit for bit shows a change of a few branches between
  two builds.
- **What it needs.** Samples at exact branch counts on hvx, or breakpoints at chosen functions.
- **Where it came from.** A conversation with the user on observing whole systems: value history,
  the code that runs under faults, and exact profiles.

### An MCP server for hydo inspect

- **What it is.** The commands of `hydo inspect` as a Model Context Protocol (MCP) server, the
  interface that AI coding tools use to call programs.
- **Why it matters.** The first users of `hydo inspect` are AI agents (`docs/design/inspect.md`).
  Today they drive it through a shell and files.
- **What it needs.** A server over the existing session, with bounded answers.
- **Where it came from.** Open item 56; the section "Left for later" of `docs/design/inspect.md`.

### Environments for AI agents

- **What it is.** An environment that an agent can create from an image, branch, and drop, each
  branch exact and replayable.
- **Why it matters.** Training and evaluation of agents need environments that repeat. The spike
  of M199 showed branches with `hydo inspect exec --branch`.
- **What it needs.** A network through recorded outside services, branches that can be dropped,
  an incremental state hash, and several vCPUs under lock-step control.
- **Where it came from.** Open item 68; `docs/design/agent-environments.md`.

### Deeper explanations of where two runs differ

- **What it is.** `hydo diff` and `hydo explain` that also compare the client's replies, the disk
  requests, and guest memory at each stop.
- **Why it matters.** For a durability bug, the disk requests name the writes that were not
  flushed. Today the diff stops at the controller's records.
- **What it needs.** An engine log of disk requests and packets outside the fingerprint, and a
  hash of RAM and disk at a chosen stop.
- **Where it came from.** Open item 49; the section "What deeper levels need later" of `docs/design/explain.md`.

### A preemption record on hvx

- **What it is.** A record of each tick that a timing schedule forced on hvx, with the guest's
  instruction pointer and page table.
- **Why it matters.** Without it, a verdict that flips between two hvx timing schedules cannot be
  traced to the tick that made the difference. KVM and the Mac engine have the record (M208).
- **What it needs.** A small log in the module and a new ioctl to read it.
- **Where it came from.** Open item 77.

### Resource limits per service

- **What it is.** Memory and CPU limits per service, as Compose's `mem_limit` and `cpus` give a
  container.
- **Why it matters.** A program that sizes itself from `memory.max` or `cpu.max` uses the whole
  guest today, which hides its behaviour at its real size.
- **What it needs.** A cgroup per service under the cgroup2 mount of M283. Since M338 an image
  service sees that mount's files.
- **Where it came from.** Open item 144.

### Clocks per service

- **What it is.** A clock step for one service while the others keep the guest's clock.
- **Why it matters.** Real clusters have clocks that differ between nodes. `T=<at>:<delta>` steps
  the whole guest's clock.
- **Status.** Partly built in Milestones 372 and 375 on hvx: `clock: own`,
  `T=<svc>@<at>:<change>`, `hydo explore --service-clocks`, and the clock audit's schedules for
  one service (`docs/design/service-clocks.md`, example `service-clocks`). Milestone 375 ran it
  on TiKV, Typesense and Prometheus (each example's `skew/` folder). Since Milestone 379 the KVM
  engine runs it for an image of `guest.kernel: containers`.
- **What it still needs.** The Mac engine (an arm64 build of hydo-clock), and a guest kernel
  variant with a realtime offset per time namespace when the tracer's cost matters (open item
  190).
- **Where it came from.** Item 9 of the section "Ranked plan" of `docs/design/jepsen-gaps.md`.
  The Prometheus example (M342) needed it too: its agent and its server share the guest's clock,
  so a server whose clock alone steps ahead of its senders cannot be tested.

### A fault that repeats

- **What it is.** One token that repeats a fault (`K=n1@3+2/7+2`). Since Milestone 401 a
  cluster's members can be removed and added again during a run (`J=`, `groups[].remove:`).
- **Why it matters.** Some bugs need a fault that comes back, or a member that joins during a
  failure.
- **What it needs.** New schedule syntax and an explorer option.
- **Where it came from.** Items 6 and 10 of the section "Ranked plan" of
  `docs/design/jepsen-gaps.md`.

### Added disks on hvx

- **What it is.** `guest.disks` on hvx. The Mac engine and KVM have it since M263.
- **Why it matters.** A device model with separate storage chips runs only on the Mac engine and
  KVM today, and hvx refuses it before any VM.
- **What it needs.** A second block device in the module with its own PCI function, queue, cache,
  snapshot, and fingerprint part; first on a side module.
- **Where it came from.** Open item 128.

### Faults of the disk's blocks on hvx and on added disks

- **What it is.** `torn=`, `mis=`, `lse=`, `hang=` and `G=...:bad|rot` on hvx, and on the disks
  of `guest.disks` on every engine. The Mac engine and KVM have them on the data disk since M313.
- **Why it matters.** A storage engine on hvx, or a device model whose storage chips are added
  disks, meets no torn write, misdirected write, bad sector, or stuck request.
- **What it needs.** On hvx, the faults in the module's virtio block device, with their part of
  the snapshot and the fingerprint, first on a side module (`docs/design/block-faults.md`, "What
  hvx would need"). On added disks, the same state per disk in the engines, and a disk name in
  the tokens.
- **Where it came from.** Open item 160.

### A built-in search of a reaction's delay

- **What it is.** An explorer option that runs one reaction at every delay of a range, to map the
  window where a fault breaks a promise.
- **Why it matters.** The explorer draws a reaction's delay from six fixed values. Mender's
  window on hvx was 69 to 87 ms after the event and needed a shell loop.
- **What it needs.** A range in the reaction's token and an explorer mode that walks it.
- **Where it came from.** Open item 136.

### A device's boot details

- **What it is.** The device's kernel command line, squashfs, and the device mapper in the Mac
  engine's guest kernel.
- **Why it matters.** RAUC reads the booted slot from the kernel command line, and its `verity`
  bundles need the device mapper.
- **What it needs.** A kernel variant for devices and a manifest key for the command line.
- **Where it came from.** Open item 125.

### Faults inside a step

- **What it is.** A kill, a pause, or a network fault in the middle of a workload step, timed by
  the guest's clock.
- **Why it matters.** A page walk's step takes one step, so a fault starts only between steps.
  Memos's finding 2 needs a refused write in the middle of a step. Since Milestone 296 a fuzzed
  call gets its faults inside it from a reaction at the call's start.
- **What it needs.** A timed form of each guest fault that the explorer draws for every manifest.
  Since Milestone 390 a walk's actions and acknowledged writes are events. So a kill, a pause or
  a power cut acts inside a step of a walk, and the explorer draws them. Left: a network fault
  inside a step, and the faults inside a step of a workload that does not walk.
- **Where it came from.** Open items 131 and 139.

### A walk that follows the page

- **What it is.** A page walk that chooses its actions by what the page shows, such as a memo by
  its text, with breadth that depends on the page alone.
- **Why it matters.** A fault changes the page, and so the walk. Then a shrink candidate takes
  other actions, and the walk loses its failure.
- **What it needs.** A choice of action keyed by the control's role and name, not by its place.
  Since Milestone 390 a control whose role and name repeat is chosen by its row's text, such as a
  memo's "More" by the memo's text. Breadth that depends on the page alone is left.
- **Where it came from.** Open items 129 and 131.

### A reload check for web pages

- **What it is.** After each action of a walk, the walker reloads the page and compares the
  objects it shows before and after the reload, and with the server's answers.
- **Why it matters.** In the bug benchmark of web apps, half of the random bugs of answers in
  another order are pages that keep an old state until a reload. They are 6 of 343 random bugs
  and 15 targeted ones. The check needs no fault, and the two ideas below need its comparison.
- **What it needs.** A reload step and a comparison of the objects on a page, in the walker of
  `browser.explore`, as `browser.read_back` reads the pages. Since Milestone 396
  `explore.reload_check` does this with a fresh page of the same account. Left: a comparison with
  the server's own answers, and a reload of the walk's own page (open item 202).
- **Where it came from.** Milestone 391 (`docs/design/web-bug-benchmark.md`).

### Two browsers in one run

- **What it is.** Two Playwright contexts for two accounts, or for two tabs of one account. The
  schedule interleaves their walks. Three checks judge them. One account never sees the other's
  private ids, a change of one reaches the other within a time, and no saved edit vanishes.
- **Why it matters.** Bugs of two users and live updates reached 8 of 343 random bugs and 37
  targeted ones. They are lost updates, races of two writers, authorization leaks, and changes
  that do not reach another session.
- **What it needs.** A second browser context with its own sign-in, the ids that
  `browser.read_back` already collects, and a replay of one account's requests with the other's
  session. Since Milestone 396 `explore.second` runs a second account with its three checks.
  Left: two tabs of one account, live updates without a reload, and a replay of one account's
  write requests with the other's session (open item 202).
- **Where it came from.** Milestone 391 (`docs/design/web-bug-benchmark.md`).

### A browser's own time zone

- **What it is.** A time zone and locale per browser, apart from the guest's own zone, and one
  walk run in two zones whose stored instants are compared.
- **Why it matters.** Time-zone and daylight-saving bugs were 7 of 343 random bugs and 27
  targeted ones. Most of them are in scheduling and signing apps.
- **What it needs.** Playwright's `timezoneId` and `locale` per context, the clock steps to a
  time of Milestone 225, and a comparison as in `hydo compare-versions`. Since Milestone 396
  `explore.zone` and `second.twin` do this inside one run. Left: a daylight-saving change aimed
  by a clock step, and the guest's own zone (open item 202).
- **Where it came from.** Milestone 391 (`docs/design/web-bug-benchmark.md`).

### Fast typing and a refused write in a walk

- **What it is.** A walk action that types a value key by key, so that a search box asks once per
  key. And a drawn refusal of one write in the middle of a step.
- **Why it matters.** Milestone 393 built answers in another order, double submits, and cuts of
  the browser's link (`H=...:order=`, `twice`, `N=<browser>@<at>~<off>:<dur>`). A walk's fill
  sets a field at once, so two requests of one search box come only from two actions; an order
  rule then needs a long `wait=`.
- **What it needs.** A walker action of Playwright's `pressSequentially`, and `H=...:status=` on
  one request of a step, not on the whole step's window.
- **Where it came from.** Milestones 391 and 393 (`docs/design/web-bug-benchmark.md`, open item
  200).

### Several upgrades per schedule

- **What it is.** More than one `U=` in a drawn schedule, and upgrades across several releases in
  one run. Since Milestone 392 a service from a Docker image has versions, each an image.
- **Why it matters.** An upgrade often follows another, and a migration that a later release
  adds can depend on what an earlier one wrote.
- **What it needs.** An explorer that draws several `U=`, and versions that a manifest can list
  as a chain.
- **Where it came from.** Open items 109 and 199. Milestone 391 counted 8 upgrades that fail or
  damage data among 343 random bugs of web apps, and 21 in targeted searches.

### Kubernetes beyond one pod

- **What it is.** `hydo k8s` with the replicas of a Deployment, a Service's port mapping,
  `localhost` shared by a pod's containers, and the Kubernetes API.
- **Why it matters.** A team whose system depends on leases or operators cannot test them through
  the importer today.
- **What it needs.** A proxy per Service, a network namespace per pod, and k3s in the guest on
  every engine (open item 119).
- **Where it came from.** Open items 114 and 119.

### Stateful emulators

- **What it is.** Emulators that keep state and send webhooks, such as a Stripe emulator that
  remembers payments.
- **Why it matters.** stripe-mock keeps no state and sends no webhooks, so a webhook's bugs stay
  out of reach.
- **What it needs.** An image with Node.js 24 that hydo builds and pins, for the emulate project
  of vercel-labs.
- **Where it came from.** Open item 116.

### A rules scan that reads syntax

- **What it is.** `hydo rules scan` and the clock audit that parse the code instead of matching
  words.
- **Why it matters.** The scan read none of Saleor's 25 `models.py` files, and the clock audit
  found no place in Redpanda's C++.
- **What it needs.** A parser per language, and a reading of calls through interfaces and
  channels.
- **Where it came from.** Open items 110, 117, 122, and 173.

### Transactions across messages

- **What it is.** A claim of the messages check over consume-transform-produce transactions, with
  a cycle search over them.
- **Why it matters.** Redpanda's half-committed transaction shows as a loss today, without the
  transaction it belongs to. The Pulsar example (Milestone 356) needed a hand-written final check
  over a subscription of its own to judge each transaction all or nothing. The claims judged the
  acknowledgements inside a transaction as plain ones.
- **What it needs.** A `txn` operation with send and commit parts in the history format.
- **Where it came from.** The section "Left open" of `docs/design/messaging.md`, and open item
  181.

### A fleet that hydo runs

- **What it is.** Machines that build images, cache them, and explore a project without a stop, with a time budget per project.
- **Why it matters.** A team needs KVM or bare metal today, and GitHub's runners stop a job at 6 hours with 2 to 4 CPUs.
- **What it needs.** A queue, workers on bare-metal hosts with KVM, and an image cache by input key. A KVM fingerprint of the host's form holds within one CPU vendor (open item 102). The portable form (`HYDO_KVM_PORTABLE_FP=1`, M457; the default for images of the fingerprint epoch 9, M474) holds on AMD and Intel hosts, so a fleet of mixed CPUs can share fingerprints. Since M460 the explorer's result cache and `hydo explore --merge` treat portable runs from both vendors as one machine. Since M538 (tentative number) the portable view of an image of the epoch 10 also reads the x87 pointers that glibc's lazy binding leaves on a thread's stack alike. Before, a system with a .NET service gave one value per vendor.
- **Where it came from.** The user, 2026-11-18: what hydo lacks to be a hosted service end to end.

### An app for GitHub instead of a workflow file

- **What it is.** An app that a team installs on its repositories instead of a workflow file. hydo gets the pushes and pull requests and answers with checks and comments.
- **Why it matters.** The action needs a workflow file and its inputs in the team's repository, and its examples never ran with a pull request from a fork (open item 67).
- **What it needs.** The app's webhooks, the check runs API, and the comment of `hydo ci run` (M286).
- **Where it came from.** The user, 2026-11-18: what hydo lacks to be a hosted service end to end.

### Onboarding as a pull request

- **What it is.** The onboarding skill runs on hydo's side against a team's repository and opens a pull request with a `hydo/` folder whose clean runs pass.
- **Why it matters.** An onboarding of a real project takes an expert hours (`docs/ONBOARDING-PLAYBOOK.md`), and a team stops at it.
- **What it needs.** The skill in a sandbox with the fleet's engines, and a check that the plan's clean runs pass before the pull request opens.
- **Where it came from.** The user, 2026-11-18: what hydo lacks to be a hosted service end to end.

### A web app of findings for a team

- **What it is.** Accounts, teams, each finding across branches, triage (accept, assign, link to an issue), notifications in Slack or email, and a link to a finding that anyone on the team opens.
- **Why it matters.** `hydo ci page` (M286) is one static page of a directory store that one person reads.
- **What it needs.** A hosted store of `hydo ci record`'s runs, the page's views as a web app, and the accept file written back as a pull request.
- **Where it came from.** The user, 2026-11-18: what hydo lacks to be a hosted service end to end.

### A replay in one click

- **What it is.** A button on a finding that replays it on the fleet and opens an `hydo inspect` session in the browser, or downloads the image and the schedule for a local replay.
- **Why it matters.** A developer who did not run the exploration needs the image and the engine to see the failure.
- **What it needs.** `hydo inspect` sessions on the fleet and a browser terminal, or [An MCP server for hydo inspect](#an-mcp-server-for-hydo-inspect).
- **Where it came from.** The user, 2026-11-18: what hydo lacks to be a hosted service end to end.

### From a finding to a proven fix

- **What it is.** A coding agent gets a finding's deterministic replay and writes a fix. hydo proves it with the replay, the saved regressions, and a new exploration before the pull request opens.
- **Why it matters.** A deterministic replay is the input that an agent needs to fix a bug, and the proof that the fix holds.
- **What it needs.** The parts exist: `hydo ci` decides `fixed` by replay, `hydo versions` names the version that brought a finding, and `hydo inspect` explains it. A loop joins them.
- **Where it came from.** The user, 2026-11-18: what hydo lacks to be a hosted service end to end.

### Billing by deterministic work

- **What it is.** Metering of a project's runs by a unit that is exact and the same on every run.
- **Why it matters.** A hosted service needs a unit that a team can predict and check.
- **What it needs.** The work counts of M198 (`docs/design/cost-tracking.md`) or the guest's retired branches of `perf:` (M237), and quotas per organization.
- **Where it came from.** The user, 2026-11-18: what hydo lacks to be a hosted service end to end.

### Shrinks that skip what they already ran

- **What it is.** A shrink candidate continues from a snapshot of an earlier candidate where
  their commands part. Since Milestone 339 the explorer takes the earlier result for a schedule
  it already ran, without a snapshot. Since Milestone 340 a candidate continues from a snapshot
  at a step range or a composed round of an earlier run on its worker, on by default with KVM. What is left is
  a snapshot that costs less than the part it skips on the Mac, snapshots that every worker
  loads, and points inside a round.
- **Why it matters.** Shrinks took 27 % to 83 % of the seconds of the three measured
  explorations that shrank. 10 % to 21 % of the shrinks' seconds repeated an earlier schedule
  exactly, and 10 % to 43 % of their guest clock was already run by an earlier candidate. The
  first runs of an exploration share almost nothing: 0.07 % of 12,590 s.
- **What it needs.** A cheaper Mac snapshot, and snapshots that every worker loads. Every
  compared run matched on the Mac engine and on KVM (M340).
- **Where it came from.** Milestone 337 (tentative number), `hydo/explore/RESEARCH-shared-prefix.md`;
  open item 167.

### Name a zero tail after a power cut

- **What it is.** When a service cannot start after a power cut and a file of its storage ends
  in zero bytes inside its size, the verdict says so and names the mount `data=journal`.
- **Why it matters.** Real ext4 leaves such tails, and Redis's append-only file stops at them
  (redis/redis#5177). In bug campaign Y they ended all 17 power cuts of two Redis projects and
  hid the other findings of those runs.
- **What it needs.** A read of the failed service's files in the recovery boot, and a mount
  setting that the explorer can draw.
- **Where it came from.** Milestone 554 (tentative number), open item 316.

### Workloads from an access log

An access log gives a method, a path and a status for each request, and no body or answer. Its
routes, their order and their mix would add to an OpenAPI description: each route of the log
matched to an operation, its body written from the schema. The reads that answered `2xx` would
become the check of the pages. `docs/design/traffic-workloads.md` has the design; open item 328
has what stays open.

## How to keep this page current

Every milestone that builds or changes a capability updates its rows here: the status, the
command or key, and the evidence. A milestone that builds an idea moves it from
[The ideas](#the-ideas) into the tables. A new idea from an open item, a design page, or a
conversation gets its entry here in the same commit. `AGENTS.md` "How to record new work" step 5
gives the rule.
