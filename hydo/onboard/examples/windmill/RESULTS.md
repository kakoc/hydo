# Windmill under hydo: scripts and jobs queued in PostgreSQL

Windmill (github.com/windmill-labs/windmill) is a platform that runs scripts and workflows as
jobs. A user saves a script, and each run of it is a job: the server puts the job into a queue in
PostgreSQL, a worker takes it, runs the script and records the result. This example runs Windmill
as its `docker-compose.yml` and `.env` deploy it, with one worker, in one guest of hvx on the
bare-metal machine, and looks for bugs that nobody reported.

## The short answers

- **What was found?** No new bug. Every failure of the exploration came after a step of the
  clock back, and its harm ends when the clock catches up (section "The explorations").
- **What held?** Every acknowledged job ran to its end once under power cuts, kills of
  PostgreSQL, the server and the worker, pauses and network faults.
- **How far did `hydo onboard --auto` get?** Step 3 of 5, in 4 minutes 16 seconds: the disk for
  all seven services would be 14,913 MiB, and hvx maps 4,096 MiB (section "How far `hydo onboard
  --auto` got").
- **What did hydo lack?** A way to fit an image that alone is larger than hvx's disk, and a plan
  for Windmill's jobs (section "What hydo lacked").

## The version

The `.env` names the image `ghcr.io/windmill-labs/windmill:main`. The example pins the image of
2026-12-17 (linux/amd64
`sha256:20691ebf686bcbcc67a54aa60dfb42e79d4069e2ac5e36bc47bdc61494f9381d`), whose label
`org.opencontainers.image.revision` is `90d32652`, the head of `main` on that day. The newest
release is 1.911.0 (`1f67746`). The source was read at both.

## The promises

- A job that the server acknowledged (a `201` answer with the job's id) runs.
- It runs to its end once, and Windmill's record of it says that it succeeded.

## The services

Only `db` (PostgreSQL 18), `windmill_server` and one `windmill_worker` run:

- `windmill_extra` holds the editor's language server and debugger, and its image is 2.5 GB.
- `windmill_indexer` has `deploy.replicas: 0`, so Docker does not start it.
- `caddy` is the proxy in front of the server; the client talks to the server.
- `windmill_worker_native` runs only native jobs, and the workload has none.

The image's tree is 4,133 MiB. The services' `drop:` lists leave out what a bash script does not
need: the runtimes of Python, Go, Bun and PowerShell, the AWS and Kubernetes tools, a coding
assistant, compilers' files, and the dependency caches. The two services share one tree.

## The workload

The test client `wmc` (`client/`, Go, standard library only) speaks Windmill's REST API.
`first_init` signs in as the first superadmin (`admin@windmill.dev`, whose password the
documentation gives) and saves the bash script `u/admin/hydo_run` in the workspace `admins`. The
script appends a line `start <job id> <key>` to a file, sleeps one second, appends `end <job id>
<key>`, and syncs the file after each line. The worker mounts the file's folder from the data
disk at `/hydo-runs`. Each command `parallel_driver_job` queues one to three jobs of the script
with `POST /api/w/admins/jobs/run/p/u/admin/hydo_run`, and waits up to 60 s for each to end, as a
user that waits for the result does.

## The checks

- `writes` (a messages check with `acked_outcome`): `wmc readback` waits up to 300 s for every
  acknowledged job to end. It reads each job's record (`GET /api/w/admins/jobs_u/get/<id>`) and
  counts the job's `end` lines in the file. A job holds its value when its record says that it
  succeeded and its script ran to the end once. A job that ran to the end twice is a duplicate.
- `eventually_serves`: within 300 s of the heal, a new job runs to its end.

## Without faults

`disk=none | run` passed: 46 commands, 84 acknowledged jobs, each run once and recorded as a
success (`fp=7cb9c9e28a93740d`).

## The explorations

The blind exploration (20 seeds of the process strategy, one worker, 24 minutes, 41 s a run)
failed 5 schedules, each after a step of the clock back (`T=<step>:-<seconds>`, from 1 hour to 30
days). Each gave the same fingerprint when it ran again. The schedules without such a step passed,
among them 7 power cuts, kills of PostgreSQL (5) and of the server (4), and graceful stops of the
worker (2).

- After the step, every `POST .../jobs/run/...` answered `500 Failed to insert audit log ... no
  partition of relation "audit_partitioned" found for row`, and `eventually_serves` failed. The
  audit table has one partition for each day, from the day of the install to 3 days ahead
  (`backend/migrations/20260311100000_audit_partitioning.up.sql`; `backend/src/monitor.rs:8308`
  and `8321`). The server makes the missing partitions at its start and then once an hour
  (`backend/src/monitor.rs:667-672` and `4726-4731`). So on an install younger than the step,
  each run of a job fails for up to an hour, or until the server starts again. The runs start
  at midnight, so a step of one hour reaches the day before the install.
- In seed 18, a job that the server acknowledged just before a step of 30 days back did not run
  within the read-back's 300 s. A worker takes only jobs with `scheduled_for <= now()`
  (`backend/windmill-common/src/worker.rs:1055`), and the job's time was ahead of the clock
  after the step.

Neither lasts longer than the step: the job runs when the clock comes back to its time, and
the audit table works again when the server makes the day's partition. They are not
candidates, because a large step back on a young install is rare.

The blind exploration drew no kill of the worker. An aimed grid killed the worker (SIGKILL)
0 to 1,500 ms after the server acknowledged the first job, in steps of 150 ms (`hydo explore
--reactive-at wm.job_acked --react-actions kill-now-windmill_worker`, 11 of the grid's 21
schedules; it was stopped there, at 2.5 minutes a schedule). All passed: each acknowledged job
ran to its end once, and its record said that it succeeded.

## How far `hydo onboard --auto` got

`hydo onboard --auto` ran in a copy of the tag `v1.911.0`, with the repository's
`docker-compose.yml` and `.env`. It imported seven services and put the server and the three
kinds of worker into one group. It stopped at step 3 of 5, 4 minutes 16 seconds after the start:

| step | what happened | time |
|---|---|---|
| 1, the client | `db` got `hydo-sql`'s workloads. The server got the OpenAPI description's `POST /settings/email_domain_test`, a settings route. The workers, the extra services and the proxy got no resource. | under 1 s |
| 2, the images | Four images by digest: `windmill:main` (1.8 GB), `windmill-extra` (2.5 GB), `caddy-l4` and `postgres:18`. | 90 s |
| 3, the build | The build refused the disk: the root of 12,864 MiB (the tree of `windmill:main` 4,133 MiB, `windmill_extra` 5,142 MiB) and the data disk of 2,048 MiB are more than the 4,096 MiB that hvx maps. | 91 s |

## What hydo lacked

- The image `windmill:main` alone is larger than hvx's disk. `--auto` changes the data disk and
  the root's ratio when the disk is too large, and here neither helps. It does not leave out the
  optional services or propose `drop:` lists.
- The import starts a service whose `deploy.replicas` is 0, which Docker does not start.
- The plan writer took a settings route of the OpenAPI description. Windmill's jobs need a
  script, which a signed-in user saves first, and the run of a saved script.

## Summary

Windmill (`windmill:main` of 2026-12-17; Milestone 438, tentative number):
`hydo/onboard/examples/windmill` (RESULTS.md). PostgreSQL, the server and one worker, with `drop:`
lists that fit the image into hvx's disk. A Go client saves a bash script that writes its start
and its end to the data disk, queues its jobs, and counts each job's runs. No new bug: kills of
the worker, power cuts and network faults left every acknowledged job run to its end once. A
step of the clock back on a young install makes every run of a job fail until the server makes
the day's audit partition. Open item 248 has what `hydo onboard --auto` lacked.
