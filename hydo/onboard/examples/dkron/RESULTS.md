# Dkron under hydo

Dkron (github.com/dkron-io/dkron) is a distributed job scheduler in Go. Its servers form one Raft
cluster: the leader keeps the cron schedule and asks an agent to run each job. A job is created
with `POST /v1/jobs` and stored through Raft. The promises under test are that every acknowledged
job stays and runs, that no tick of a job runs twice, and that every acknowledged manual run runs.

## The short answers

- **What was found?** One candidate, not posted (section "Jobs that are never scheduled"). A job
  created while a new leader starts its scheduler is stored, but it is not in the leader's
  scheduler and never runs until the next leader change.
- **Where does the folder come from?** Bug campaign Z imported `compose/docker-compose.yml` with
  `hydo compose` and wrote the test client `dkc` (`hydo-client/`) by hand. In its receiver mode the
  same program is the HTTP endpoint that the jobs call.

## The version

Dkron 4.2.1, the newest release (tag `v4.2.1`). The image is `dkron/dkron:4.2.1`, and the receiver
runs on `alpine:3.20`, both pinned in `hydo-compose.lock.json`. The source was read at the same tag;
`main` at `8ea84a808` has the same code for the finding. `compose/docker-compose.yml` follows the
release's Compose file, with three named servers that each join the other two.

## The workload and the checks

- `first_dkc_init` waits for a leader and creates the cron jobs `c1`, `c2` and `c3` (every 5 s, on
  the 5 s ticks) and the manual job `m`. Every job uses the http executor and calls the receiver.
- `parallel_driver_job` creates the cron job `w<id>`. `parallel_driver_run` runs `m` once.
- The check `checks/final_jobs` (`dkc check`) waits 45 s. It fails when an acknowledged job is
  still missing, or when a cron job did not call the receiver after the faults. It also fails when
  two calls of one job came less than 1.5 s apart in one boot, or when `m` ran fewer times than
  acknowledged. For a silent job it prints whether the leader's `cron_entries` (`GET /debug/vars`)
  holds it.
- The group `servers` with `primary: /bin/dkc leader` lets a schedule aim at the leader
  (`K=servers.primary`, `N=servers.primary`).
- `native/probe.sh` runs the same Compose setup on Docker, without hydo.

Each server's readiness check is its gossip port 8946: the HTTP API opens only once the three
servers formed the cluster, and hydo starts the services one after another.

## How to run it

Run these commands in a clone of Dkron at the tag `v4.2.1`, with hydo 0.15.1 installed:

```sh
cp -r <hydo checkout>/hydo/onboard/examples/dkron/. .
cp -r compose/. .
sh build.sh
sh hydo/fetch-images.sh
hydo build hydo/hydo.yaml
hydo run "disk=none dseed=0 | run N=servers.primary@6-12:loss,100% W=a27c6885,p3,q2,r600"
```

## The explorations

All ran on GitHub's KVM runners with the published hydo 0.15.1 Linux release, installed with
`install.sh --no-module`.

| run | result |
|---|---|
| the run without faults | OK |
| `hydo explore --seeds 1-40` | 17 failed. Jobs were silent after backward clock steps of 5 min to 1 day (seeds 4, 5 and 30). The manual job ran less while the receiver was down (13, 17). One server did not list a job yet (6, 13). 1 power cut, 6 with `disk=ioerr`, 4 with `disk=lying` |
| `hydo explore --seeds 41-80 --new-faults` | 21 failed. Jobs were never scheduled (seeds 45, 47, 57 and 74). Jobs were silent after clock steps (64, 65). The manual job ran less while the receiver was down (48, 62, 77). One server lagged (79). 3 power cuts, 3 with `disk=ioerr`, 5 with `disk=lying` |
| the leader cut off from step 6 to step 12, twice | `VIOLATION`, 7 jobs stored but not in the leader's scheduler, `f1b6043b31157310` both times |
| the same workload without the fault, twice | OK, `b36c592fd63b6bda` both times |
| the leader killed before step 6, twice | `VIOLATION`, 1 such job, `98146e88c1def84b` both times |
| `native/probe.sh`, twice | 3 of about 178 acknowledged jobs never ran, each time |

Not reported:

- Jobs that wait after a backward clock step are in the scheduler; they run once the clock passes
  their next tick again.
- A job that one server did not list right after the faults was there on every server 45 s
  later: a follower answers `GET /v1/jobs` from its own copy of the store.
- The manual job calls the receiver once per run, with no retries, so a run while the receiver is
  down is lost by design.
- The two calls of one tick in seeds 27 and 76 crossed a power cut. There the receiver's monotonic
  clock starts again, so the check now compares only calls of one boot.

## Jobs that are never scheduled

1. `establishLeadership` (`dkron/leader.go`, lines 224 to 244) reads the jobs, then asks every
   server for its active executions, then calls `Scheduler.Start`.
2. `GRPCClient.GetActiveExecutions` (`dkron/grpc_client.go`, lines 436 to 462) calls each server
   with `context.Background()`, so a server that is cut off or paused holds this step.
3. Meanwhile the node is the Raft leader: `SetJob` (`dkron/grpc.go`, lines 96 to 105) commits a new
   job and adds it to the cron.
4. `Scheduler.Start` (`dkron/scheduler.go`, lines 52 to 70) calls `ClearCron()` and adds only the
   jobs read in step 1.

In the native probe, the three silent jobs were created between 06:32:24 and 06:32:35. The old
leader lost leadership at 06:32:24.8, and the new one logged `agent: Starting scheduler` at
06:32:26.6.

Duplicates: none found. Issue 1210 is the reset of `@every` schedules after an election. Issue
2119 is a slow leader startup with many jobs; it is open, and it widens this window. Issue 2131 is
a lost execution result when the leader address is empty.
