# The Svix webhook server under hydo

Svix (github.com/svix/svix-webhooks) is a webhook server in Rust. An app creates a
message through Svix's API, and Svix sends it to every endpoint of the app, with retries.
Svix keeps messages in PostgreSQL and its task queue in Redis. This example runs Svix's
documented Compose setup and one webhook receiver in one guest. The promise under test: every
message that the API accepted reaches the endpoint at least once.

## The short answers

- **What was found?** One candidate, not posted (section "A message stored but never sent").
  A message created while Redis is unreachable is stored but never queued. A retry with its
  `eventId` answers 409, so the client takes it as sent, and no endpoint ever gets it.
- **Where does the folder come from?** `hydo onboard --auto` imported `compose/docker-compose.yml`
  in bug campaign Y. The campaign wrote the test client `svc` (`hydo-client/`) by hand: it creates
  messages as Svix's SDKs do and runs the receiver.

## The version

Svix server 1.107.1 (tag `server-v1.107.1`; the repository's release `v2.11.2` holds the SDKs).
The images are `svix/svix-server:v1.107.1`, `postgres:13.4`, `edoburu/pgbouncer:v1.24.1-p1`,
`redis:7-alpine` and `alpine:3.20`, pinned in `hydo-compose.lock.json`.
`compose/docker-compose.yml` is `server/docker-compose.yml` with these changes:

- the released image instead of the build;
- a JWT secret, and a short retry schedule (`SVIX_RETRY_SCHEDULE: "[1,2,4,8,16,32]"`);
- `SVIX_WHITELIST_SUBNETS` for the private network, and the receiver service.

## The workload and the checks

- `first_svc_init` creates the app `hydo` and its endpoint (the receiver), then sends one
  trial message and waits until the receiver has it.
- `parallel_driver_send` creates one message with `eventId: m<entry>`. Like Svix's JavaScript SDK,
  it sends an `idempotency-key` header and retries network errors and 5xx answers twice with the
  same key. When that call fails, it calls again with a new key. A 409 after an unanswered try
  means that Svix holds the message, so the client records it as acknowledged.
- The messages check `hooks` claims `delivery: at-least-once`. Its drain waits for the receiver's
  deliveries. For each acknowledged message that never arrived, it prints what Svix holds: the
  message and its attempts.

`hydo.yaml` gives PgBouncer an `/etc/resolv.conf`, because its DNS library stops at start without
one. Build the client with `sh build.sh` (Go 1.22 or newer) before `hydo build`.

## How to run it

Run these commands in a clone of Svix at the tag `server-v1.107.1`, with hydo 0.15.0 installed:

```sh
cp -r <hydo checkout>/hydo/onboard/examples/svix/. .
cp -r compose/. .
sh build.sh
sh hydo/fetch-images.sh
hydo build hydo/hydo.yaml
hydo run "disk=none dseed=0 | run P=redis@5+5 W=680546dd,p4,q1,r3000"
```

## The explorations

All ran on GitHub's KVM runners with the published hydo 0.15.0 Linux release, installed with
`install.sh --no-module`.

| exploration | failed | the failures |
|---|---|---|
| `--seeds 1-20` | 11 | 2 runs without a disk fault lost acknowledged messages (seeds 2, 6); 3 power cuts; 2 with `disk=lying`; 4 with `disk=ioerr` |
| `--seeds 21-40` | 11 | 6 power cuts; 3 with `disk=lying`; 2 with `disk=ioerr` |
| `--seeds 41-80 --new-faults` | 18 | 1 run without a disk fault lost acknowledged messages (seed 48); 9 power cuts; 5 with `disk=lying`; 3 with `disk=ioerr` |

The three runs without a disk fault:

- seed 6: a graceful restart of Redis (`K=redis@5+4:term`), `m7` lost, `f82ea22dd59b5991` twice;
- seed 48: a kill of Redis for about 17 s (`K=redis@2+4`), `m2` to `m5` lost, `ed5f0cb27c78b0a5`
  twice;
- seed 2: packet loss between svix-server and PgBouncer (`K=postgres@9+2:term
  N=backend-pgbouncer@17-20:duplicate,36%,loss,57%`), `m31` lost, `918e7e59a2fbb62a` twice. Svix
  stored `m31` during the loss, the client gave up after 5 s, the retry answered 409, and
  svix-server logged nothing for that request.

The 2 explorations of seeds 21-40 and 41-80 ended at the runner's time limit after all seeds had
run. `disk=ioerr` makes the data disk return I/O errors, and `disk=lying` drops writes that the
disk acknowledged. Neither is a Svix bug.

## A message stored but never sent

**The runs.** Each schedule ran twice and gave the same fingerprint both times:

| schedule | result | fingerprint |
|---|---|---|
| `disk=none dseed=0 \| run P=redis@5+5 W=680546dd,p4,q1,r3000` (Redis paused for about 15 s) | `m5` to `m8` acknowledged, 0 attempts, never delivered | `5163b7fa6c85d2ca` |
| `disk=none dseed=0 \| run K=redis@5+15 W=680546dd,p4,q1,r3000` (Redis killed) | `m10` to `m19` never delivered | `4d301a6e9b92c3a5` |
| `disk=none dseed=0 \| run N=redis@5-20:loss,100% W=680546dd,p4,q1,r3000` | `m10` to `m19` never delivered | `e6ea44920405d112` |
| `disk=none dseed=0 \| run K=redis@2+4:term W=efeb48a8,p1,q1,r600` (a graceful restart of Redis) | `m2` never delivered | `9deaed1d531d2dee` |
| `disk=none dseed=0 \| run W=680546dd,p4,q1,r3000` | OK | `289295b0c87c835e` |

`W=...,r3000` makes each round 3 s long, so that the outage lasts longer than svix-server's
wait for Redis. With 300 ms rounds and Redis down for 0.7 s, svix-server waited and every create
succeeded.

**What the client saw.** For each lost message the first try timed out after 5 s, while
svix-server waited for Redis. The retry with the same key answered 409. The drain's read-back
shows the message with its creation time inside the outage and `attempts 0`.

**Why it fails.** `create_message_inner` (`server/svix-server/src/v1/endpoints/message.rs`, lines
444 to 455) commits the message and its content in one transaction. Then it sends the task to the
queue (lines 457 to 473). When the send fails, the request fails, and nothing queues the stored
message again. The `eventId` is unique per app, so the next create answers 409 before any
send. Endpoint recovery (`v1/endpoints/endpoint/recovery.rs`, lines 39 to 41) resends only
messages with failed attempts.

**Outside hydo.** `native/probe.sh` runs the Compose setup on Docker. With Redis stopped, a create
of `a2` got no answer in 40 s. After the start, the same key answered 500, and a new key with the
same `eventId` answered 409. `a2` had no attempt 40 s later, and a message created after the
start was delivered at once. `docker compose pause redis` gave the same result.

## Power cuts and Redis

Every honest power cut ended with `service cannot recover (redis)`: Redis 7 stopped at start with
`Bad file format reading the append only file appendonly.aof.1.incr.aof`. `hydo inspect` in the
recovery boot shows zero bytes at the end of that file. This hides what Svix did in those runs.
