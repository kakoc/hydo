# Inngest under hydo

Inngest (github.com/inngest/inngest) runs durable functions: an app serves functions over HTTP,
and the Inngest server calls them when events arrive. This example runs `inngest start` with an
external Redis and PostgreSQL, and one app on the Inngest Go SDK (`app/main.go`, the test
app `iga`). The promises under test:

- every event that the event API acknowledged runs its function,
- an event id and an idempotency key start one run,
- a concurrency limit of one per account holds.

## The short answers

- **What was found?** Acknowledged events that never run after a Redis restart or a power cut.
  Issue #5335 already reports this ("events acknowledged with 200 start no run after a Redis
  restart or a server crash"), so the campaign wrote no report. No event id or idempotency key
  started two runs, and no two steps of one account ran at once.
- **Where does the folder come from?** Bug campaign AA wrote it by hand: `hydo compose` imports
  `compose/docker-compose.yml`, and `mkhydo.py` adds the client and the checks of `hydo/tail.yaml`.

## The version

Inngest 1.60.0, the newest release (`inngest/inngest:v1.60.0`), the Go SDK `inngestgo` 0.16.5,
Redis 7.4 with `appendfsync always`, and PostgreSQL 17.6. The data disk is mounted with
`data=journal`, so Redis's append-only file has no zero bytes at its end after a power cut.

## Two setup notes

- The SDK runs in its development mode whenever `INNGEST_DEV` is set, also to `0`
  (`pkg/env/env.go`: `os.Getenv("INNGEST_DEV") != ""`). The Compose file does not set it.
- The server's `--sdk-url` ping did not sync the app in this setup: the app stayed `unreachable`.
  `igc sync` sends an unsigned `PUT` to the app's serve URL instead, with
  `INNGEST_ENABLE_UNAUTHED_SYNC=true`, and the app registers itself.

## The workload and the checks

- The app serves three functions. Each one's step appends a line to a synced effects file:
  - `run` (event `aa/run`),
  - `idem` (event `aa/idem`, idempotency key `event.data.key`),
  - `lim` (event `aa/lim`, a step concurrency limit of 1 per `event.data.acct`; the step lasts
    400 ms).
- `first_igc_sync` syncs the app and waits until a probe event runs.
- `parallel_driver_send` sends the three events in one request, each with a fixed event id. Two
  commands share one idempotency key. An unanswered request goes again with the same ids.
- `checks/final_runs` (`igc check`) waits up to 300 s for every acknowledged event's step. It fails
  when one never runs, when an event id or a key started two runs, or when two steps of one
  account overlap.

## How to run it

Run these commands in a clone of Inngest at the tag `v1.60.0`, with hydo 0.15.1 installed:

```sh
cp -r <hydo checkout>/hydo/onboard/examples/inngest/. .
cp -r compose/. .
sh build.sh
sh hydo/fetch-images.sh
hydo build hydo/hydo.yaml
hydo explore --seeds 1-20
```

## The explorations

All ran on GitHub's KVM runners with the published hydo 0.15.1 Linux release, installed with
`install.sh --no-module`.

| seeds 1 to 40 | class |
|---|---|
| ioerr 1, 8, 9, 19, 29, 34; lying 7, 12, 24, 28, 31, 32 | expected disk faults |
| 21 (`K=redis@7+2 N=postgres@17-20:corrupt,8%`): 8 steps never ran | acknowledged events lost at a Redis restart, issue #5335 |
| honest cuts 11, 18, 35: steps never ran | acknowledged events lost at a power cut, the crash case of #5335 |
| 4 (`K=inngest@3+2 T=16:-86400`), 13 (`K=app@14+4 P=postgres@8~252:4834 T=4:-86400`) | a kill with a clock step back of one day |

## Without hydo

`native/probe.sh` runs the Compose setup on Docker. It kills Inngest three times, stops it with
SIGTERM, pauses Redis for 15 s, restarts PostgreSQL and kills the app. On a GitHub `ubuntu-24.04`
runner, 1086 requests were acknowledged and 473 of their steps never ran in 300 s. No event id or
key started two runs, and no steps overlapped.
