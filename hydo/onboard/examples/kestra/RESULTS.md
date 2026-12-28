# Kestra under hydo

Kestra (github.com/kestra-io/kestra) is a workflow engine in Java. A flow can set a concurrency
limit: with `behavior: QUEUE`, an execution past the limit waits in the state `QUEUED` until a
running one ends. This example runs Kestra's standalone server with its repository and queue on
PostgreSQL, and one HTTP receiver that the flow's tasks call. The promises under test:

- every acknowledged execution ends and its tasks run,
- no more executions run at once than the limit of 1,
- a new execution still starts after the faults.

## The short answers

- **What was found?** No bug. After a kill of Kestra or a power cut, Kestra resumes the running
  executions after minutes, and the queued ones wait until then. A check that waited 60 s plus
  3 s per execution failed in 12 of seeds 1 to 40; the same schedules pass with a wait of 900 s.
- **Where does the folder come from?** Bug campaign AA wrote it by hand: `hydo compose` imports
  `compose/docker-compose.yml`, and `mkhydo.py` adds the client, the readiness check, and the
  workload of `hydo/tail.yaml`.

## The version

Kestra 2.1.2, the newest release, in the image without plugins
(`kestra/kestra:v2.1.2-no-plugins`; the flow uses only the core tasks), and PostgreSQL 17.6.
Basic authentication is on. The service has `writable: overlay`, because the entrypoint writes
`/app/confs/application.yml` from `KESTRA_CONFIGURATION`.

## The workload and the checks

- `first_kec_init` creates the flow `aa.lim`: `concurrency: {limit: 1, behavior: QUEUE}`, a call of
  the receiver, a sleep of 1 s, and a second call. Each call retries up to 10 times.
- `parallel_driver_exec` starts one execution (`POST /api/v1/main/executions/aa/lim`).
- `checks/final_execs` (`kec check`) waits up to 900 s for every acknowledged execution, then for
  every other execution of the flow. Then it starts one more execution and waits 90 s for it.
- The check fails when an acknowledged execution is missing or has not ended, or when a successful
  one lacks a call of the receiver. It also fails when two executions ran at once by the
  receiver's clock, or when the new execution does not end.

## How to run it

Run these commands in a clone of Kestra at the tag `v2.1.2`, with hydo 0.15.1 installed:

```sh
cp -r <hydo checkout>/hydo/onboard/examples/kestra/. .
cp -r compose/. .
sh build.sh
sh hydo/fetch-images.sh
hydo build hydo/hydo.yaml
hydo explore --seeds 1-20
```

## The explorations

All ran on GitHub's KVM runners with the published hydo 0.15.1 Linux release, installed with
`install.sh --no-module`. Seeds 1 to 40 ran with the first check, which waited 60 s plus 3 s per
execution. The exploration stopped at its limit of 15000 s, after all 40 seeds.

| seeds 1 to 40 | class |
|---|---|
| ioerr 1, 8, 9, 19, 29, 34; lying 7, 12, 24, 28, 31, 32 | expected disk faults |
| 4, 13, 17, 21 and honest cuts 11, 18, 20, 22, 23, 26, 35, 37: executions not ended, the new one `QUEUED` | slow recovery after a kill, a power cut, or a database restart |

| seeds 41 to 80, `--new-faults`, and 1 to 20 with `--vcpus 4 --turns` | class |
|---|---|
| ioerr 46, 54, 70; lying 41, 51, 53, 60, 63, 75 (41 to 80); ioerr 1, 8, 9, 19; lying 7, 12 (1 to 20) | expected disk faults |
| 48 (`K=kestra@2+4 N=kestra@17-19:delay,143ms P=kestra@15+1`), cuts 42, 43, 49, 59, 76, 80 (41 to 80); 4, 13, cuts 11, 18, 20 (1 to 20) | the same slow recovery |
| 14 with 4 vCPUs (`P=rcv@5~489:18312`): `ERROR check: SPIN (guest loops without exits; run invalid)` | a busy loop that hydo's run cannot follow, not a verdict on Kestra |

These two ranges ran with the first check too.

The check with a wait of 900 s ran five of these schedules twice each:

| schedule | verdict | fingerprint |
|---|---|---|
| `disk=none dseed=0 \| run W=be5dd88a,p1,q1,r300` | OK | `5a09b0920ca93c7b` |
| `disk=none dseed=0 \| run K=postgres@3+2 W=ddb740e7,p1,q1,r150` | OK | `c26c4e60733225c6` |
| `disk=none dseed=0 \| run K=postgres@12+3 N=rcv@5-8:delay,20ms,reorder,33% P=postgres@1+3 W=219dc827,p2,q1,r600` | OK | `2eedead7e05007ef` |
| `disk=none dseed=0 \| run K=kestra@7+2 N=postgres@17-20:corrupt,8% W=be5dd88a,p1,q1,r300` | OK | `1fdc675a4b237124` |
| `disk=cut dseed=0 \| run C=8 P=kestra@1~176:24188 W=d6d260d0,p3,q1,r300` | OK | `5fb5d47eaa265ddc` |

## Without hydo

- `native/phases.sh` starts executions for 30 s, puts one fault in at 10 s, and then waits until
  every execution ended. The faults are three kills of Kestra, a graceful stop, a pause of
  PostgreSQL for 25 s, a restart and a kill of PostgreSQL. On a GitHub `ubuntu-24.04` runner,
  Kestra's counter of running executions was 0 after every fault, and every execution ended
  `SUCCESS`. After the first kill, the executions took 366 s to end.
- `native/probe.sh` puts all these faults in during one load of four clients. Its 90 s wait for
  the new execution was too short for the backlog of executions whose start was not acknowledged.
