# Novu under hydo: the notification service with MongoDB and Redis

Novu (github.com/novuhq/novu) is a notification service in Node.js. A program sends a trigger
of a workflow to the API. Novu's worker then runs the workflow's steps, such as an in-app message
in a subscriber's inbox. This example runs Novu as its Compose file for self-hosting
deploys it, with MongoDB and Redis, in one guest, and looks for bugs that nobody reported.

## The short answers

- **What was found?** One candidate, not posted. An acknowledged trigger never reaches the
  subscriber's inbox when Novu's API or MongoDB restarts while the worker runs the trigger's
  in-app step (section "What was found").
- **What held?** 31 of the 40 explored schedules passed. Besides the finding, the failures came
  from power cuts, a Redis kill, and two faults of the example itself. The Compose file runs
  Redis without persistence, and Novu's queue is in Redis. A kill of the worker lost nothing
  (section "The explorations").
- **Where does the folder come from?** Bug campaign U wrote it and explored it on GitHub's KVM
  runners and on hvx. Milestone 535 (tentative number) moved it here.
- **What did hydo lack?** `hydo compose` did not expand `${VAR}` inside `.env` values, and
  `hydo build` on a KVM host without the hvx module refused the image with hvx's disk limit. Both
  are fixed in Milestone 535 (section "What hydo lacked").

## The version

Novu 3.21.0, the newest release with published images on 2026-12-23. The Compose file is
`docker/community/docker-compose.yml` of the default branch `next` (`a513812`). It names the
images of 3.22.0, which ghcr.io does not have yet. So the example uses the images of 3.21.0 for
the API, the worker, and the WebSocket service. MongoDB is `mongo:8.0.17` and Redis is `redis:alpine`.
`hydo/fetch-images.sh` fetches each image by its digest, and `hydo/hydo.yaml` names the digests.
The code of the finding is the same on `next`.

`.env` is `docker/community/.env.example` with its secrets filled in. `hydo compose` made
`hydo/hydo.yaml` from the two files. The example has no dashboard, because the test client drives
the API. MongoDB 8 needs AVX, so the example sets `guest.cpu: v3`.

## The workload and the checks

The test client `nvc` (`client/main.go`, built by `build.sh`) does each step through the API:

- `first_init` signs up the first user, saves the API key of the Development environment, and
  makes the workflow `hydo` with one in-app step.
- `parallel_driver_trigger` sends one trigger for one of the subscribers `s1`, `s2` and `s3`, with
  its own `transactionId` (`m7` is the trigger of command 7).
- `parallel_driver_bulk` sends three triggers in one request (`m14b0`, `m14b1`, `m14b2`).

The check `inbox` (`type: messages`) records each acknowledged trigger as a message sent to its
subscriber. At the end, `nvc drain` reads every subscriber's in-app messages until the counts
stay the same for 150 s, at most 600 s. The check fails for an acknowledged trigger without an
in-app message (`inbox.no-loss`) and for one with two (`inbox.no-duplicates`). The 150 s are
longer than the 90 s lock of a job of a killed worker, after which the queue gives the job to the
worker again (`libs/application-generic/src/config/workers.ts:62`). The check
`eventually_probe` sends a new trigger after the faults, and its message must come within 180 s.

## How to run it

Run these commands in a hydo checkout on a Linux machine with KVM, with Go 1.27.3 for the
client:

```sh
cd hydo/onboard/examples/novu
sh build.sh
cd hydo
sh fetch-images.sh
hydo build hydo.yaml
hydo run "disk=none | run"
```

## The explorations

The explorations ran on GitHub's KVM runners with the programs of `main` at `15fe31c34` at the
fingerprint epoch 10 and the epoch's guest kernels, 40 seeds in four shards:

| seeds | CPU | seconds per run | failed | the failures |
|---|---|---|---|---|
| 1-10 | AMD EPYC 9V45 | 267 | 1 | seed 7: a power cut lost an acknowledged trigger |
| 11-20 | Intel 6975P-C | 189 | 2 | seeds 18 and 20: a power cut lost an acknowledged trigger |
| 21-30 | Intel 8573C | not recorded | 2 | seed 30: a power cut; seed 28: the probe's deadline |
| 31-40 | Intel 8370C | 482 | 4 | seed 40: the finding; seeds 33, 36 and 38 (below) |

These failures are not bugs of Novu:

- **A power cut or a Redis kill.** The Compose file runs `redis:alpine` without its append-only
  file, and Novu keeps its queue of jobs in Redis. A power cut of the whole guest (seeds 7, 18,
  20 and 30) or a kill of Redis (seed 36, `K=redis@7+4`, `m10` lost, `33908a58f91e223b` twice)
  loses the jobs that Redis held. In seed 38 (`disk=cut`, `C=18 T=7:300`) Redis came back older
  than MongoDB, and `m13` got two in-app messages (`53b88ed5ae1f1b0a` twice).
- **The probe's deadline.** In seed 28 (`O=redis-*@10-14:resp:loss,78%`) the probe did not end
  within the default 30 s (`70cde2d21abecd18` twice). The probe waits 180 s by itself, so
  `eventually_probe` now has `# hydo: within=180`.
- **A power cut in round 1.** In seed 33 (`disk=cut`, `C=1`) the drain ended with an error,
  because the cut came before the first user existed.

## What was found

**The candidate.** An acknowledged trigger never reaches the subscriber's inbox when Novu's API
or MongoDB restarts while the worker runs the trigger's in-app step. The step is marked failed,
and nothing runs it again. The trigger was answered `201` with `acknowledged: true`, so the
sender cannot know.

**The exploration's schedule.** Seed 40 is
`disk=none dseed=0 | run K=api@8+1 T=18:-300 O=api-*@3-9:req:delay,2295ms W=07554c0c,p3,q3,r1000`.
It kills the API in round 8 and starts it again a round later, while the requests to the API are
2.3 s slower from round 3 to round 9. Its verdict was `VIOLATION [inbox.no-loss] m7 was
acknowledged to process 7 at 183.900 s and never delivered in channel s2`. The replays on an AMD
EPYC 9V45 left out one fault at a time:

| schedule | verdict | fingerprint |
|---|---|---|
| seed 40 as found | `m7` lost | `9a411790d2fac89d` (twice; the same on the Intel 8370C) |
| without the clock step `T` | `m7` lost | `05964503a46fca42` |
| without the slow requests `O` | OK | `daf6f642446f7ac5` |
| without `O`, with `T` | OK | `0349cf288a8c2b67` |

So the API's restart loses the trigger only while the slow requests keep steps in flight. The
clock step does not matter.

**The replay of this folder.** Milestone 535 built this folder on two KVM runners, an AMD EPYC
9V45 and an AMD EPYC 7763, without `HYDO_BACKEND`. It used the programs of its branch at the
fingerprint epoch 10:

| schedule | verdict | fingerprint |
|---|---|---|
| `disk=none dseed=0 \| run K=api@8+1 O=api-*@3-9:req:delay,2295ms W=07554c0c,p3,q3,r1000` | `m7` lost at 183.900 s | `e87f70235cabb944` (on both runners) |
| `disk=none dseed=0 \| run K=api@8+1 W=07554c0c,p3,q3,r1000` | OK | `2a4b5e345986ccd5` |

The image (`77fb70a3f049ffc3`, 10,385 MiB) is not campaign U's (`1e214297dd5aa5d7`). The folder
changed since the campaign (the probe's deadline and the header of `hydo.yaml`), and the programs
are of a later `main`. So the fingerprints differ from the campaign's, and the verdicts are the
same.

**On hvx.** The same example on hvx (the bare-metal machine, the programs of `main` at the
fingerprint epoch 9) lost five triggers with a plain restart of the API or of MongoDB. The API
came back 23 s after its kill on hvx, and about 3 s after it on KVM:

| schedule | verdict | fingerprint |
|---|---|---|
| `disk=none \| run` | OK, 118 messages judged | `9b95a542fef652db` |
| `K=worker@8+3` | OK: the job ran again after its lock | `82dccca71e1b0ffd` |
| `K=redis@8+3` | OK: 3 triggers refused, none acknowledged lost | `9dd2a208636f9772` |
| `K=mongodb@8+3` | `m13`, `m14b0`, `m14b1`, `m14b2` and `m15` lost | `7cd1ec6ab758a784` (twice) |
| `K=mongodb@8+3:term` | the same five lost | `43912035dd1360e8` |
| `K=api@8+3` | the same five lost | `a7837e8923cd3890` |

On KVM, 13 directed runs lost nothing: the same three restarts, longer outages (`+8`), and stops
aimed at acknowledged trigger number 30 (`A=novu.trigger_acked#30`). Each in-app step there ended before the fault.

**The cause.** The worker renders an in-app step through the API's bridge endpoint,
`http://api:3000/v1/environments/<id>/bridge`:

1. The request has 3 retries, 1, 2 and 4 s apart, each with a 5 s timeout
   (`libs/application-generic/src/services/http-client/http-client.types.ts:112-113`).
2. When the request fails, `StandardWorker.jobHasFailed` sets the job failed at once
   (`apps/worker/src/app/workflow/services/standard.worker.ts:245-249`). `RunJob.shouldBackoff`
   is true only for errors of a webhook filter
   (`apps/worker/src/app/workflow/usecases/run-job/run-job.usecase.ts:954-956`).
3. The job has no `attempts`, except for steps with a webhook filter
   (`apps/worker/src/app/workflow/usecases/add-job/add-job.usecase.ts:1126-1133`). So the queue
   does not run it again either.

The worker's log of the API's kill on hvx has one entry for each lost trigger:
`Failed to run the job ... transactionId: "m13" ... Unable to reach Bridge Endpoint at
http://api:3000/v1/environments/<id>/bridge ... connect ECONNREFUSED`. With MongoDB's kill the
same five jobs fail with `BridgeRequestError: Bridge request timeout ... 5000ms`, because the API
waits on MongoDB.

**The duplicate search.** A search of Novu's issues and pull requests for `shouldBackoff`, the
bridge request's timeout, retries of failed steps and jobs failed by MongoDB found no report.
Two are related: #12115 (no retries for SSRF errors of webhook filters) and #12437 (retries of
partial SQS sends).

**The regressions.** `hydo/regressions/trigger-lost-on-api-restart-during-slow-requests.schedule`
saves the schedule without the clock step, for KVM.
`hydo/regressions/trigger-lost-on-mongodb-restart.schedule` saves `K=mongodb@8+3`, for hvx.

## What hydo lacked

- **`.env` values with variables.** The example `.env` builds
  `MONGO_URL=mongodb://${MONGO_INITDB_ROOT_USERNAME}:${MONGO_INITDB_ROOT_PASSWORD}@mongodb:27017/...`
  and `API_ROOT_URL=${HOST_NAME}:3000`. `hydo compose` kept such values as written, and the
  services got the text `${MONGO_INITDB_ROOT_USERNAME}`. The campaign wrote the values out by
  hand. Milestone 535 expands them as Docker Compose does.
- **The disk limit on a KVM host.** Novu's disk is larger than 4 GiB. On a runner with `/dev/kvm`
  and without the hvx module, `hydo build` refused it with hvx's limit of 4,096 MiB unless
  `HYDO_BACKEND=kvm` was set. Milestone 535 gives a build the limit of the engine that `hydo run`
  takes on the machine.

## Summary

Novu 3.21.0 (bug campaign U, Milestone 535): `hydo/onboard/examples/novu` (RESULTS.md). The API,
the worker and the WebSocket service with MongoDB 8.0.17 and Redis, from Novu's Compose file for
self-hosting. A Go client sends triggers through the API, and the check `inbox` reads every
subscriber's in-app messages back. One candidate, not posted:

- New: an acknowledged trigger is lost when the API or MongoDB restarts while its in-app step
  runs. The step's request to the API's bridge endpoint fails after its retries, and the worker
  sets the job failed with no later attempt (`K=api@8+1 O=api-*@3-9:req:delay,2295ms` on KVM,
  `K=mongodb@8+3` on hvx).
