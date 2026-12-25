# The BullMQ job queue under hydo

BullMQ (github.com/taskforcesh/bullmq) is a job queue library for Node.js. Version 6 can keep its
queue in PostgreSQL instead of Redis (`createPostgresBackend`). This example runs a small
app on BullMQ 6.9.1 (`app/bqa.js`): one API process that adds jobs and two worker
processes, with the queue in PostgreSQL 17. The promises under test: every added job ends
completed, a completed job does not run again, and a job's attempts stay within its limit.

## The short answers

- **What was found?** No new bug to report in 80 schedules.
  - A worker whose first schema check fails never processes a job, also after the schema exists.
    This is known: taskforcesh/bullmq#5207, an open fix.
  - A worker that dies while it holds a job leaves the job active until its lock expires. A
    backward clock step delays that by the step's length.
- **Where does the folder come from?** Bug campaign Y wrote the app and the test client
  `bqc` (`hydo-client/`) by hand and imported `compose/docker-compose.yml` with `hydo compose`.

## The version

BullMQ 6.9.1, the newest release (tag `v6.9.1`), with `pg` 8.23.1 and `ioredis` 5.11.1. The images
are `node:22.20-alpine`, `postgres:17.6-alpine` and `redis:7.4-alpine`, pinned in
`hydo-compose.lock.json`. The source was read at the same tag.

## The workload and the checks

- `app/bqa.js api` runs BullMQ's `runMigrations`, then answers `POST /add` with `queue.add`
  (the job id is the client's id).
- `app/bqa.js worker` runs the migrations too, then a `Worker` with concurrency 2, `lockDuration`
  15 s and `stalledInterval` 10 s. Each job appends its steps to a synced effects file.
- `parallel_driver_add` adds one job. `parallel_driver_add_flaky` adds one job in four whose
  processor always throws, with 3 attempts.
- The messages check `jobs` claims `delivery: at-least-once` and `after_ack: no-redelivery`. Its
  drain waits until the queue is empty, turns the effects file into receives and acknowledgements,
  and reads back each job's state (`acked_outcome`).
- `checks/final_attempts_limit` fails when a flaky job ends completed or makes more than 3 attempts.

Build the client and the bundle with `sh build.sh` (Go 1.22 or newer, Node.js and npm) before
`hydo build`.

## How to run it

Run these commands in a clone of BullMQ at the tag `v6.9.1`, with hydo 0.15.0 installed:

```sh
cp -r <hydo checkout>/hydo/onboard/examples/bullmq/. .
cp -r compose/. .
sh build.sh
sh hydo/fetch-images.sh
hydo build hydo/hydo.yaml
hydo explore --seeds 1-20
```

## The explorations

All ran on GitHub's KVM runners with the published hydo 0.15.0 Linux release, installed with
`install.sh --no-module`.

| exploration | failed | the failures |
|---|---|---|
| `--seeds 1-20` | 5 | 4 with `disk=ioerr`; 1 with `disk=lying` |
| `--seeds 21-40` | 5 | 2 with `disk=ioerr`; 2 with `disk=lying`; 1 kill of a worker with a backward clock step (seed 30) |
| `--seeds 41-80 --new-faults` | 9 | 3 with `disk=ioerr`; 4 with `disk=lying`; 2 power cuts after a forward clock step (seeds 55, 76) |

`disk=ioerr` makes the data disk return I/O errors, and `disk=lying` drops writes that the disk
acknowledged. In seed 19 the error hit the app's own effects file. No schedule broke
`after_ack`, and no flaky job made more than 3 attempts.

## A worker that started before the schema

The first version of the app ran the migrations only in the API process. Both workers
started first, and each failed its schema check once (PostgreSQL logged one query each). The
workers then logged `PostgreSQL schema "bullmq" is not initialized` about 115 times each and never
processed a job. The run ended `ERROR check: exit budget exhausted`, fingerprint
`732a43fdcb43847d`, on three runners.

`PostgresConnection.waitUntilReady` (`src/postgres/postgres-connection.ts`, lines 282 to 288)
keeps the first `bootstrap()` promise, also when it rejects. taskforcesh/bullmq#5207 describes the
same for a failed first connect and is not merged.

## A dead worker's job and the clock

Each schedule ran twice and gave the same fingerprint both times:

| schedule (all with `W=672ff4c4,p3,q1,r150`) | result | fingerprint |
|---|---|---|
| `disk=none dseed=0 \| run K=worker2@7+3:term N=worker1-worker2@0-15:delay,20ms,reorder,25% P=postgres@7+3 T=4:-300` (seed 30) | job `j6` still active after 240 s | `3292ea2574787dae` |
| the same without `T=` | OK | `292e638e8051bd93` |
| the same with `T=4:-30` | OK | `205c1e372af40433` |
| `disk=none dseed=0 \| run K=worker2@7+3:term` | OK | `363abc24341be87b` |
| `disk=none dseed=0 \| run K=worker2@7+3:term T=4:-300` | job `j4` still active | `1e178e81f29cf3fb` |
| `disk=none dseed=0 \| run K=worker2@7+3 T=4:-300` | job `j4` still active | `924724df7768ec16` |

The app does not close its worker on `SIGTERM`, so the job stays active with its lock.
The stalled-job check compares the lock's time and its own last run with the worker's
`Date.now()` (`move_stalled_jobs_to_wait` in `migrations/0002_functions.sql`, lines 2290 to 2310).
A step back of 300 s delays the recovery by 300 s. Seeds 55 and 76 are the same effect: a forward
step before a power cut leaves lock times ahead of the clock in the recovery boot.

## Outside hydo

`native/probe.sh` runs the Compose setup on Docker with either backend. A `SIGKILL` of one worker
and a restart of PostgreSQL while jobs flowed left every job completed once. On Redis, two jobs of
the killed worker ran again after the stalled-job check, as BullMQ documents.
