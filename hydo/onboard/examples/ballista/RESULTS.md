# Apache DataFusion Ballista under hydo: queries under kills, pauses, network faults, and power cuts

Ballista is the distributed query engine of Apache DataFusion. A scheduler plans each SQL query
into stages. Executors run the stages' tasks and pass data between stages in shuffle files.
This page records how hydo ran Ballista 56.0.0 under faults, with a client that knows the right
answer of every query. The client and its checks are in `client/` and `hydo/`.

## The short answers

- Ballista 56.0.0 kept both promises in every run: 110 explored schedules and 12 runs by hand. No
  query returned a wrong or partial answer, and every job that the scheduler accepted ended
  after the heal. No candidate for a report came out of it.
- A query whose executor is killed waits for the scheduler's executor timeout, 180 s by default,
  before its tasks run elsewhere. With the timeout at 20 s, a query on a paused executor took
  20.9 s and returned its right answer.
- `hydo onboard --auto` stopped at its first step: the Compose file's images are not on Docker Hub,
  and a query engine has no place for `hydo-drive` to write and read back. Open item 259 has the
  gaps.

## The version

Ballista 56.0.0 (tag `56.0.0`, commit `40a6197a`, 2026-11-25) is the newest release. Its images are
`ghcr.io/apache/datafusion-ballista-scheduler:56.0.0` and `-executor:56.0.0`, for linux/amd64 only.
main was at `8e1c1657` (2026-12-16). The client is built with the crate `ballista` 56.0.0 from
crates.io.

## The promises

- A query either returns its right answer or fails with an error. It never returns a wrong or a
  partial answer.
- A job that the scheduler accepted ends: it completes or it fails. A client that waits for a job
  gets an answer or an error.

Ballista's FAQ (`docs/source/user-guide/faq.md`) says that the staged model, the default, lets a
lost executor cost a few re-run tasks instead of the whole query. The project's own fault harness
(`chaos-testing/` in the repository) tests the same promises with real processes, and its README
lists the bugs it found (issues 2027, 2028, 2029 and 2226).

## The project

The repository's `docker-compose.yml` runs one scheduler, two executors (`deploy.replicas: 2`),
and a benchmark client. `hydo/hydo.yaml` runs the scheduler and two executors, `exec1` and
`exec2`, from the release's images, each in its own network namespace. The data set is in
`/data/t` on the data disk, mounted at the same path in every service, as a shared file system
would be. Each executor's work directory, where it writes shuffle files, is a file system of its
own. The services are started again when they stop, as an orchestrator does. The manifest's header
lists every change from the import.

## The first try: `hydo onboard --auto`

`hydo onboard --auto --seeds 1-20` ran in a clone of the tag `56.0.0` on the bare-metal machine. It
imported the Compose file's 3 services in 2 s and stopped at its first step:

```
hydo: auto: no service has an API that hydo-drive can write to by itself (no Redis-compatible
store, no SQL database, no NATS, S3 or Kafka, no known web app, no OpenAPI description and no
write route that the scan reads).
```

What the import met:

- The Compose file names `apache/datafusion-ballista-scheduler:latest` and two other images on
  Docker Hub. Docker Hub has no tag `latest` for them (`HTTP 404`). The project publishes its
  release images on ghcr.io, with the release's version as the tag. The import fell back to a
  local build of the Dockerfiles, and the machine has no Docker.
- `deploy.replicas: 2` of the executor became one instance, with a warning.
- The executor's `limits.memory: 12G` made the import ask for 13,056 MiB, and it set the guest's
  RAM to its largest value, 8,192 MiB.
- The scheduler serves an OpenAPI description at `/api/openapi.json` while it runs, and the
  repository holds none as a file, so the scan found no route.
- A query engine reads data and answers queries. The plan of `hydo-drive` needs a place to write
  items and read them back, which a query engine does not have.

## The workload

`client/` is `bq`, a Rust program built with the crate `ballista` 56.0.0, the project's own
client. `bq setup` writes the data set as CSV files: a table `fact` of 1,200,000 rows in 8 files
and a table `dims` of 13 rows. Every value is a function of the row's number, so `bq` computes
each query's right answer itself. The five queries are:

| query | what it does |
|---|---|
| q1 | a `GROUP BY` of 97 groups with `count`, `sum`, `min` and `max` |
| q2 | a join of `fact` and `dims`, a filter, and a `GROUP BY` |
| q3 | a filter, an `ORDER BY` of two keys, and a `LIMIT` of 40 |
| q4 | `count(*)`, `sum` and `count(DISTINCT ...)` over the whole table |
| q5 | a join of `fact` with itself on `a.id = b.id + 1`, and a `GROUP BY` |

The commands:

- `first_settle` writes the data set and waits for both executors and a first right answer.
- `parallel_driver_query` runs one query, picked by `HYDO_SEED`, with a job name of its own. It
  exits 100, a violation, when the answer differs from the right one. An error is allowed. While
  the query runs, `bq` reads the scheduler's job list (`/api/jobs`) every 100 ms and writes the
  event `bq.job_running` when its job first runs. A query can have no answer after 150 s. Then
  `bq` looks up its job. A job that the scheduler accepted and then forgot, or ended, is a
  violation. A job that still runs is allowed.
- `checks/eventually_jobs` holds when every job in the scheduler's list has ended, within 420 s
  after the heal.
- `checks/final_query` runs each query once after the faults, and each must return its right
  answer.

## Without faults, and the regressions

The runs without faults returned the right answer to all 30 queries. On the final manifest's image
they gave `372089ef579e8046` twice. Each query took 0.5 s to 1.3 s of guest time.

`hydo/regressions/` holds two schedules, each with `# expect: ok`:

- `scheduler-killed-while-a-job-runs.schedule`: the scheduler is killed 50 ms after a job first
  runs. The running query failed with `h2 protocol error: error reading a body from
  connection`, the next 19 queries failed to connect until the heal, and after the heal all five
  queries returned their right answers.
- `executor-killed-while-a-job-runs.schedule`: `exec1` is killed 50 ms after a job first runs. The
  job stayed `Running` past the query's 150 s, because the scheduler notices a dead executor only
  after `--executor-timeout-seconds` (180 s by default). It ended after the heal.

`hydo repro --regressions` on the final manifest's image printed `2 of 2 regressions as
expected`, with `58c11527c59dc3df` for the executor's kill and `0db6c53d9fb2ab44` for the
scheduler's. The runs of the earlier image gave the same outcomes.

## The explorations

Every exploration ran on hvx with one worker. A schedule takes about 37 s. The first three ran on
an earlier image of this manifest. Its `first_settle` did not sync the data set. Its faults did
not list `cut`, the power cut of the whole guest. The fourth ran on the final manifest.

| exploration | schedules | wrong answers | jobs not ended | right answers | errors | no answer in 150 s |
|---|---|---|---|---|---|---|
| `--strategy process --seeds 1-20` | 20 | 0 | 0 | 550 | 46 | 4 |
| `--reactive fault --react-events bq.job_running --seeds 1-30` | 30 | 0 | 0 | 836 | 56 | 8 |
| `--strategy random --new-faults --seeds 1-30` | 30 | 0 | 0 | 871 | 28 | 1 |
| the same on the final manifest's image with `--set executor_timeout=20 --set heartbeat=5` | 30 | 0 | 0 | 653 | 24 | 0 |

The first exploration drew kills, pauses, losses on links, one-way faults, and clock steps of up
to 30 days back and 300 s forward. The second added 16 reactions at the event `bq.job_running`.
They were kills, stops of 30 s, and power losses of one service, 0 to 5,000 ms after a job first
ran. 9 of them were power losses. The third drew pauses that start inside a step (`P=exec2@7~489:18312`),
7 of them while a query was in flight. The fourth had the power cut of the whole guest in its faults: 11 of its
schedules cut the power, and the checks held in the recovery boot. The errors were refused connections while the scheduler was
down, `Timeout expired` while a link lost packets, and broken streams of a killed process. A query
without an answer in 150 s always had a job that the scheduler still ran. The check
`eventually_jobs` held in every run; its slowest run ended its last job 270 s after the heal.

## A pause past the executor timeout

A user's distributed query engine lost queries for good when a worker came back after a pause
longer than its failure detector's timeout (Milestone 330 of hydo's history). Ballista's
defaults wait 180 s, longer than a run, so the image `--set executor_timeout=20 --set heartbeat=5`
runs the scheduler with `--executor-timeout-seconds 20` and the executors with
`--executor-heartbeat-interval-seconds 5`. The schedule `disk=none | run P=exec1@6+20` pauses
`exec1` for 20 rounds:

| schedule | verdict | fingerprint |
|---|---|---|
| `disk=none \| run P=exec1@6+20` | OK; the query in flight took 20,902 ms and returned its right answer, and the 29 others returned theirs | `10876bc84b5e19ce` |
| `disk=none \| run` | OK | `af7a3ee6c6ff06a3` |

## What held, and why

The scheduler keeps its jobs in memory. A killed scheduler loses them, and its restarted process
answers a status request for an unknown job with no status
(`ballista/scheduler/src/cluster/memory.rs:422-441`, the same lines on main). The client's loop
treats no status as a job that is still starting, and polls again every 50 ms
(`ballista/core/src/execution_plans/distributed_query.rs:947-953` at the tag). So a client whose
scheduler came back between two polls would wait without end. No run reached that: while the
scheduler is down, the next poll fails at once with a transport error, and the client returns it. A
restart within one 50 ms poll is not a fault that a real deployment makes, so this is not a
candidate.

A killed executor's work is found again by its heartbeat timeout or by a failed fetch of its
shuffle files. Both paths recovered in every run, and the project's own fault harness
(`chaos-testing/`) has tests of both since issues 2027 and 2226.

## The duplicate searches

The searches covered Ballista's open issues and the findings of `chaos-testing/README.md`. None
of them reports a wrong answer under faults. These issues are near the faults of this page:

- 2856: a job hangs after executors are killed by the out-of-memory killer.
- 2539: a job hangs after an executor is lost under adaptive execution.
- 2029 and 2226: every executor killed; both fixed.
- 2027: a failed fetch of shuffle files loses its error type.
- 2349: the epic for a scheduler that survives a restart.

## What hydo lacked

Open item 259 has each gap. The ones of this example:

- `--auto` stopped at its first step. The Compose file names Docker Hub images that do not exist.
  `deploy.replicas: 2` became one executor. The scheduler's OpenAPI description exists only at
  run time, and `hydo-drive` has no resource for a query engine.
- The client is a Rust program of the project's own crate. Its static build took 13 minutes on
  the bare-metal machine, and the program is 112 MB.
