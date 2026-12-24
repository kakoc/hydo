# Faktory under hydo

Faktory (github.com/contribsys/faktory) is a background job server written in Go. Applications
push jobs to it, and workers fetch, run, and acknowledge them. It keeps its queues in a Redis
server that it starts as a child process, with RDB snapshots on its data folder. This example runs
its Docker image in production mode in one guest. The promise under test is about delivery: every
job that a `PUSH` got `+OK` for reaches a worker, and an acknowledged job is not delivered again.

## The short answers

- **What was found?** One candidate, not posted (section "A crash of the container"). When the
  Faktory process dies by a kill, every job pushed since Redis's last RDB snapshot is gone after
  the restart.
- **Where does the folder come from?** `hydo onboard --auto` imported `compose/docker-compose.yml`
  in bug campaign X. It knows no driver for Faktory's work protocol, so the campaign wrote the test
  client `fkc` (`hydo-client/`) by hand.

## The version

Faktory 1.10.0, the newest release (tag `v1.10.0`). The image is `contribsys/faktory:1.10.0`,
pinned in `hydo-compose.lock.json`. The source was read at the same tag.
`compose/docker-compose.yml` writes the documented `docker run` command (the wiki's Docker
page: `-e production`, a password, the volume on `/var/lib/faktory`) as one.

## The workload and the checks

- `parallel_driver_push` pushes one job (`PUSH`), with the job id `hydo-job-j<entry>`.
- `parallel_driver_work` fetches one job (`FETCH`), works 2 s, and acknowledges it (`ACK`). One in
  three of these commands takes a job, so that jobs wait in the queue.
- The messages check `jobs` claims `delivery: at-least-once`, `after_ack: no-redelivery` and a
  lease of 60 s (Faktory's shortest reservation). Its drain moves the retries back to the queue
  (`MUTATE`), takes every job left until `INFO` shows none, and then reads back each pushed job.

Build the client with `sh build.sh` (Go 1.22 or newer) before `hydo build`.

## How to run it

Run these commands in a clone of Faktory at the tag `v1.10.0`, with hydo 0.15.0 installed:

```sh
cp -r <hydo checkout>/hydo/onboard/examples/faktory/. .
cp -r compose/. .
sh build.sh
sh hydo/fetch-images.sh
hydo build hydo/hydo.yaml
hydo run "disk=none dseed=0 | run K=faktory@7+1 W=:p1,r300,cparallel_driver_push,0.0.0.646625532"
```

## The explorations

All ran on GitHub's KVM runners with the published hydo 0.15.0 Linux release, installed with
`install.sh --no-module`.

| exploration | failed | the failures |
|---|---|---|
| `--seeds 1-20` | 10 | 3 kills without a disk fault with acknowledged jobs lost; 2 power cuts; 2 with `disk=lying`; 3 with `disk=ioerr` |
| `--seeds 21-40`, an earlier client | 10 | 1 kill without a disk fault with an acknowledged job lost; 5 power cuts; 2 with `disk=lying`; 2 with `disk=ioerr` |

The earlier client's workers took every job at once, so a kill found few jobs in the queue. Every
schedule with a kill and no disk fault lost jobs: 3 of 3 and 1 of 1. One power cut, seed 37, ended
`ERROR check jobs.acked-outcome could not be evaluated`. `disk=ioerr` makes the data disk return I/O
errors, and `disk=lying` drops writes that the disk acknowledged. Neither is a Faktory bug. No
schedule broke `after_ack`: no acknowledged job was delivered again. The power cuts lost jobs, as the
RDB policy allows.

## A crash of the container

**The runs.** The exploration shrank seed 21 to one push and one kill. Each schedule ran twice and
gave the same fingerprint both times:

| schedule (all with `W=:p1,r300,cparallel_driver_push,0.0.0.646625532`: one push) | result | fingerprint |
|---|---|---|
| `disk=none dseed=0 \| run K=faktory@7+1` (a kill) | the acknowledged job `j0` never delivered | `736eef6ffd652dab` |
| `disk=none dseed=0 \| run K=faktory@7+1:term` (a graceful stop) | OK | `5ee07fccdbb36ac5` |
| `disk=none dseed=0 \| run` | OK | `d5dc8b78777ed6ae` |

**What is on the disk.** `hydo inspect` at the end of the run after a kill shows no
`faktory.rdb` in `/var/lib/faktory/db`, and Redis's log shows a new process without a save. After
a graceful stop the log shows `Received SIGTERM scheduling shutdown`, and `faktory.rdb` is there.

**The cause.** Faktory relies on a signal that a container never delivers in time:

1. `bootRedis` (`storage/redis.go`, line 70) writes `redis.conf` with only RDB snapshots
   (`save 120 1`, `save 30 5`, lines 456 and 457), and starts `redis-server` as a child (line
   132).
2. Before the start it calls `util.EnsureChildShutdown(cmd, util.SIGTERM)` (line 128). On Linux
   that sets `Pdeathsig` to `SIGTERM` (`util/util_linux.go`, lines 19 to 25). Its comment says
   that this makes Redis shut down at once when Faktory panics. Redis saves its RDB file when it
   gets `SIGTERM`.
3. In the image `/faktory` is PID 1 of the container. When PID 1 ends, the kernel sends `SIGKILL`
   to every other process of the container's PID namespace, so Redis ends before it can save. A
   kill of the whole service in hydo does the same.
4. After the restart Redis loads the older snapshot, or none, and the jobs pushed since are gone.

The RDB policy and the loss of the last seconds at a power cut are by design (issue #195, "More
aggressive persistence"). The power cuts of the explorations lost jobs this way too.

**Without hydo.** `native/crash-loses-jobs.sh` ran on a GitHub `ubuntu-24.04` runner. It pushed 20
jobs, each answered `+OK`, and `INFO` counted 20 in the queue. After `docker kill` and `docker
start` the queue was empty. 20 more pushes, then `docker stop` and `docker start`, kept all 20.

**Duplicates.** A search of Faktory's issues for `docker kill`, `PID 1`, `lost jobs`, `jobs
disappeared`, `OOM`, `faktory.rdb` and `persistence` on 2026-12-24 found no report of this. Issue
#195 set the RDB policy, and #294 is about a worker killed by Kubernetes. The draft of the report is
`~/.claude/voice/drafts/20261224-faktory-crash-loses-pushed-jobs.md` on the lead's machine.

## Gaps of hydo that this example showed

- `hydo onboard --auto` has no driver for Faktory's work protocol, so a project needs its own
  client for a job server that is not Redis, NATS, Kafka, S3, or HTTP.
- A job that a worker held at the kill loses its reservation, and the worker's `ACK` gets no
  answer. The client leaves such a job out of the read-back, so the claims count it as
  undecided, not as lost.
- Seed 37, a power cut, ended `ERROR check jobs.acked-outcome could not be evaluated` instead of a
  violation: the read-back found no final state for its one acknowledged job.
