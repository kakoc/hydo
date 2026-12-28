# The pg-boss example

pg-boss (github.com/timgit/pg-boss) is a job queue for Node.js on PostgreSQL. This example runs a
small test app on pg-boss 12.43.0 (`app/bga.js`): one API that sends jobs with fixed ids,
and two transactional workers. A transactional worker runs the handler and the job's completion in
one database transaction, and the handler writes its effect row through that transaction. The
promises under test: every acknowledged job completes, and a completed job has exactly one effect
row.

## The short answers

- **What was found?** No bug in 100 schedules (1 to 40, 41 to 80 with `--new-faults`, and 1 to 20
  with 4 vCPUs). The failures were disk faults, clock steps, and two errors of the campaign's own
  client.
- **Where does the folder come from?** Bug campaign AA wrote it by hand, on the pattern of the
  BullMQ example: `hydo compose` imports `compose/docker-compose.yml`, and `mkhydo.py` adds the
  client and the checks of `hydo/tail.yaml`.

## The version

pg-boss 12.43.0, the newest release, bundled with pg 8.23.1 into `bin/bga.js` by `build.sh`.
PostgreSQL 17.6 (`postgres:17.6-alpine`) and Node.js 22.20 (`node:22.20-alpine`).

## The workload and the checks

- The queue `tx` has `retryLimit` 20, `expireInSeconds` 20 and `heartbeatSeconds` 10. Each
  worker runs `work('tx', { transactional: true, localConcurrency: 2 })`.
- `parallel_driver_send` sends one job with the id `00000000-0000-4000-8000-<command id>`. An
  unanswered request goes again with the same id.
- `checks/final_jobs` (`bgc check`) waits up to 300 s. It fails when an acknowledged job is
  missing or not finished, or when a completed job has no effect row. It also fails when a job has
  more than one effect row, or an effect row without its completion.

## How to run it

Run these commands in a clone of pg-boss at the tag `12.43.0`, with hydo 0.15.1 installed:

```sh
cp -r <hydo checkout>/hydo/onboard/examples/pgboss/. .
cp -r compose/. .
sh build.sh
sh hydo/fetch-images.sh
hydo build hydo/hydo.yaml
hydo explore --seeds 1-20
```

## The explorations

All ran on GitHub's KVM runners with the published hydo 0.15.1 Linux release, installed with
`install.sh --no-module`.

| seeds | failures | class |
|---|---|---|
| 1 to 40 | ioerr 1, 8, 9, 19, 29, 34; lying 7, 24, 31 | expected disk faults |
| 1 to 40 | 4 (`K=worker1@3+2 T=16:-86400`), 5 (`T=19:-3600`) | clock steps back |
| 41 to 80, `--new-faults` | ioerr 46, 54, 70; lying 51, 53, 63, 75 | expected disk faults |
| 41 to 80, `--new-faults` | cuts 55 (`T=3:300`, then `C=15`), 76 (`T=5:86400`, then `C=16`) | clock steps forward before a power cut |
| 1 to 20, `--vcpus 4 --turns` | ioerr 1, 8, 9, 19; lying 7; 4 (the clock step back of seed 4) | expected disk faults, a clock step |

- A clock step back leaves jobs waiting for the step's length: pg-boss times the expiration and
  `startAfter` on the database's clock. Seed 4 gave `a8ae90eccac4f4a9` twice, seed 5
  `c775cc8fcb5f7952` twice. Nothing was lost.
- After a forward step and a power cut, the recovery boot's clock is behind the times that the
  step wrote, so the jobs wait for the step's length.
- Seed 7 of the first range and seeds 53, 63 and 75 ended ERROR in the campaign's client. A
  damaged journal line gave an empty job id, which the API refused. The client now skips such lines.

## Without hydo

`native/probe.sh` runs the Compose setup on Docker. It kills each worker, cuts a worker off from
PostgreSQL for 18 s and for 30 s, pauses a worker for 25 s, and pauses and restarts PostgreSQL.
On a GitHub `ubuntu-24.04` runner: 2002 acknowledged jobs, 0 lost, 0 with wrong effect rows.
