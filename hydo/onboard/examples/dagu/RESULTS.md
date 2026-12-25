# Dagu under hydo

Dagu (github.com/dagu-org/dagu) is a workflow engine in Go. A workflow is a DAG in YAML, and
each step of a run is a child process of Dagu. Runs wait in a queue, and a step can retry on
failure. This example runs Dagu's all-in-one process (`dagu start-all` under `tini`) in one
guest. The promises under test: every run that the enqueue API acknowledged ends, its step runs at
most once, and a step's retries stay within its `retry_policy`.

## The short answers

- **What was found?** No bug to report in 80 schedules. Two small effects:
  - An enqueue with a `dagRunId` that exists answers 500 `internal_error`, where the API
    description gives 409 for a conflict.
  - After a kill of Dagu together with a backward clock step of one day, queued runs wait minutes
    longer: the zombie detector needs 3 stale observations, 45 s apart. Nothing is lost.
- **Where does the folder come from?** `hydo onboard --auto` imported `compose/docker-compose.yml`
  in bug campaign Y. Its plan signed in through `POST /api/v1/auth/login`, which basic
  authentication does not serve, so the campaign wrote the test client `dgc` (`hydo-client/`) by
  hand.

## The version

Dagu 2.31.1, the newest release (tag `v2.31.1`). The image is `ghcr.io/dagucloud/dagu:2.31.1`,
pinned in `hydo-compose.lock.json`. `compose/docker-compose.yml` is Dagu's documented minimal
Compose file (`deploy/docker/compose.minimal.yaml`) with basic authentication and without the
Docker socket.

## The workload and the checks

- `first_dgc_init` writes two DAGs into Dagu's DAG folder and runs one trial run.
  - `job`: one step that waits 2 s, then appends one line to an effects file and syncs it.
    `max_active_runs: 2`.
  - `flaky`: one step that appends one line and fails, with `retry_policy` limit 2.
- `parallel_driver_enqueue` enqueues one `job` run with its own `dagRunId`.
  `parallel_driver_enqueue_flaky` enqueues one `flaky` run in one command of four.
- The messages check `runs` reads back each acknowledged `job` run: it must end (succeeded, or
  failed or aborted when a fault ended it), and its step must write at most one line
  (`effects: at-most-one`).
- `checks/final_retry_limit` fails when a `flaky` run tries more than 3 times, or has not ended
  45 s into the check.

Build the client with `sh build.sh` (Go 1.22 or newer) before `hydo build`.

## How to run it

Run these commands in a clone of Dagu at the tag `v2.31.1`, with hydo 0.15.0 installed:

```sh
cp -r <hydo checkout>/hydo/onboard/examples/dagu/. .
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
| `--seeds 1-20` | 7 | 4 with `disk=ioerr`; 2 with `disk=lying`; 1 kill with a backward clock step of one day (seed 13) |
| `--seeds 21-40` | 7 | 4 with `disk=lying`; 2 with `disk=ioerr`; 1 power cut that ended `ERROR` (seed 23) |
| `--seeds 41-80 --new-faults` | 8 | 5 with `disk=lying`; 3 with `disk=ioerr` |

Every power cut with a writable disk passed, because Dagu syncs its files before it answers. Pauses,
network faults and clock steps of up to one year in either direction passed too. `disk=ioerr`
makes the data disk return I/O errors, and `disk=lying` drops writes that the disk acknowledged.

Seed 23 ended `ERROR check runs.one-effect could not be evaluated`. Its only `job` enqueue got no
answer before the power cut, and the client had not synced that id to its journal, so the
read-back had no id to read. The same cut without the other faults, `disk=cut dseed=0 | run C=3
W=3cab7453,p1,q1,r150`, gave OK `9b77b7a81ca52a31` twice.

## The kill with a clock step

Each schedule ran twice and gave the same fingerprint both times:

| schedule (all with `W=6311ab23,p4,q2,r300`) | result | fingerprint |
|---|---|---|
| `disk=none dseed=0 \| run K=dagu@14+4 P=dagu@8~252:4834 T=4:-86400` | flaky runs still queued or running 45 s into the check | `a28f8c643489d69b` |
| `disk=none dseed=0 \| run T=4:-86400` | OK | `95f6b946c7dec358` |
| `disk=none dseed=0 \| run T=4:-300` | OK | `eeaf3108c954300e` |
| `disk=none dseed=0 \| run T=4:-30` | OK | `d99eee77d4baf1ac` |
| `disk=none dseed=0 \| run K=dagu@14+4` | OK | `021001ef2608bc8d` |

Dagu's log shows `Proc entry appears stale, waiting for threshold ... stale_count=2 threshold=3`
for the killed run. The zombie detector runs every 45 s and marks the run failed at the third
observation, and only then does the queue go on. Every `job` run ended, and no step ran twice.

## Outside hydo

`native/probe.sh` runs the Compose setup on Docker. After `docker compose kill -s KILL` with ten
runs enqueued, the queue waited 86 s, because Dagu counts a killed run's process file as alive for 90 s
(`internal/persis/file/proc/store.go`, line 115). Then the killed run ended failed, the nine others
succeeded once each, and the `flaky` runs ended failed within their 3 tries.
