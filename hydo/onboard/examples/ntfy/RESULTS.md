# ntfy under hydo: push notifications with a SQLite message cache

ntfy (github.com/binwiederhier/ntfy) is a server for push notifications in Go. A program
publishes a message to a topic with one HTTP request, and phones, browsers and scripts that
subscribe to the topic get it. ntfy keeps each message in its message cache for a while, so a
subscriber that was offline can fetch what it missed with `since=`. This example runs ntfy as its
`docker-compose.yml` deploys it, with the SQLite cache of its install guide, in one guest of hvx
on the bare-metal machine, and looks for bugs that nobody reported.

## The short answers

- **What was found?** No new bug. 220 schedules with kills, pauses, network faults,
  power cuts and clock steps lost no acknowledged message and skipped none in a stream (section
  "The explorations").
- **What held?** The cache and the streams. 5 failures came from a clock step beyond the
  cache's duration, which ntfy documents.
- **How far did `hydo onboard --auto` get?** Step 1 of 5, in 5 seconds: the route scan found no
  route of ntfy. With one plan line written by hand, it reached its exploration in 3 minutes 43
  seconds, and 12 of 20 schedules failed on a loss that ntfy documents (section "How far `hydo
  onboard --auto` got").
- **What did hydo lack?** A reader of ntfy's own router, and the documented loss of the cache in
  memory (section "What hydo lacked").

## The version

ntfy 2.38.4, the newest release, from the image `binwiederhier/ntfy` (linux/amd64
`sha256:109bdc09ada118b9664f1c768b005501ba35a40d7989f26b51751ef5f16e542f`; its label
`org.opencontainers.image.version` says 2.38.4). The source was read at the tag `v2.38.4`
(`69eb1dc`) and on `main` at `550153f`.

## The promises

- A message that ntfy acknowledged (a `200` answer with the message's id) is in the message
  cache, and a poll of its topic with `since=all` returns it.
- A subscriber's stream delivers every acknowledged message of its topic. When the stream breaks,
  the subscriber opens it again with `since=<the last message id>` and gets the messages that it
  missed (`docs/subscribe/api.md`).

## The configuration

The Compose file starts `ntfy serve` with no settings, so ntfy keeps its messages in memory, and
its documentation says that a restart loses them (`docs/config.md`, "Message cache"). The example
sets what the guide's `docker run` sets, `NTFY_CACHE_FILE=/var/cache/ntfy/cache.db`, in the
mounted folder. Two more settings are the test's:

- `NTFY_CACHE_DURATION=8760h`: the explorer steps the clock by up to 30 days, and ntfy deletes
  the messages that are older than the duration, 12 hours by default.
- `NTFY_VISITOR_REQUEST_LIMIT_EXEMPT_HOSTS=10.89.0.0/16`: the client is one visitor, and ntfy
  answered `429 limit reached: too many requests` after its first 60 requests.

## The workload

The test client `ntc` (`client/`, Go, standard library only) speaks ntfy's HTTP API. Each command
`parallel_driver_pubsub` opens the stream `GET /<topic>/json` of a topic of its own and waits for
its `open` event. It then publishes two to five messages to the topic with `PUT /<topic>`, one
after the answer to the one before. When the stream breaks, the subscriber opens it again with
`since=<the last message id>`, or `since=all` before the first message. The command waits up to 60
s for every acknowledged message, and keeps what each opening of the stream delivered, in order,
in a synced file on the data disk.

## The checks

- `writes` (a messages check with `acked_outcome`): `ntc readback` polls each topic with
  `poll=1&since=all` and judges each publish by its message's presence.
- `final_live`: no stream skipped an acknowledged message. ntfy sends each subscriber its
  messages in order (`server/topic.go`, `deliver`), and the messages of a topic are published one
  after another. So when an opening delivers message j, every acknowledged message before j came
  in that opening or an earlier one.
- `eventually_serves`: within 300 s of the heal, ntfy takes a message and returns it from its
  cache.

## Without faults

`disk=none | run` passed: 46 commands, 172 acknowledged publishes read back, and no stream
skipped a message (`fp=96962c3cf978a35a`, with the cache of ten years).

## The explorations

Two blind explorations of the process strategy ran with one worker: seeds 1 to 20 (114 s), and
seeds 21 to 220 (23 minutes, 6.4 s a run). The 220 schedules drew pauses in 168, clock steps in
158, kills in 117, one-way network faults in 75, network faults in 73, graceful stops in 54, and
power cuts in 51. None drew a disk fault.

- No stream skipped an acknowledged message, and no message that ntfy acknowledged was missing
  from its cache after a kill, a graceful stop, a pause, a network fault or a power cut.
- 5 schedules of the second exploration failed, each with the same cause: a step of the clock
  forward by one year (`T=<step>:31536000`). The cache duration was then 8,760 hours, one
  year, so ntfy deleted the messages as expired, which is what it promises. Each failure gave
  the same fingerprint when it ran again. The example's cache duration is now ten years, and
  the first two such schedules pass with it (`eccf19c9fc9fda89` and `b7c64b6abca528c2`).

ntfy's SQLite cache runs with SQLite's defaults, which sync each commit (`docs/config.md`,
"Message cache"), and the power cuts lost nothing.

## How far `hydo onboard --auto` got

`hydo onboard --auto` ran in a copy of the tag `v2.38.4`, on its `docker-compose.yml`. The import
left out the placeholder `user: UID:GID` and gave the two absolute bind mounts empty folders of
the data disk. It stopped at step 1 of 5, 5 seconds after the start: the plan writer found no
route for the service `ntfy`.

With one `resource` written by hand into `hydo/workload/helper_drive.conf` (`write PUT
/hydo-{id} {v}`, `read /hydo-{id}/json?poll=1&since=all`, `expect {v}`), the next run went on:

| step | what happened | time |
|---|---|---|
| 1, the client | The plan was kept. | under 1 s |
| 2, the images | The image was there from the first run. | 1 s |
| 3, the build | Root 256 MiB, data 512 MiB. | 20 s |
| 4, the run without faults | It passed: 33 acknowledged writes read back. | 37 s; 58 s from the start |
| 5, the exploration | 20 seeds of the process strategy: 12 failed, all with the same problem. An acknowledged message was gone after a kill of ntfy. | 164 s; 3 minutes 43 seconds from the start |

The loss is the one that ntfy documents for its cache in memory. `--auto` wrote no
`known-findings.yaml` entry for it.

## What hydo lacked

- The route scan reads no route of ntfy. ntfy matches its paths with regular expressions in its
  own router (`server/server.go`), and a publish is `PUT /<topic>` for any topic name.
- `--auto` does not know that ntfy keeps its messages in memory without `cache-file`, which its
  documentation names as a loss at a restart. The exploration reported that loss 12 times.
- ntfy limits each visitor to 60 requests at once. `hydo-drive` and a client are one visitor, so
  a workload larger than the plan's 33 writes gets `429` answers unless the guest's network is
  exempt.

## Summary

ntfy 2.38.4 (Milestone 438, tentative number): `hydo/onboard/examples/ntfy` (RESULTS.md). One
container with the SQLite message cache of the install guide. A Go client holds subscribers'
streams open, publishes, and opens a broken stream again with `since=`; a final check finds a
stream that skipped an acknowledged message. 220 schedules found no bug. Open item 240 has what
`hydo onboard --auto` lacked.
