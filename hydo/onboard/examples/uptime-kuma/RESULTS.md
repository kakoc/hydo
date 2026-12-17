# Uptime Kuma under hydo: the monitoring tool with SQLite

Uptime Kuma (github.com/louislam/uptime-kuma) is a self-hosted monitoring tool in Node.js. A
user adds monitors, and each monitor keeps a history of heartbeats: up or down, with a time and a
message. A push monitor gets its heartbeats from the monitored program, which calls a URL. This
example runs Uptime Kuma as its `compose.yaml` deploys it, in one guest of hvx on the bare-metal
machine, and looks for bugs that nobody reported.

## The short answers

- **What was found?** One candidate, not posted: a power cut rolls back monitors, renames and
  heartbeats that the server acknowledged (section "What was found").
- **What held?** Every acknowledged monitor, rename, delete and heartbeat under kills, graceful
  stops, pauses, network faults and clock steps (section "The explorations").
- **How far did `hydo onboard --auto` get?** Step 4 of 5, in 3 minutes 59 seconds. Its plan
  wrote to the first start's database page, and the trial write stopped the run (section "How
  far `hydo onboard --auto` got").
- **What did hydo lack?** A driver for `Socket.IO`, the only API that adds monitors, and the
  first start's database choice (section "What hydo lacked").

## The version

Uptime Kuma 2.5.13, the newest release, from the image `louislam/uptime-kuma:2` (linux/amd64
`sha256:42cb991ea7745dfe700576731794746bc625b7a694ebd2eb0c7e75cd3c120a2f`; the server prints
`Uptime Kuma Version: 2.5.13` at its start). The source was read at the tag `2.5.13`. The default
branch is the 3.0 beta now, with another sign-in.

## The promises

- A monitor that the server acknowledged (`{ok: true}` to the event `add`) stays, with its last
  acknowledged name.
- A delete that the server acknowledged stays.
- A heartbeat that the push API answered `{ok: true}` for is in the monitor's history.

## The workload

The page of Uptime Kuma drives the server through `Socket.IO` events, and so does the test client
`ukc` (`client/`, Go, standard library only, with its own WebSocket and `Socket.IO` code in
`client/ws.go`). `first_init` makes the first user (the event `setup`) and keeps its sign-in
token. Each command `parallel_driver_add` adds one push monitor, pushes two to four heartbeats to
it (`GET /api/push/<token>?status=up&msg=<key>`), and in some commands renames it (the event
`editMonitor`) or deletes it (the event `deleteMonitor`). A command that deletes its monitor
pushes no heartbeats, because a delete takes the monitor's history with it.

## The checks

- `writes` (a messages check with `acked_outcome`): `ukc readback` signs in, reads the monitors
  from the event `monitorList`, and reads each monitor's heartbeats (the event
  `getMonitorBeats` over ten years, so that a clock step hides no heartbeat).
- `eventually_serves`: within 300 s of the heal, a new monitor is added and takes a heartbeat.

## Without faults

`disk=none | run` passed: 46 commands, 184 acknowledged writes read back
(`fp=0d1249b095e159cd`).

## What was found

### 1. New: a power cut rolls back monitors, renames and heartbeats that the server acknowledged

`Database.initSQLite` sets `PRAGMA journal_mode = WAL` and `PRAGMA synchronous = NORMAL`
(`server/database.js:460` and `473` at the tag; `467` and `480` on `master` at `43ee942`). The
comment before the second line says that the setting keeps a power failure from corrupting the
database. It does, but in WAL mode it does not keep the last commits: SQLite syncs the WAL only
at a checkpoint. The server answers `{ok: true}` after a commit that is still in the page cache.

| schedule | verdict | fingerprint |
|---|---|---|
| `disk=none \| run C=20` | VIOLATION `writes.acked-outcome`: 22 of 119 judged writes lost (3 monitors with their 3 renames, 16 heartbeats) | `07d1907bb1c13b39` (twice) |
| the same with `synchronous = FULL` in `server/database.js` | OK, 119 judged | `6b1714bd1494cfd9` (twice) |
| `disk=none \| run K=uptime_kuma@10+2` | OK | `d3bf86c4a2d3b55a` |

A monitor that a user added just before an outage is gone after it, so nothing watches that
service and nothing says so. The issues hold no report of it (the searches are in the
candidate's file, outside the repository).
`regressions/power-cut-rolls-back-monitors.schedule` replays it.

## The explorations

`hydo explore --seeds 1-20 --strategy process --no-shrink` took 577 s with one worker. 6 of 20
schedules failed, all with a power cut: seeds 1, 5, 8, 12, 17 and 20 lost 12, 16, 4, 19, 9 and
5 judged writes. They were heartbeats, two monitors (seed 1), and renames; one rename came back
as the monitor's old name (seed 5). The seventh schedule with a power cut, seed 6, lost nothing.
The 13 schedules without a power cut had kills, graceful stops, pauses, network faults and clock
steps, and passed. The exploration ran with the client before its last change, one field of the
monitor that a push monitor does not use (`dns_resolve_server`); the runs in the other sections
ran with the client of this folder.

## How far `hydo onboard --auto` got

`hydo onboard --auto` ran in a copy of the tag `2.5.13`. It stopped at step 4 of 5, 3 minutes 59
seconds after the start:

| step | what happened | time |
|---|---|---|
| 1, the client | The route scan chose `POST /setup-database` (`server/setup-database.js:170`), with a guessed body. | under 1 s |
| 2, the images | The image was fetched by digest. | 7 s |
| 3, the build | The image was built: root 2496 MiB, data 512 MiB. | 132 s |
| 4, the run without faults | `hydo-drive init`'s trial write got `400 "Invalid dbConfig"`, and the run stopped with `ERROR provision failed`. | 99 s |

`/setup-database` is the page of the first start, where a person chooses SQLite or MariaDB.
Until then the server serves only that page.

## What hydo lacked

- The route scan sees only Express routes. Uptime Kuma's monitors, users and settings are
  `Socket.IO` events (`socket.on("add", ...)` in `server/server.js:743`), which no scan reads, and
  `hydo-drive` speaks no `Socket.IO`.
- The scan took the first `POST` route, the first start's database page, which is no data
  route.
- The first start waits for a person to choose the database. The variable
  `UPTIME_KUMA_DB_TYPE=sqlite` skips the page (`server/setup-database.js:98`); `--auto` does not
  know it.
- A `Socket.IO` client must wait for the server's first event before it sends one: Uptime Kuma
  registers its handlers after `await sendInfo(socket)` and drops an event that comes earlier
  (issue #7710 reports the same for the event `login`).

## Summary

Uptime Kuma 2.5.13 (Milestone 436, tentative number): `hydo/onboard/examples/uptime-kuma`
(RESULTS.md). One container with SQLite, as `compose.yaml` runs it, with the first start's
database choice in its environment. A Go client with its own `Socket.IO` code adds, renames and
deletes push monitors and pushes heartbeats; the checks read every monitor and heartbeat back.
One candidate, not posted:

- New: a power cut rolls back monitors, renames and heartbeats that the server acknowledged,
  because SQLite runs in WAL mode with `synchronous = NORMAL` (`C=20`; `FULL` passes).

Open item 239 has what `hydo onboard --auto` lacked.
