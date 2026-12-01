# Mattermost under hydo: posts and threads with PostgreSQL

Mattermost (github.com/mattermost/mattermost) is a team chat server. Its users post messages into
channels, reply in threads, and react to posts. This example runs one Mattermost server and its
PostgreSQL database from the official images in one guest of hvx on the bare-metal machine, and
looks for bugs that nobody reported.

## The short answers

- **What was found?** Two candidates, posted together as
  [mattermost/mattermost#40517](https://github.com/mattermost/mattermost/issues/40517), both about the channel counts behind the unread counts. The first: **A change of a channel's header at the same
  time as new posts loses the posts from the channel's message count.** A member's unread count is
  the channel's `TotalMsgCount` minus the count at the member's last view, so the lost posts never
  show as unread. The header change reads the channel row and writes the whole row back, the
  counters included, over the increments of the posts that committed in between. It needs no
  fault: 8 clients at once lost 2 of 42 posts of one channel.
- **A second candidate, in the same report, with the same symptom.** A post is saved in one transaction,
  and the channel's counters are raised by a separate statement after the commit, whose error is
  only logged. When the database stops answering in that moment, the post is answered 201 but
  never counted. One fault showed it: 65 % of the database's answers lost for 15 s.
- **What held?** Every acknowledged post, reply, deletion and reaction was in the database as
  acknowledged, and none was stored twice. Every thread's reply count matched its replies.
  Mattermost answered after every heal, except when hydo gave up restarting it (section "What
  hydo lacked").
- **What did hydo lack?** A restart of a service during a fault of its database gives up before
  the fault heals, and a replay of one schedule with a power cut ended once with a harness error.

## The version

Mattermost Team Edition 12.1.0, the newest release on 2026-12-01, from the official image
`mattermost/mattermost-team-edition:12.1.0` (amd64
`sha256:fbefa692c4789e526b46abd399d93c0971522a39d7c087408377a080f8655bf9`), with PostgreSQL
16.16. The code of the finding is the same on `master` at `a956d5dacd` (2026-11-30). The runs
used hydo built from `main` at `4dc8e268` on hvx.

## The promises

Unconfirmed by the owner; taken from Mattermost's API and code:

- A post, a reply, a deletion or a reaction that the API answered with 200 or 201 is stored as
  answered, once.
- A channel's `TotalMsgCount` and `TotalMsgCountRoot` count its posts (joins and leaves excepted,
  `ExcludesFromChannelMessageCount`). A member's unread count is `TotalMsgCount` minus the
  member's `MsgCount` (`server/channels/store/sqlstore/channel_store.go:933`).
- A thread's reply count is the number of its replies that are not deleted.
- The server answers again after a fault ends.

## The project

`../docker-compose.yaml` has the shape of Mattermost's Docker deployment (one server, one
database, each data directory on a volume). `hydo/hydo.yaml` runs the same two services, each
data directory on an ext4 file system of its own (`storage:`). The guest has 3,072 MiB. It differs
from production in these places:

- Plugins are off (`MM_PLUGINSETTINGS_ENABLE=false`). The prepackaged plugins need more memory
  and start time than the guest has, and the promises under test do not use them.
- The update check, the security alerts, the diagnostics and the email notifications are off,
  because the guest has no network.
- The configuration is `config.json` in the container's writable layer, as under Docker without a
  volume for `/mattermost/config`.

## The workload

The test client `mmc` (`../client`, Go, net/http, one request per command, no retries) creates the
users `admin` and `reader`, the team `hydo` and the channels `c0`, `c1` and `c2` during
provisioning. Then, as the user `admin`, in a channel that the seed picks:

- `parallel_driver_post`: a new root post `p<id>`;
- `parallel_driver_reply`: a reply `r<id>` to a root post of the channel;
- `parallel_driver_delete`: the deletion of a post of the channel;
- `parallel_driver_react`: a reaction on a post of the channel;
- `parallel_driver_header`: a change of the channel's header, as a channel administrator or an
  integration makes it.

An answer of 200 or 201 acknowledges a write, 400, 403 and 404 fail it, and every other answer or
a timeout leaves it unknown. Each write is in the history `mm` and in the file `/data/mmc/ops`.

## The checks

- `mm` (a messages check with `acked_outcome`, `effect: recorded`): `mmc readback` reads every
  post, reply, deletion and reaction from the database and writes its final state. An
  acknowledged write that is not there, or a post stored twice, breaks it.
- `final_channel_counts.sql`: each channel's `TotalMsgCount` and `TotalMsgCountRoot` equal a count
  of its posts.
- `final_channel_last_post.sql`: each channel's `LastPostAt` is at least its newest post's
  `CreateAt`.
- `final_thread_counts.sql`: each thread's `ReplyCount` equals its replies that are not deleted,
  and every root post with a reply has a thread.
- `eventually_serves`: the server answers its ping 180 s after the heal.
- The error-log scan of both services.

## Without faults, and the regressions

The example's final build (with `term` in `faults:`) passed `disk=none | run` twice with
`fp=a364566039613dc5`: 78 acknowledged writes and 25 header changes. Its two regressions expect a
violation:

- `hydo/regressions/channel-count-loses-posts-after-a-pause.schedule` (finding 1) failed twice
  with `fp=c6216972c89ce6f6`, `c0 totalmsgcount=16 posts=19`.
- `hydo/regressions/post-uncounted-after-a-failed-counter-update.schedule` (finding 2) failed
  twice with `fp=c833edef8fe77dfd`, `c2 totalmsgcount=7 posts=9` and `c1 totalmsgcount=4 posts=5`. With
  the header changes in this workload, both findings can lose these counts; RESULTS.md's table
  of finding 2 has the runs without them.

The fingerprints of the sections below are of the builds before `term` was added to `faults:`.

## What was found

### 1. A header change at the same time as new posts loses the posts from the channel's count

A new post raises the channel's counters in the database:
`UPDATE Channels SET TotalMsgCount = TotalMsgCount + :count ...`
(`server/channels/store/sqlstore/post_store.go:322-338`). A change of the channel through
`PUT /api/v4/channels/{id}/patch` reads the channel (`server/channels/api4/channel.go:572`,
served from the channel cache when it is there), applies the patch to a copy
(`server/channels/app/channel.go:1137-1138`), and writes every column back:
`UPDATE Channels SET ... LastPostAt=:LastPostAt, TotalMsgCount=:TotalMsgCount, ...
TotalMsgCountRoot=:TotalMsgCountRoot ...`
(`server/channels/store/sqlstore/channel_store.go:874-910`). A post that commits between the read
and the write loses its increment, and nothing counts it again.

The runs:

| schedule | image | result | fingerprint |
|---|---|---|---|
| `disk=none \| run` | 8 commands at once, 6 a round | `c1 totalmsgcount=40 posts=42`, twice | `ccf2f989d8ea0ff0` |
| the same | the same, no header command | OK, 234 commands | `b4373a7c65ed5ab9` |
| `disk=none \| run P=mm@4+17 W=3cc7df19,p1,q2,r1000` | the example | `c0 totalmsgcount=16 posts=19`, twice | `26ae95e01f20fa7c` |
| the same | the example, no header command | OK | `2a3c0db66632c207` |
| `disk=none \| run W=3cc7df19,p1,q2,r1000` | the example | OK | `5fa89895f6d3cc47` |
| the same with `P=mm@4+5` or `P=mm@4+2` | the example | OK | `32a733578139384d`, `951e6e82d608f615` |

The pause of 17 s makes the queued posts and header changes run together when the server
resumes. The busier workload needs no fault. The same full-row write is reached by every other
caller of `UpdateChannel`, such as renames, and purpose changes. A fix leaves the counters and
`LastPostAt` out of the row's update, since posts raise them with their own statement.

Found blind in 4 of the first 20 seeds (3, 5, 16 and 20); each had a pause of `mm` or `db`.

### 2. A post whose counter update fails after the commit is never counted

`SaveMultiple` commits the post's transaction (`post_store.go:317-320`), then raises the
channel's counters and `LastPostAt` with a separate statement on another connection
(`post_store.go:322-338`). When that statement fails, Mattermost logs "Error updating Channel
LastPostAt." (`post_store.go:336`) and answers 201. The post is stored and never counted, and the
channel's `LastPostAt` stays behind it. The statement runs with the query timeout of 30 s
(`sqlx_wrapper.go:209-211`).

The runs are on the example's image without the header command, so that finding 1 cannot cause
them:

| schedule | result | fingerprint |
|---|---|---|
| `disk=none \| run O=db-mm@0-29:resp:loss,65% W=c59e8b3b,p1,q2,r500` | `c2 totalmsgcount=9 posts=10`, twice; the log has the warning with `context deadline exceeded` | `fe5939cd9a72c109` |
| `disk=none \| run W=c59e8b3b,p1,q2,r500` | OK | `f251ed93f3af9f27` |
| the loss for 5 s only (`O=db-mm@10-20`), 30 % loss, or a delay of 2 s | OK | `e6829c19fea321b1`, `317ca124e153ea10`, `610261aa4678df39` |

Found blind in seeds 32 and 55 of the second round. Seed 32 needed a power cut of the whole guest
during such a loss (`disk=cut dseed=0 | run K=mm@26+2 C=60 O=db@54-60:resp:loss,55%
W=680546dd,p4,q1,r1000 L=mm@34+1`, `c1 totalmsgcount=3 posts=4` and `lastpostat=1767225711498
max=1767225728366`, `fp=1832315cfbc8528c`). A crash of the server between the commit and the
statement leaves the same state. A grid of 62 kills 0 to 60 ms after a post was sent
(`--reactive-at mm.post_sent@20 --react-delays 0..60/2 --react-actions kill-now`) did not hit
that window. A fix runs the counter update inside the post's transaction.

### Not bugs

- A retried post with the same `pending_post_id` after a restart of the server would be stored
  twice: the server remembers pending ids in memory for a time
  (`server/channels/app/post.go:125`, "idempotent within a caching window"). The client does not
  retry, so no run tested it.

## The duplicate searches

github.com/mattermost/mattermost issues on 2026-12-01, for `TotalMsgCount`, `msg_count`, `unread
count header`, `channel header unread`, `unread badge missing`, `message count race`,
`PatchChannel race` and `lost update channel`. Nothing names the cause. #24587 "unread message
count value is negative" (closed in 2023 without a cause, MM-54530) has the symptom that a
channel count below a member's count gives.

## The explorations

| round | image | schedules | failures |
|---|---|---|---|
| 1, `--strategy process --storage-faults`, seeds 1-20 | the example | 20 | 4, finding 1 |
| 2, the same, seeds 21-60 | without header changes | 40 | 2 finding 2, 2 restarts that hydo gave up |
| a reaction grid, `--reactive-at mm.post_sent@20`, `kill-now` of each service | without header changes | 62 | none |
| 3, the same with `term` in `faults:`, seeds 61-90 | without header changes | 30, 6 with a graceful stop | 1, a restart that hydo gave up |

Directed graceful stops of each service (`K=mm@20+3:term`, `K=db@20+3:term`) passed. The faults
were kills, pauses, network faults, one service's power loss, power cuts of the whole
guest with and without a write cache, and clock steps of up to 30 days back and 300 s forward.

## What hydo lacked

- **A restart that waits for the heal.** Mattermost exits when it cannot reach its database at
  its start. After `L=mm` or `K=mm` during a loss on the link to the database, or while the
  database was down, hydo restarted it once and then ended the run with `ERROR mm restart failed`
  (seeds 23 and 48 of the second round,
  `disk=none | run N=db-mm@40-60:loss,90% L=mm@39+3 W=3cab7453,p1,q2,r500`). Docker's
  `unless-stopped` restarts it until the database answers.
- **The same result for one schedule.** The replay of seed 32 ended once with `ERROR harness
  recovery vm`, and once with the violation the exploration found. During the first replay the
  bare-metal machine had 2 GiB of free memory; two other runs that hour ended with `ERROR harness
  boot vm` and without a `result.json`.
- **The output of a command that succeeded.** A run keeps the output of the commands that failed
  only, so the header changes' answers were not visible. The client writes an event per answer
  instead (`mm.header_changed`, `mm.header_refused`).

## Time

About four hours: one for the setup to a clean run, two for the explorations and the directed runs, one for the write-up. A run took 7 to 15 s of engine time, and the 40 seeds of the second
round took 14 minutes on one worker.

## Summary (moved from AGENTS.md)

**Mattermost with PostgreSQL (M414, tentative number).** Mattermost Team Edition 12.1.0 and
PostgreSQL 16.16 from the official images in one hvx guest of 3,072 MiB, in
`hydo/onboard/examples/mattermost` (RESULTS.md). A Go client posts, replies, deletes, and reacts in
three channels while a channel administrator changes the headers. A messages check with `acked_outcome`
judges the writes, and SQL checks compare each channel's counters and each thread's reply count
with the posts. Two candidates, not posted:

- A header change at the same time as new posts writes back the channel's old `TotalMsgCount`,
  so the posts never count as unread (`channel_store.go:874-910` over `post_store.go:322-338`).
  It needs no fault with 8 clients at once (`disk=none | run`, `ccf2f989d8ea0ff0`), and a pause of
  17 s shows it with the example's workload (`disk=none | run P=mm@4+17 W=3cc7df19,p1,q2,r1000`,
  `26ae95e01f20fa7c`). Without header changes it passes.

- A post whose counter statement fails after the commit is never counted
  (`post_store.go:322-338`): 65 % of the database's answers lost for 15 s showed it
  (`disk=none | run O=db-mm@0-29:resp:loss,65% W=c59e8b3b,p1,q2,r500` without header changes,
  `fe5939cd9a72c109`).

Every acknowledged write held. Open item 215 has what is left.
