# Rocket.Chat under hydo: the team chat server with MongoDB and NATS

Rocket.Chat (github.com/RocketChat/Rocket.Chat) is a team chat server in Node.js. Users send
messages into channels, direct rooms and threads, and edit and delete them. Each member of a
room has a subscription that keeps the member's unread count and last read time. This example
runs Rocket.Chat as its Compose files deploy it, with MongoDB and NATS, in one guest of hvx on
the bare-metal machine, and looks for bugs that nobody reported.

## The short answers

- **What was found?** Three candidates, not posted.
  1. **New: a send that fails after its insert is answered as refused, stays in the room, and
     is never counted.** When MongoDB fails between the message's insert and the updates of the
     room and the subscriptions, the API answers 400, but every member sees the message. The
     room's message count, the thread's reply count and the unread counts never include it, and
     a resend with the same `_id` is refused with a `TypeError`. A MongoDB restart during sends
     is enough (`regressions/send-failed-after-insert-*.schedule`).
  2. **Held back: a message that arrives while its reader marks the room read stays counted as
     unread.** The send raises the other members' unread counts after the insert, with no test
     of their last read. A read between the two steps is undone. No fault is needed
     (`regressions/unread-after-a-concurrent-read.schedule`).
  3. **New: an edit of a thread's first message undoes a concurrent change of the thread's reply
     count.** The edit writes back every field that it read before, the reply count among them.
     A reply deleted, or a reply sent, during the edit is lost from the count. No fault is
     needed (`regressions/thread-count-undone-by-parent-edit.schedule`, Milestone 441).
- **What held?** Every acknowledged send, edit and delete, and no send stored twice, under
  kills, graceful stops, pauses, network faults, power cuts and clock steps (section "The
  explorations").
- **How far did `hydo onboard --auto` get?** Step 1 of 5, in about 2 minutes: it found no
  service that it can write to (section "How far `hydo onboard --auto` got").
- **What did hydo lack?** A write-route scan for Rocket.Chat's `API.v1.addRoute` routes, and a
  sign-in step of `hydo-drive` that takes a token from a login answer (section "What hydo
  lacked").

## The version

Rocket.Chat 9.0.1, the newest release on 2026-12-15 (tag `9.0.1`, commit `fbf8410`), from the
image `docker.io/rocketchat/rocket.chat:9.0.1` (amd64
`sha256:7e379c43fa147714a3bcbe46dc5cb7da63fc38f6e80ceba75d40368b3ec3f60d`). MongoDB is
`mongodb/mongodb-community-server:8.2-ubi8` (amd64
`sha256:60ae83506b1e26a4e450abc06558d6762bf76a654da9ae1f2bff6bde4614dfc1`), and NATS is
`nats:2.11-alpine`. `hydo/fetch-images.sh` fetches each image by its digest. The code of each
finding is the same on the default branch `develop` (`ba1d9c40`, 2026-12-15). The runs used hydo built
from the campaign's tree on hvx.

Two changes were needed before Rocket.Chat took a message in the guest:

- **MongoDB 8 needs AVX.** On hvx's default CPU model (x86-64-v2), `mongod` stops with
  `SIGILL`. The example sets `guest.cpu: v3`.
- **An air-gapped workspace without a license refuses every message.** A workspace without a
  license is restricted when its last statistics report to Rocket.Chat's cloud is 10 days old,
  and one that never sent a report is restricted from its first start
  (`ee/packages/license/src/AirGappedRestriction.ts`). The guest has no network, so every send
  was answered `HTTP 400 {"success":false,"error":"restricted-workspace"}`. The example mounts a changed copy of the bundle's
  `AirGappedRestriction.js` (`hydo/airgap/`, two lines marked `hydo:`): the workspace counts
  as one whose statistics reached the cloud today. A test of an unlicensed Rocket.Chat 7 or
  newer without network access needs the same change or a license.

## The promises

Unconfirmed by the owner; taken from Rocket.Chat's REST API and its data model:

- A message that `chat.sendMessage` acknowledged stays, with its last acknowledged edit, unless
  an acknowledged delete removed it, also after a crash or a power cut.
- A send that the client repeats with the same `_id` stores one message.
- A room's message count (`msgs`), last message and thread counts match its messages.
- A member's unread count of a direct room counts the other member's messages after the
  member's last read.

## The project

`hydo/hydo.yaml` follows the Compose files of RocketChat/rocketchat-compose
(`compose.yml`, `compose.database.yml`, `compose.nats.yml`):

- `mongodb`: a replica set `rs0` of one member, with 896 MiB of storage and a WiredTiger cache
  of 512 MiB. The one-shot job `mongodb_init` starts the replica set, as the Compose file's
  `mongodb-init-container` does.
- `nats`: the transporter of Rocket.Chat's services.
- `rocketchat`: the server, with the first administrator from `ADMIN_USERNAME` and
  `ADMIN_PASS`, the setup wizard marked done, and the API's request limits off.

The guest has 4,096 MiB of RAM.

## The workload

`../client` is the test client `rcc`, in Go. `first_init` signs in the administrator, makes five
users, the channel `hydo` and three direct rooms. The parallel drivers:

| command | what it does |
|---|---|
| `send` | a new message into the channel or a direct room, sent again with the same `_id` while the answer is not certain |
| `reply` | a reply in the thread of a live message |
| `edit` | an edit of a live message by its author |
| `delete` | a delete of a live message by its author |
| `read` | a member marks a direct room read |
| `burst` | five users send at the same moment, then reply in one thread at the same moment |
| `dmrace` | a send into a direct room while its other member marks the room read 0 to 40 ms later |
| `threadrace` | a parent and one reply in its thread; then the reply's delete or a second reply, and 0 to 60 ms later the parent's edit |

Each write's history records name the process `<command>#<key>`, because `burst`, `dmrace` and
`threadrace` have several writes of one command in flight. Before Milestone 441 (tentative
number) they named the command alone, and the history paired an answer with the last invocation
of the command (`hydo guide messages`).

## The checks

- `writes` (`type: messages`): `rcc readback` reads every message of the run from MongoDB. Every
  acknowledged write ends as acknowledged, no refused write took effect, and no send stored more
  than one message (`effects: at-most-one`).
- `counters`: every room's `msgs`, `lastMessage` and thread counts match the messages.
- `retries`: no send that Rocket.Chat refused on a retry with the same `_id` is stored.
- `unread`: every member's unread count of a direct room equals the number of the other
  member's messages after the member's last read (`ls`).
- `eventually_serves`: within 300 s of the heal, Rocket.Chat takes a new message.

## Without faults, and the regressions

`disk=none | run` fails the `counters` check on finding 3 and the `unread` check on finding 2,
twice with `fp=002cb01c3b75944a` (81 commands; Milestone 441's client and folder). The thread
of `m6p` has `tcount` 1 and 2 replies, the thread of `m23p` has `tcount` 1 and none, and `u2 in
d1` has `unread: 2` with 1 message after the last read. Before `threadrace` and the client's
new records, it failed `unread` only (`fp=395fbc6b7099931c` twice), and the folder without
`dmrace` passed twice with `fp=5b544ddb499adf6d` (81 commands, 4 checks held). The
explorations used that folder.

The saved regressions, each `# expect: violation`:

- `send-failed-after-insert-mongodb-restart.schedule`: finding 1, a kill of MongoDB in round 12,
  with the composition of the folder without `dmrace` (a `# commands:` line). On the example's
  image it gave `msgs is 167, with 169 visible messages` (`fp=111ea0727e5243fc`); there the kill
  in round 13 passed. With the client of Milestone 441 (tentative number) it passes
  (`fp=9473aa2863c31140`), and so do kills in rounds 11 to 17 and kills of 1 and 3 rounds in
  round 12. The regression needs a new moment (open item 247).
- `send-failed-after-insert-retry-refused.schedule`: finding 1, the loss of answers, with the
  refused resends (`fp=2cf0b592193ffe54` on the example's image, `fp=ae8b6ac48de2e72c` with
  Milestone 441's client).
- `unread-after-a-concurrent-read.schedule`: finding 2, twelve `dmrace` commands, one at a time
  (`fp=883dc987e2c527d1`, `fp=f350a456c0bb74c1` with Milestone 441's client).
- `thread-count-undone-by-parent-edit.schedule`: finding 3, twelve `threadrace` commands, one at
  a time (`fp=df045f4037fe3b1d`).

## What was found

### 1. New: a send that fails after its insert is answered as refused, stays in the room, and is never counted

`sendMessage` inserts the message (`apps/meteor/server/lib/messages/sendMessage.ts:283`) and then
runs `afterSaveMessage` (line 293), whose hooks raise the room's `msgs`, set its `lastMessage`,
raise the thread's `tcount` and the members' unread counts, and send the notifications. When
MongoDB fails in between, the route answers every error with 400
(`apps/meteor/server/api/ApiClass.ts:841-856`), for example `HTTP 400
{"success":false,"error":"read ECONNRESET"}`. The message stays, and nothing runs the hooks
again. A resend with the same `_id` finds the message, `sendMessage` returns `undefined`
(lines 279-281), and the route fails on it (`apps/meteor/server/api/v1/chat.ts:972`): `HTTP 400
{"success":false,"error":"Cannot read properties of undefined (reading 'starred')"}`.

    disk=none dseed=0 | run K=mongodb@13+2 W=99e55aca,p3,q2,r500

MongoDB is killed in round 13 and starts again 2 rounds later. The run fails twice with
`fp=7937d2d27958c009`: `room c: msgs is 166, with 170 visible messages`. The four thread replies
of one `burst` command were answered `read ECONNRESET` and are all in the room. Without the kill
the composition passes, `fp=ca002e21460c3112`.

    disk=none dseed=0 | run O=rocketchat-*@12-13:resp:loss,65% W=c59e8b3b,p1,q2,r500

For 1 s, 65 % of the answers on Rocket.Chat's links are lost. The run fails twice with
`fp=bb1227d16b56d046`: `room c: msgs is 70, with 71 visible messages`, and the check `retries`
prints `m19 is stored, but the retry of its send with the same _id was refused: HTTP 400
{"success":false,"error":"Cannot read properties of undefined (reading 'starred')"}`. Without
the loss the composition passes, `fp=cec65fcd996dc012`. In exploration seed 63, two tries of one
send overlapped, and the second was refused with `E11000 duplicate key error`.

### 2. Held back: a message that arrives while its reader marks the room read stays counted as unread

`sendMessage` gives the message its time `ts` (`apps/meteor/server/lib/messages/sendMessage.ts:195-196`),
inserts it (line 283), and then runs `afterSaveMessage` (line 293). One of its hooks raises the
unread count of every other member with a plain `$inc`
(`apps/meteor/server/hooks/messages/notifyUsersOnMessage.ts:117-119`). A read
(`packages/models/src/models/Subscriptions.ts:187-217`) sets `unread: 0` and `ls` to the current
time. When the read comes between the insert and the increment, the increment is applied after
the read, and the member's count is 1 for a message older than the member's last read. The
next read clears it.

    disk=none | run W=:p1,r1000,cparallel_driver_dmrace,0.0.0.101,1.1.0.102,2.2.0.103,3.3.0.104,4.4.0.105,5.5.0.106,6.6.0.107,7.7.0.108,8.8.0.109,9.9.0.110,10.10.0.111,11.11.0.112

The run fails twice with `fp=883dc987e2c527d1`: `u5 in d3: unread is 1, with 0 messages of the
other member after the last read`. The contrast is the same twelve rounds with the send and the
read in separate commands, one after the other. It passes, `fp=828ffa9c74b9aa6e`.

A realistic trigger needs no fault: one person sends into a direct room, and the other
person's client marks the room read at the same moment, for example because the room is open.

It is held back: the count is wrong by one, and only until the member reads the room again.

### 3. New: an edit of a thread's first message undoes a concurrent change of the thread's reply count

A thread's first message, its parent, keeps the reply count `tcount`, the time of the last reply
`tlm` and the followers `replies`. The edit reads the whole message
(`apps/meteor/server/meteor-methods/messages/updateMessage.ts:19`), copies it
(`apps/meteor/server/lib/messages/updateMessage.ts:27`), and writes every field back with
`$set` (lines 79-87). A reply's delete in between lowers `tcount` with `$inc`
(`apps/meteor/server/lib/messages/deleteMessage.ts:109`), and the edit's write puts the old
value back: the thread shows 1 reply and has none. A new reply in between is lost from `tcount`
and `replies` the same way (`apps/meteor/server/lib/messaging/threads/functions.ts:26`). The
default branch `develop` (`2a65dc6a`, 2026-12-17) has the same steps.

This was exploration seed 52 (open item 235). Its thread parent `m1b4` with `tcount` 1 and no
reply had a reply `m8`, which a `delete` command removed while an `edit` command edited `m1b4`.
The two requests started 10 ms apart, and their answers came 120 ms and 170 ms later. On the
example's folder without `dmrace` and with the client of Milestone 433, the seed's schedule fails
twice with `fp=eae37d3fb1cddf27` (`the thread of "hydo-m1b4-0 v2 harbour garden window" has
tcount 1 and 0 visible replies`). Campaign J's build gave `fp=3f779f9c2f478184`. The same composition without the faults passes
(`fp=ed31a6b03f237253`): the race needs the two requests within some 30 ms of each other, and
the clock step of round 4 moves the requests of round 6.

The command `threadrace` stages the race without faults. It sends a parent and a reply in its
thread. Then it deletes the reply or sends a second one, and edits the parent 0 to 60 ms later. Twelve of them, one
at a time:

    disk=none | run W=:p1,r1000,cparallel_driver_threadrace,0.0.0.201,1.1.0.202,2.2.0.203,3.3.0.204,4.4.0.205,5.5.0.206,6.6.0.207,7.7.0.208,8.8.0.209,9.9.0.210,10.10.0.211,11.11.0.212

The run fails twice with `fp=df045f4037fe3b1d` and three broken threads: `m1p` and `m10p` have
`tcount` 1 and no reply (an undone delete), and `m8p` has `tcount` 1 and 2 replies (an uncounted
reply). With the edit first and the delete or the reply 0 to 40 ms later, the same twelve rounds
passed (`fp=c44ab8833c5dfc25`). The delete and the reply change `tcount` some 10 to 50 ms after
their start, after the edit's write.

A realistic trigger needs no fault: one person corrects the first message of a thread while
another deletes a reply or replies. The count stays wrong by one from then on, because later
replies and deletes change it with `$inc`, and an uncounted reply's author does not follow the
thread. It is a candidate
(`regressions/thread-count-undone-by-parent-edit.schedule`).

## The duplicate searches

`gh search issues` in RocketChat/Rocket.Chat on 2026-12-15:

- Finding 1: "reading 'starred'", "starred undefined", "sendMessage retry", "message sent twice
  error", "failed to send but", "E11000 rocketchat_message", "message error resend",
  "ECONNRESET sendMessage", "msgs count wrong", "thread count wrong". #16291 (closed, 2020) has
  the same `starred` error from `sendMessage` returning nothing, for a message with an `alias`
  and no retry. #41450 (open) is a to-do for retries in the federation bridge.
- Finding 2: "unread stuck", "unread badge read", "unread count wrong", "unread after read",
  "unread persists", "phantom unread", "unread reappears", "unread race condition". #20657 and
  #19121 (open) are counters that never reset, #21154 and #25656 (closed) thread counters after
  a deleted reply, and #15471 (closed) a read that the client did not send.

## The explorations

On hvx, the folder without `dmrace`, `--workers 2 --no-shrink`, 72 schedules in 53 minutes:

| seeds | strategy | failures | judged |
|---|---|---|---|
| 1-24 | random | 1 | finding 2 (seed 15: a `send` and a `read` of one direct room overlapped) |
| 25-48 | swarm | 1 | finding 1 (seed 44: a kill of MongoDB) |
| 49-72 | process | 9, each reproduced | finding 1 (seeds 55 and 63), 6 check limits, finding 3 (seed 52) |

- The check limits: seeds 49, 54, 56, 59, 64 and 72 each step the clock back (30 s to 30
  days). `counters` takes the newest message by its time `ts`, and `unread` counts the messages
  after the last read time `ls`. After a step back, the last message sent has an older `ts`
  than earlier ones, so both checks fail without a bug. They should leave out runs with a
  backward step (open item 235).
- Seed 52 (`disk=cut dseed=0 | run K=nats@22+5 C=40 P=nats@31+8 T=4:300
  O=nats@11-18:resp:delay,924ms W=adbbc231,p4,q3,r500`, `fp=3f779f9c2f478184`) ends with a
  thread parent whose `tcount` is 1 and which has no reply. Its `tlm` equals the time of a reply
  that is stored under another parent. Milestone 441 (tentative number) explained it as finding
  3: the parent's only reply was sent in the same millisecond as that other reply, and its
  delete overlapped the parent's edit.

The 61 other schedules held every check: kills, graceful stops and pauses of each service, loss,
delay and one-way loss on every link, power cuts, and clock steps forward.

## How far `hydo onboard --auto` got

From a folder with the merged Compose files of RocketChat/rocketchat-compose:

- The import wrote `hydo/hydo.yaml` with 5 services in about 1 minute.
- Step 1 of 5 stopped: "no service has an API that hydo-drive can write to by itself". There
  was no resource for `rocketchat`, for `mongodb` (no known protocol), or for `nats`
  (Rocket.Chat uses plain NATS, without JetStream). The whole run took about 2 minutes.
- With Rocket.Chat's source in the folder, `hydo rules scan --kind writes` finds 4 write routes
  in 8,828 files (MCP and OAuth). It does not read the REST API's routes, which Rocket.Chat
  declares with `API.v1.addRoute` and `API.v1.post('chat.sendMessage', ...)`.
- A resource written by hand does not help either: every write needs the headers `X-User-Id`
  and `X-Auth-Token` from the answer of `POST /api/v1/login`, and a plan's headers are fixed
  text.

It reached no finding.

Milestone 434 (tentative number) ran `--auto` again on the same folder:

- Step 1 drove `Rocket.Chat` (`r0`): `hydo-drive` signs in with `POST /api/v1/login` and sends
  `data.userId` and `data.authToken` as `X-User-Id` and `X-Auth-Token`, sends messages to
  `GENERAL` with the item's id as `_id`, and compares the room's `msgs` with its messages. The
  service's `env:` got the admin and six settings. On the source, the scan finds 328 write
  routes, `chat.sendMessage` among them.
- Step 4, the run without faults, stopped in 2 minutes: the import starts `rocketchat` first and
  MongoDB after it is ready, because the Compose files have no `depends_on`, so `rocketchat`
  exited (open item 236).
- With the example's services and `--auto`'s plan, workload and checks: without the changed
  `AirGappedRestriction.js` the trial write stopped the run, and the diagnosis named the
  air-gapped restriction (`restricted-workspace`) with the hint. With it, the run without faults
  passed with 33 commands (`fp=e3b4493d602772ba`). An
  exploration of 20 schedules (`--workers 2`, 10 minutes) failed 2:
  the room counted 19 messages and held 20 (seeds 7 and 18, `fp=1beb3a23d9e31d1c` and
  `fp=19f86c698ea5b918`). That is the symptom of finding 1, a stored message never counted,
  here after a pause or kill of `Rocket.Chat` itself.

Milestone 435 (tentative number) ran `--auto` once more, on a copy of the folder whose Compose
file mounts the changed `AirGappedRestriction.js` into `rocketchat`:

- The import started MongoDB, NATS and the replica set's `rs.initiate` before `rocketchat`. The
  two MongoDB containers that run once became jobs, and the guest got `guest.cpu: v3`.
- The run without faults passed with 33 commands (`fp=bc8978b9831e32b2`).
- The exploration of 20 schedules (`--workers 1`, 30 minutes) failed 1: the room counted 23
  messages and held 24, after a kill of MongoDB (seed 1, `fp=3ed1bc670455d3e7`). That is the
  symptom of finding 1. `--auto` took 41 minutes in all.

The same milestone made `counters` and `unread` leave out their comparisons by time after a clock
step back (`$HYDO_FAULTS`), the 6 check limits of the process exploration above. On seed 49,
with the changed client, `unread` was not judged, and `counters` found 71 of the 73 messages of
the room `c` counted (`fp=0036a53a29a27f18`), the symptom of finding 1.

## What hydo lacked

- **A write-route scan for `API.v1.addRoute`.** Rocket.Chat declares its REST routes through its
  own API object, so the scan finds none of them, and `--auto` has no resource for the server.
- **A sign-in step in `hydo-drive`.** Rocket.Chat's API takes a user id and a token that a login
  answer gives. `hydo-drive`'s headers are fixed text, so it cannot sign in.
- **A test of a workspace that needs its vendor's cloud.** Nothing in `hydo build --check` or the
  run's diagnosis named the air-gapped restriction: every send answered 400
  `restricted-workspace`, and only Rocket.Chat's source explained why.

## Summary (moved from AGENTS.md)

**Rocket.Chat 9.0.1 with MongoDB 8.2 and NATS 2.11 (M433, tentative number).** Rocket.Chat runs
as its Compose files deploy it, in one hvx guest of 4,096 MiB with `guest.cpu: v3`, in
`hydo/onboard/examples/rocketchat` (RESULTS.md). One file of the image is replaced, because an
unlicensed workspace without network access refuses every message. A Go client sends, retries,
replies, edits and deletes messages, and marks direct rooms read; the checks read every message
back and compare the rooms' counters and the members' unread counts. Three candidates, not posted:

- New: a send that fails after its insert is answered 400 but stays in the room, the room's and
  thread's counters and the unread counts never include it, and a resend with the same `_id` is
  refused (`K=mongodb@13+2`).
- Held back: a read of a direct room between a message's insert and its counter update leaves
  an unread count of 1 for a read message, without any fault.
- New (Milestone 441, tentative number): an edit of a thread's first message writes back the
  reply count that it read. A reply's delete or a new reply during the edit is lost from the
  count, without any fault.

Open item 235 has what is left.
