# Zulip under hydo: the team chat server with PostgreSQL, RabbitMQ, Redis and memcached

Zulip (github.com/zulip/zulip) is a team chat server in Python and Django. Users send messages
into topics of channels and as direct messages, edit, move and delete them, and mark them read.
Work after a send, such as outgoing webhooks of bots, notifications and search indexing, runs in
queue workers that read events from RabbitMQ. This example runs Zulip as docker-zulip's Compose
file deploys it, in one guest of hvx on the bare-metal machine, and looks for bugs that nobody
reported.

## The short answers

- **What was found?** Two candidates, both held back and not posted.
  1. **Held back: after a backward step of the server's clock, every recently active user is
     refused with 429 for the length of the step.** The rate limiter keeps each user's next
     allowed time in Redis's clock, and a step back leaves it in the future.
  2. **Held back: a bot's outgoing webhook is dropped when its worker waits 30 s for the
     database.** The worker's timeout writes the event to an error file, and nothing sends it
     later.
- **What held?** Every acknowledged send, edit, topic move and delete, every recipient's
  delivery, and the search index, under kills, graceful stops, pauses, network faults, power
  cuts and clock steps (section "The explorations").
- **How far did `hydo onboard --auto` get?** Step 3 of 5, in 1 minute: the image would be
  5,953 MiB, more than the 4,096 MiB that hvx maps (section "How far `hydo onboard --auto`
  got").
- **What did hydo lack?** A writable root that keeps only the changes, an image-size estimate
  that counts what a layer deletes, and a way to drop paths from an image without a derived
  image (section "What hydo lacked").

## The version

Zulip Server 13.5, the newest release on 2026-12-15 (tag `13.5`, commit `64fa112`), from the
image `ghcr.io/zulip/zulip-server:13.5-0` (amd64
`sha256:df1df1c187713abfe84567bda230d717ca963052f0408f0bd57a764347029d40`). The other images are
those of docker-zulip's `compose.yaml`:

- `zulip/zulip-postgresql:14` (amd64
  `sha256:d3ced1ce2473034ca67b6a125c8f274adcfe1196f9359d745d856b4da4c25d2e`);
- `rabbitmq:4.2` (`sha256:2bb10fc9dd91427c61979f544b0c0e34e648221fbd18af4d676aeacf5dbe0519`);
- `redis:alpine` (`sha256:784c64a831a6005c2f37c2a3442beb9713360aa91f4c8c89e85af2a0e8428c1d`);
- `memcached:alpine` (`sha256:5f3f3f561ab9afe2bc54d1276498fa75c1549a9ca372df3524ca1e77a5490d9f`).

`hydo/fetch-images.sh` fetches each by its digest. The code of each finding is the same on the
default branch `main` (`72006fe6`, 2026-12-15). The runs used hydo built from the campaign's
tree on hvx.

## The promises

Unconfirmed by the owner; taken from Zulip's API documentation:

- A message that `POST /api/v1/messages` acknowledged stays, with its last acknowledged edit and
  topic move, unless an acknowledged delete removed it.
- Each recipient has one `UserMessage` row for each message, and nobody else has one.
- The full-text search finds every message with its newest text.
- A mention of an outgoing webhook bot calls the bot's URL.
- A user who stays under 200 API requests per minute is not rate limited.

## The project

`hydo/hydo.yaml` follows docker-zulip's `compose.yaml` and `compose.override.yaml.example`: the
services `database`, `memcached`, `rabbitmq`, `redis` and `zulip`, and the test client's webhook
receiver `hookd`. The guest has 7,168 MiB of RAM. Four changes were needed:

- **The disk.** hvx maps at most 4,096 MiB of disk. The Zulip image's tree is 2,362 MiB, and
  `writable: true` copies it whole. The campaign's runs removed the build's tools (uv's download
  cache, Go's sources, GCC and the C headers, 776 MiB) with a script that wrote a derived image
  with one more layer of deletions. The entrypoint's puppet run writes `/etc`, `/var`, `/run`,
  `/home/zulip`, `/root` and three folders under `/srv`, so these were tmpfs mounts with
  `copy_up: true`. Since Milestone 434 the example runs the published image: `drop:` leaves the
  build's tools out of the tree, `writable: overlay` keeps the entrypoint's changes in a layer
  on the data disk, and `root.size_mib` is 1.2 times the root's content. The run without faults
  passes with it (`fp=89185b007a4ef488`, 81 commands). The runs of the sections below used the
  campaign's setup.
- **The nameserver.** Puppet stops when `/etc/resolv.conf` names no nameserver. The example
  sets `CONFIG_application_server__nameserver`.
- **RabbitMQ's free space.** RabbitMQ blocks every publisher while its disk has less than 50 MB
  free. With a volume of 64 MiB, the first publish of the setup waited forever. The volume has
  128 MiB.
- **Names.** RabbitMQ's Erlang looks names up in `/etc/hosts` only (`ERL_INETRC`), because the
  guest has no DNS server.

## The workload

`../client` is the test client `zc`, in Go. `first_init` makes the organization, five users with
fixed API keys, the channel `hydo` and the outgoing webhook bot `hookbot`, whose URL is `hookd`.
The parallel drivers:

| command | what it does |
|---|---|
| `send` | a message to a topic of `hydo`, or a direct message to one or two users |
| `burst` | the five users send to one topic at the same moment |
| `edit` | an edit of a live message by its author |
| `move` | a move of a whole topic to a new name |
| `delete` | a delete of a live message by its author |
| `read` | a user marks a topic read |
| `hook` | a message that mentions `@**hookbot**` |

Each write's history records name the process `<command>#<key>`, because a `burst` has five
writes of one command in flight (Milestone 441, tentative number; section "The explorations").

## The checks

- `writes` (`type: messages`): `zc readback` reads every message of the run from PostgreSQL.
  Every acknowledged write ends as acknowledged, no refused write took effect, and no send
  stored more than one message.
- `final_delivery`: every message has one `UserMessage` row for each recipient.
- `final_topics`: every channel message is in the topic that the acknowledged moves left it in.
- `final_errors`: no send that Zulip answered with a server error is stored.
- `eventually_search`: within 180 s of the heal, the search index has every message's newest
  text.
- `eventually_hooks`: within 240 s of the heal, every acknowledged mention of `hookbot` reached
  `hookd`.
- `eventually_serves`: within 300 s of the heal, Zulip takes a new message.

## Without faults, and the regressions

`disk=none | run` passes twice with `fp=605ae3538380fccc` on the folder of Milestone 441
(tentative number), with `writable: overlay` and the client's new history records (81
commands; every check judged). The campaign's folder passed twice with `fp=0976f3092f44c7f1`,
and before the read-back's fix with `fp=83758072ad0b40f5`.

The saved regressions, each `# expect: violation`, failed as expected on the campaign's folder:

- `rate-limited-after-a-clock-step-back.schedule`: finding 1, exploration seed 15
  (`fp=0886461ff0c72621`). On the folder of Milestone 441 it still fails
  (`fp=8b262df7e65e0778`).
- `webhook-dropped-on-worker-timeout.schedule`: finding 2, exploration seed 2
  (`fp=6dc6d72367849bc5`). On the folder of Milestone 441 it passes (`fp=2da924d6f0a06fd5`):
  the mention of round 25 is acknowledged 1.9 s before PostgreSQL's pause in round 27 and
  reaches the webhook, and pauses from round 25 or 26 pass too (`fp=9493a3516f15214f`,
  `fp=27320468d9216d2f`). The regression needs a new moment (open item 240).

## What was found

### 1. Held back: after a backward step of the server's clock, every recently active user is refused with 429 for the length of the step

The limiter is a script in Redis (`zerver/lib/rate_limiter.lua`). It takes `now` from Redis
`TIME` (lines 24-25), keeps a stored next-allowed time that is in the future (line 54), and
refuses a request when that time plus one request's share is more than a minute ahead of `now`
(lines 60-66). After the clock steps back by X seconds, every user whose key exists is refused
for about X − 60 seconds. The key's `EXPIRE` (line 87) moves with the clock too. The default
rule is 200 requests per minute (`zproject/default_settings.py:300-303`).

Exploration seed 15 fails twice with `fp=2a9fe9c77fde31e8` (the explorer's run and its
repeat):

    disk=none dseed=0 | run K=memcached@21+2 T=6:-3600 O=zulip-*@28-40:resp:loss,81% W=ca251a75,p3,q3,r500

The clock steps back one hour in round 6. After the heal, `eventually_serves` tries a new message
every 10 s for 300 s and gets `HTTP 429` every time. Seeds 3 (one day back) and 18 (30 days back)
fail the same way.

The step alone, back 2 minutes, 10 minutes or one hour in round 10 of the default workload,
passes the checks (`fp=2607ac900a925c4a`, `fp=b9a8fdbea345f92f` and `fp=2916fba78c5b490d`, the
last two twice), because the workload ends first. But 11 sends of the rest of the workload are
answered `HTTP 429`. A step forward of 10 minutes gives none (`fp=4ea252d5cf65daa4`). It is held back
because the harm lasts only as long as the step.

### 2. Held back: a bot's outgoing webhook is dropped when its worker waits 30 s for the database

    disk=none dseed=0 | run K=memcached@6+3:term P=database@27+3 W=5764a73c,p3,q2,r1000

PostgreSQL stops answering for about 30 s while the `outgoing_webhooks` worker handles a
mention. The worker's alarm fires after 30 s (`zerver/worker/base.py:91` and `:196-206`), and
`_handle_consume_exception` (lines 253-285) writes the event to
`/var/log/zulip/queue_error/outgoing_webhooks.errors`. The bot is never called:
`eventually_hooks` fails with `1 acknowledged mentions of hookbot never reached the webhook: m41
(id 44)` (the explorer ran it twice with one fingerprint; `hydo run` gives
`fp=da7186fec04929cc`). It is held back because the drop is deliberate: the error is logged, and
the trigger is a database stall that the operator sees.


## The duplicate searches

`gh search issues` and `gh search prs` in zulip/zulip on 2026-12-15:

- Finding 1: "rate limit clock", "rate limit time", "rate limited after", "GCRA", "429 clock",
  "ntp", "clock skew", "rate limit redis TIME". #39213 (open) is about a `retry-after` in the
  past from latency, and #21717 (open) about a client's clock.
- Finding 2: no search, because it is not reported.

## The explorations

On hvx, `--strategy process --no-shrink --workers 2`, seeds 1-24, 95 minutes, 7 failures, each
reproduced by the explorer:

| seeds | judged |
|---|---|
| 3, 15, 18 | finding 1 (steps back of one day, one hour and 30 days) |
| 2 | finding 2 (PostgreSQL paused for about 30 s) |
| 16 | the webhook receiver `hookd` killed and paused: its own outage |
| 1, 9 | the test client's history records (below) |

Seeds 1 and 9 failed `writes.acked-outcome`: an acknowledged send of a `burst` "has no final
state". It was the client's mistake, in its history records. A `burst` sends five messages from
one command at once, and the client wrote every record of the five with the command's number as
the process. The history (hydo-history's `messages/hist.rs`) keeps one open operation for each
process. Each new invocation replaced the one before, so only the last of the five stayed open.
The first answer of any of the five then completed it. In seed 9 the send `m29b4` was invoked
last and its own answer was a timeout (`info`), but the answer of `m29b2` completed it as `ok`.
The read-back correctly gave it as unknown and stored, and the claim judged an acknowledged send
without a final state. Since Milestone 441 (tentative number) the client writes each write's
process as `<command>#<key>` (`hydo guide messages`), so each answer completes its own
invocation. Copies of the campaign's saved consoles got only the process tokens changed in this
way. On them `hydo check-history` gives `OK` for seed 9, its first run (`m33b4`), and seed 1
with its recovery console (`m76b3`). The unchanged consoles give the three violations. Seed
9's schedule on the folder of Milestone 441 passes (`fp=8db58a9a48b42e1f`): three sends of one
`burst` timed out, and the claim judged all 62 writes.

The 17 other schedules held every check. None of the 7 schedules that stopped RabbitMQ
gracefully, paused it or cut its link lost a webhook call. No schedule killed RabbitMQ with
SIGKILL during a mention, so the publish after a commit without publisher confirms
(`zerver/lib/queue.py:126-145`) was not tested by a crash. The section "A power cut soon after
a restart of Zulip" has a power cut while events wait in the queue.

## A power cut soon after a restart of Zulip

With `writable: overlay` (Milestone 434), `disk=none | run K=zulip@11+1 C=24` fails
`eventually_hooks` twice with `fp=f0e04cbdbab8eaa3`: `3 acknowledged mentions of hookbot never
reached the webhook: m29 (id 27) m30 (id 28) m39 (id 33)`. It is RabbitMQ's documented
behaviour, not a bug of Zulip's code or of hydo. The runs of this section used the client of
Milestone 434.

- The timeline, in the guest's uptime. Zulip is killed at 236.9 s (round 11), and it answers
  again at 319.5 s. The three mentions are acknowledged at 323.1 s, 323.7 s and 328.1 s. The
  power is cut at 331.6 s (round 24).
- At the stop just before the cut (`hydo inspect start <run> --at run:1573929`), `rabbitmqctl
  list_queues` shows `outgoing_webhooks` with 3 messages ready and 0 consumers, and
  `missedmessage_emails` with 47 and 0. The worker `zulip_events_outgoing_webhooks` had run for
  58 s and had logged `Worker 0 connecting to queue outgoing_webhooks`, but it had no consumer on
  the queue yet. The webhook's receiver had the calls of the two mentions before the kill only.
- In the recovery boot, RabbitMQ deletes the queue file of `outgoing_webhooks`:
  `Deleting invalid v2 segment file .../queues/339DASK936FPD7J6KFFOWC3QJ/0.qi (file has invalid
  header)`, from the process that then reports `Queue outgoing_webhooks ... dropped 0/0/0
  persistent messages`. The file existed, but its bytes had not reached the disk. The files of
  `notify_tornado` and `missedmessage_emails` are deleted the same way.
- Zulip publishes each event after the commit (`queue_event_on_commit`,
  `zerver/lib/queue.py:493-494`) to a durable queue as a persistent message, without publisher
  confirms (lines 126-145). RabbitMQ 4.2.9's classic queues keep new entries in a write buffer,
  write it out when it fills or the queue goes idle, and never call `fsync` while running
  (`deps/rabbit/src/rabbit_classic_queue_index_v2.erl:108-116`, `:678-690`, `:1059-1074`;
  `rabbit_variable_queue.erl:733-746`;
  `rabbit_classic_queue_store_v2.erl:188-192`). RabbitMQ's documentation says that a persistent
  message is not certain to be on disk without publisher confirms.
- The variants isolate it. The kill alone, `K=zulip@11+1`, passes (`fp=c0938aee9afb8ee3`): the
  three mentions reach the webhook once the worker consumes. The cut alone, `C=24`, passes
  (`fp=408fa5e0f2d6b564`). The same schedule
  with RabbitMQ's `default_queue_type = quorum`, so that Zulip's queues are quorum queues, which
  write to a log that RabbitMQ syncs, passes twice (`fp=a16bb0668398c949`). At its stop before
  the cut, `outgoing_webhooks` is a quorum queue with the same 3 messages and 0 consumers, and
  the three mentions reach the webhook in the recovery boot.

So an event that waits in a classic queue when the power goes is lost, and the window is the time
that the consumer is not running. The check stays as it is: the run shows what a user of this
deployment loses at a power cut, and the explanation is here.

## How far `hydo onboard --auto` got

From a folder with docker-zulip's `compose.yaml`, a `compose.override.yaml` with the two
required settings, and the secrets as files:

- Step 1 of 5 drove Redis (`r0`) and PostgreSQL (`hydo-sql`'s `set` and `bank` workloads in the
  database `zulip`). It had no resource for Zulip, RabbitMQ or memcached.
- Step 2 fetched the images in 26 s.
- Step 3 stopped in 15 s: the disk would be about 5,953 MiB, with a root partition of 4,672 MiB
  for 3,573 MiB of content (Zulip's image 2,696 MiB), and hvx maps 4,096 MiB. The whole run took
  1 minute (`start 11:30:44Z`, `end 11:31:43Z`).

It reached no finding: both findings need Zulip's API with users and a bot.

## What hydo lacked

- **A writable root that keeps only the changes.** `writable: true` copies the image's whole
  tree onto the data disk, 2,362 MiB for Zulip. The example lists every folder that the
  entrypoint writes as a tmpfs with `copy_up: true` instead, found one failed run at a time.
- **An image-size estimate that counts deletions.** `hydo build --check` estimated 2,696 MiB for
  a tree of 2,362 MiB, and 1,810 MiB for the slim image's 1,586 MiB: it counts files that a later
  layer deletes and hard links twice.
- **Dropping paths from an image.** Removing the build's tools needed `slim-image.py`, which
  writes a derived image with one more layer. A list of paths to leave out in `hydo.yaml` would
  do it without a second image.

Milestone 434 built the three: `writable: overlay`, `drop:`, and an estimate whose numbers come
from the layers' members. The estimate of the x86_64 disk already read the members near the
limit: 2,696 MiB and 1,810 MiB are the trees in blocks of 4 KiB, as the build's root takes them,
and 2,362 MiB and 1,586 MiB are the files' bytes alone. The estimate of the Mac's root read only
the layers' own sizes, 2,709 MiB for both images. It now reads the members when the root comes
near the room.

## Summary (moved from AGENTS.md)

**Zulip Server 13.5 with PostgreSQL 14, RabbitMQ 4.2, Redis and memcached (M433, tentative
number).** Zulip runs as docker-zulip's Compose file deploys it, in one hvx guest of 7,168 MiB,
in `hydo/onboard/examples/zulip` (RESULTS.md). The image's build tools are removed and the
folders that the entrypoint writes are tmpfs mounts, so that the disk fits hvx's 4,096 MiB. A Go
client sends, edits, moves and deletes messages and mentions an outgoing webhook bot; the checks
read every message back and compare deliveries, topics, the search index and the webhook's
calls. Two candidates, held back: a backward clock step locks active users out of the API with
429 for the step's length, and a 30 s database stall drops a bot's outgoing webhook.
Milestone 441 (tentative number) explained the two results that were left. The client's records
of a `burst` were wrong (fixed). Three mentions lost at a power cut soon after a restart of Zulip
are RabbitMQ's documented behaviour.

Open item 235 has what is left.
