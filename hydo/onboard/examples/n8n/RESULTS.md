# n8n under hydo: webhook workflows with PostgreSQL

n8n (github.com/n8n-io/n8n) is a workflow automation platform. A workflow is a graph of nodes
that a trigger starts, for example a webhook call. n8n saves every execution of a workflow in its
database, and a Wait node parks an execution there until its time comes. This example runs n8n
with PostgreSQL from the official images in one guest of hvx on the bare-metal machine, and looks
for bugs that nobody reported.

## The short answers

- **What was found?** One candidate, posted as
  [n8n-io/n8n#45828](https://github.com/n8n-io/n8n/issues/45828). **New: a restart of PostgreSQL leaves
  acknowledged executions "running" for good.** An asynchronous webhook answers "Workflow was
  started" once n8n created the execution. When PostgreSQL restarts for about a second while such
  an execution reaches its Wait node, n8n's save of the execution as waiting fails. n8n tries the
  save once more, logs `There was a problem running hook "workflowExecuteAfter"`, and drops the
  run. The execution stays `running` in the executions list: it never resumes, never ends, and
  never fails where the user sees it, while n8n serves new calls. Only a restart of n8n closes it,
  as crashed (`regressions/executions-left-running-after-a-database-restart.schedule`).
- **What held?** Every synchronous call that n8n answered had its effect, and no call took effect
  twice. Every asynchronous call ended with its effect or as a failed execution under kills and
  pauses of n8n, pauses of PostgreSQL, network faults between them, and power cuts of the whole
  guest. Waits parked in the database resumed after a restart of n8n.
- **What did hydo lack?** hydo-build 0.9.0 cannot read the zstd layers of n8n's image, and its
  restart after a fault does not follow `restart: always` (section "What hydo lacked").

## The version

n8n 2.49.9, the newest stable release on 2026-11-30 (tag `n8n@2.49.9`, commit `a201f1a`), from
the official image `n8nio/n8n:2.49.9` (amd64
`sha256:928aece384343f401b41254deb749773ac0eae50a2b9cbd54b130833746d0894`), with PostgreSQL 16.16
from the official image `postgres:16.16`. The runs used the released hydo 0.9.0 on hvx.

## The promises

Unconfirmed by the owner; taken from n8n's documentation of the Webhook node, the Wait node and
the executions list:

- A webhook that responds "When Last Node Finishes" answers after the workflow ran, so an answer
  200 means that the workflow's last node ran.
- A webhook that responds "Immediately" answers when n8n has created the execution. That
  execution then appears in the executions list, and it ends: with success, or as failed (error,
  crashed or canceled), visible to the user.
- A Wait node keeps the execution in the database, and n8n resumes it at its time, also after a
  restart.
- n8n marks an execution that a crash interrupted as crashed when it starts again.

## The project

`../docker-compose.yaml` has the shape of n8n's own Docker Compose setup with PostgreSQL
(n8n-io/n8n-hosting, "withPostgres"): one n8n main in the regular execution mode, its database in
PostgreSQL, and n8n's files in a volume of their own. `hydo compose` imported it. The changes are
listed at the top of `hydo/hydo.yaml`:

- each service's data directory is an ext4 file system of its own (`storage:`), the target of
  `L=`; PostgreSQL's `PGDATA` is a directory below that file system's root;
- n8n starts through `hydo/n8n/start.sh`, which imports the test's two workflows and their
  credential once and publishes the workflows, as a user does in the editor;
- n8n's root is writable, as a container's is, because n8n writes its static assets into
  `/home/node/.cache` at every start;
- the readiness check asks n8n's `/healthz/readiness` with the test client;
- telemetry, version notifications and templates are off: the guest has no network.

The image `n8nio/n8n:2.49.9` has zstd-compressed layers, which hydo-build 0.9.0 cannot read.
`hydo/fetch-images.sh` makes them plain with `hydo/unzstd-layers.sh` (see "What hydo lacked").
The guest has 3,072 MiB.

## The workload

The two workflows (`hydo/n8n/workflows.json`) insert one row with the call's id into the table
`effects` of the database, through a Postgres node with an imported credential:

- `hydo sync`: a Webhook that responds when the last node finishes, then the insert;
- `hydo async`: a Webhook that responds immediately, then a Wait node of 2, 20 or 75 s (the
  seed picks), then the insert.

The test client `n8c` (`../client`, Go, net/http, one request per command, no retries) calls them:
`parallel_driver_sync` and `parallel_driver_async`, each with an id `q<cmd>z` of its own. An
answer 200 acknowledges a call, and a 404 (the webhook is not registered, so n8n started
nothing) fails it. Every other answer, a timeout and no answer leave its outcome unknown. The
client reads the executions and the effects with `psql` in the PostgreSQL image.

## The checks

- `calls` (a messages check with `acked_outcome`): the read-back waits until n8n is ready and no
  execution is new, running or waiting (up to 300 s). An acknowledged sync call must have its
  effect. An acknowledged async call must have its effect, or an execution that ended as error,
  crashed or canceled. A call that n8n refused must have no effect.
- `final_once`: no call's workflow inserted its row twice.
- `eventually_settled`: within 300 s of the heal, no execution is new, running or unknown, and no
  waiting execution is more than 90 s past its time (n8n looks for due waits every 60 s).
- `eventually_serves`: within 180 s of the heal, a sync call is answered 200.

## Without faults, and the regressions

`disk=none | run` passed twice with one fingerprint on the final build (`fp=8c0d53c7e00e9baf`),
and twice on the build of the first client (`fp=b317e58be21ae6f4`). 81 calls ran and were judged
in each.

| regression | finding | verdict | fingerprint on the final build |
|---|---|---|---|
| `executions-left-running-after-a-database-restart.schedule` | 1 | VIOLATION `[settled]` | `10774881f8aeb5bb`, twice |

## What was found

### 1. New: a restart of PostgreSQL leaves acknowledged executions "running" for good

`disk=none | run K=postgres@10+1`: PostgreSQL is killed before step 10 and started again before
step 11. Two asynchronous calls, `q17z` and `q18z` with a wait of 2 s, were answered "Workflow was
started" just before. 300 s after the heal their executions are still `running`: the run ended
`VIOLATION [settled] ... 2 executions have not ended (id status waitTill cid): 19 running - q17z;
21 running - q18z` twice with `fp=13e296e16e8ac47d` (twice `fp=10774881f8aeb5bb` on the final
build), and `calls.acked-outcome` named both calls
as acknowledged without an effect. A restart of 3 steps (`K=postgres@10+3`) gave the same, twice
`fp=88d8cc7bde011c23`. The rows at the end, read with `hydo inspect`: status `running`, no
`waitTill`, no `stoppedAt`. The execution of `q16z`, whose wait of 75 s had been saved just before
the kill, resumed and ended `success`. n8n's log at the kill: `Postgres pool client error:
terminating connection due to unexpected postmaster exit`, then twice `There was a problem running
hook "workflowExecuteAfter" Error: connect ECONNREFUSED 10.89.0.11:5432`.

Contrasts: the same calls without faults pass twice (`fp=b317e58be21ae6f4`). A kill of n8n
(`K=n8n@10+3`) passes, because n8n's startup recovery marks the interrupted executions crashed. A
pause of PostgreSQL for 8 steps (`P=postgres@10+8`) passes: the queries wait instead of failing. A
power cut of the guest (`disk=cut | run C=20`) passes, because n8n starts again. A power loss of
PostgreSQL's file system (`L=postgres@10+3:strict`) left four executions running.

The cause, in n8n 2.49.9 and on `master` at `e84914bc0a`:

- A time-interval Wait puts the execution to wait (`packages/nodes-base/nodes/Wait/Wait.node.ts`,
  lines 579 and 595), and the run ends with `waitTill` set.
- The regular mode's `workflowExecuteAfter` handler saves the outcome once with
  `saveExecutionOutcome` (`packages/cli/src/execution-lifecycle/execution-lifecycle-hooks.ts`,
  lines 683 to 870, the save at line 849). A database error throws out of the hook.
- The success path runs the hook (`packages/core/src/execution-engine/workflow-execute.ts`, line
  3065). When it throws, the `.catch` at lines 2874 to 2897 runs the same hook once more and
  swallows its error with `console.error`. Nothing marks the execution failed, and the run is gone
  from memory.
- Only the startup recovery closes unfinished executions
  (`packages/cli/src/eventbus/message-event-bus/message-event-bus.ts`, lines 280 to 376,
  `findUnfinishedIds`). A running n8n has no sweep for them, and the wait tracker looks only for
  status `waiting`.

Found blind too: seeds 4, 9, 16 and 18 of the first exploration, each with a kill or a power loss
of PostgreSQL.

### Not bugs

- **A Wait after a clock step back.** n8n stores a wait's end as a wall-clock time, so a step back
  of 300 s delays a Wait of 75 s by 300 s, and a step back of 30 days by 30 days
  (`disk=none | run T=12:-300`). Seeds 3, 5, 7, 13 and 15 of the first exploration stepped the
  clock back by an hour to 30 days, and the first client judged the parked executions lost. The
  client now leaves an execution that still waits undecided, and `eventually_settled` judges a
  wait more than 90 s past its time.
- **n8n's start while PostgreSQL is down (seeds 30 and 32 of the second exploration).** A power
  loss of n8n (`L=n8n@28+1`) while PostgreSQL was killed (`K=postgres@28+2`): n8n started again
  at step 29, found no database (`connect ECONNREFUSED 10.89.0.11:5432`) and exited with status 1.
  Under Docker, `restart: always` starts it again until the database answers. hydo's restart
  after a fault starts the service once, so the run ended `ERROR n8n restart failed (after its
  power loss)` (section "What hydo lacked").

## The duplicate searches

`gh search issues` in n8n-io/n8n on 2026-11-30, with 30 queries, among them "stuck running",
"status running", "executions running forever", "wait node never resumes", "zombie executions",
"There was a problem running hook", "execution stays running", "Connection terminated",
"Database ping failed", "postgres failover" and "database restart". Related, not the same: #44265
(open: the pool never recovers after a primary restart; here it recovers at once), #21746
(closed: the same hook's save failed for large binary data, and the issue closed without a
change), #38399 (open: an execution stays running after a response, the "Do not save" setting),
#37040 and #21262 (zombie executions with "Do not save"), #38551, #36886, #28541 and #28664
(other causes of executions that stay running or waits that do not resume).

## The explorations

All with `--strategy process --storage-faults --no-shrink`, one worker, on hvx.

| seeds | build | failures | judged |
|---|---|---|---|
| 1-20 | the first client | 9 | 4 finding 1 (a kill or a power loss of PostgreSQL), 5 the first client's judgement of waits after a clock step back |
| 21-40 | the final client | 5 | 3 finding 1 (seeds 22, 25 and 28), 2 hydo's restart of n8n while PostgreSQL was down (seeds 30 and 32) |

The directed runs: a kill of n8n (`K=n8n@10+3`), a pause of n8n or of PostgreSQL for 8 steps, a
power cut (`disk=cut | run C=20`) and a step back of 300 s. All passed but the step back (see "Not
bugs"). The kills and the power loss of PostgreSQL (`K=postgres@10+1`, `@10+3`, `@25+1`,
`L=postgres@10+3:strict`) all gave finding 1.

## What hydo lacked

- **zstd layers.** `n8nio/n8n:2.49.9` has five zstd-compressed layers, and hydo-build 0.9.0
  stops: "layer ... is zstd-compressed; this build cannot decompress zstd". `hydo/unzstd-layers.sh`
  rewrites the `docker save` archive with those layers uncompressed (their content and the
  image's `diff_ids` stay the same), and `hydo/fetch-images.sh` runs it after the fetch. It handles
  the x86_64 archive only.
- **The restart policy during a restart after a fault.** A service that hydo restarts after `K=`
  or `L=` and whose process exits before its readiness check passes is not started again as its
  `restart:` policy says, as it is at the boot. n8n exits when its database is down at its start,
  so a power loss of n8n while PostgreSQL was down ended two runs with `ERROR n8n restart failed`.
- **The image's root on hvx's disk.** n8n's image unpacks to 1,278 MiB, and hvx maps a disk of at
  most 4,096 MiB for the root, the data disk and the services' own file systems together. The data
  disk had to shrink to 512 MiB and PostgreSQL's file system to 384 MiB.

## Time

About four hours: one and a half for the setup to a clean run (the zstd layers, `PGDATA`, the
writable root, and the read-back's wait for parked executions), two for the directed runs and
the explorations, half an hour for the write-up. A run took 20 to 60 s of engine time; the
build of the image took about 12 minutes, and an exploration of 20 seeds about 30 minutes on one
worker.

## Summary (moved from AGENTS.md)

**n8n with PostgreSQL (M408, tentative number).** n8n 2.49.9 runs with PostgreSQL 16.16 from the
official images in one hvx guest of 3,072 MiB, in `hydo/onboard/examples/n8n` (RESULTS.md),
imported with `hydo compose`. A start script imports two webhook workflows and a Postgres
credential once and publishes them. One workflow answers when its insert ran, the other answers at
once and waits 2, 20 or 75 s before its insert. A Go client calls them, and a messages check with
`acked_outcome` judges each call by its effect or by a failed execution. Other checks: no call
takes effect twice, every execution ends, and n8n answers after the heal. One candidate, not
posted:

- New: a restart of PostgreSQL of about a second leaves acknowledged executions `running` for
  good. Their save as waiting fails, n8n tries it twice and drops the run, and only a restart of
  n8n closes them (`disk=none | run K=postgres@10+1`).

Every call held under kills and pauses of n8n, pauses of PostgreSQL, network faults and power
cuts, in 40 blind schedules.
Open item 213 has what is left.
