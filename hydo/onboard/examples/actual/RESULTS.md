# Actual Budget under hydo: the sync server of a budgeting app

Actual Budget (github.com/actualbudget/actual) is a personal finance app. Each device keeps the
budget in a local SQLite file and sends every change, such as a transaction or a category's
budgeted amount, to a sync server. The server stores the changes of each budget as messages, and
every other device fetches them at its next sync. This example runs the sync server as its
Compose file deploys it, in one guest of the Mac engine, and looks for bugs that nobody reported.

## The short answers

- **What was found?** One candidate, not posted: a crash or a power cut in the first
  milliseconds of a new budget's first sync leaves the budget's message store without a table,
  and every later sync of that budget fails (section "What was found").
- **What held?** Every acknowledged change and budget file upload, under kills, graceful stops,
  pauses, network faults, power cuts and clock steps, and the Merkle trie that the devices
  compare (section "The explorations").
- **How far did `hydo onboard --auto` get?** Step 4 of 5, in 3 minutes over two runs. The
  first run stopped because the root did not fit in the guest's RAM; after a person raised
  `guest.ram_mib`, its plan wrote to a route that the server serves under another prefix
  (section "How far `hydo onboard --auto` got").
- **What did hydo lack?** A client for the sync protocol: protobuf messages with a hybrid
  logical clock's timestamps, after a sign-in (section "What hydo lacked").

## The version

The sync server 26.12.0, the newest release, from the image `actualbudget/actual-server:latest`
(linux/arm64 `sha256:af2439cde6868916f9d12f57c35bf9f3a096ac4c7a57075c17b22876cefa2718`, whose
`app/package.json` says 26.12.0). The source was read at the tag `v26.12.0` (`50f3cd0`) and on
`master` at `8962581` (2026-12-16).

## The promises

- A change that the server acknowledged reaches every device: it is in the budget's messages,
  and the value of the latest timestamp wins.
- A budget file that the server acknowledged is what a new device downloads.
- The Merkle trie that the server sends with each sync agrees with the messages it stores. The
  devices compare it with their own to find what they lack.

## The workload

The test client `acc` (`client/`, Go, standard library only) sets the server's password, signs
in, and uploads the shared budget `hydo`. Its commands send changes as Actual's clients do:
protobuf messages (`POST /sync/sync`) with timestamps of a hybrid logical clock that all commands
share. The messages are not encrypted, and the server does not read their content.

- `parallel_driver_change`: one record of the shared budget, a transaction (its account, date,
  notes and amount) or a category's budgeted amount. A create, one or two edits of the amount,
  and in one command of four a delete (the transaction's tombstone).
- `parallel_driver_file`: one budget file of its own. An upload, a first change synced into it
  (the server then makes the budget's message store), and a second upload.

## The checks

- `writes` (a messages check with `acked_outcome`): `acc readback` reads every message of the
  budgets since the beginning and downloads every file. The last acknowledged value of each
  record and file must be there, unless a later write of unknown outcome replaced it.
- `final_merkle`: for every budget, the hash of the trie that the server sends is the XOR of the
  hashes of the timestamps of the messages that it sends.
- `eventually_serves`: within 300 s of the heal, a new change is taken. The change has a
  timestamp of the server's clock, as from a new device: after a backward clock step the run's
  shared clock is ahead of the server's, and the server refuses timestamps more than 5 minutes
  ahead of its own clock (`packages/sync-server/src/sync-simple.js`, `MAX_FUTURE_DRIFT_MS`).

## Without faults

`disk=none | run` passed: 46 commands, 131 acknowledged writes read back, 27 budgets whose tries
agree with their messages (`fp=861acbeaa44e7c83`).

## What was found

### 1. New: a crash during a new budget's first sync breaks that budget's sync for good

The server makes a budget's message store at the budget's first sync. `getGroupDb` creates the
tables only when the file does not exist yet, and it opens the file, which creates it, before
it creates the tables, in two commits (`packages/sync-server/src/sync-simple.js:17-28` at the tag;
`sync-simple.ts:46-57` on `master`). A crash between these steps leaves an empty file or a file
with one table. At the next sync the file exists, so the tables are never made, and every sync
of that budget answers `500` with `SqliteError: no such table`.

| schedule | verdict | fingerprint |
|---|---|---|
| `disk=none \| run A=ac.first_sync_sent+3:kill-now-actual_server` | VIOLATION `merkle`: `no such table: messages_merkles` | `a6556305aff82f90` (four runs) |
| the same at +0 ms and at +6 to +60 ms | OK | |
| `disk=none \| run A=ac.first_sync_sent+1:cut` | VIOLATION `merkle`: `no such table: messages_binary` | `cc49ba44b0eb7c7e` (twice) |
| the same at +2, +3 and +4 ms | VIOLATION `merkle`: `no such table: messages_merkles` | `62694355de51defc`, `0fea8cd572307a97`, `14c10c2576dae0e8` |
| the same at +5 ms | OK | `cd0a7fc9248401d1` |

`ac.first_sync_sent` is the client's event just before it sends the first sync into a new
budget. The window is a few milliseconds, and only at a budget's first sync, which comes after a
new budget's upload or after a sync reset. When it is hit, the budget can sync from no device
until the user resets its sync. The issues hold no report of this cause; #4969 showed the same
error after a sync reset, for another cause fixed in May 2025.
`regressions/crash-at-first-sync-breaks-budget.schedule` replays it.

## The explorations

- `hydo explore --seeds 1-20 --strategy process --no-shrink` took 220 s with one worker. 8 of
  20 schedules failed, all `eventually_serves` with `400 clock-drift` after a backward clock step
  of an hour or more: the client then sent timestamps of the run's shared clock, which was ahead
  of the server's. This is the server's documented check, not a candidate, and the check now
  sends the server's time. The 7 schedules with a power cut, and every kill, graceful stop,
  pause and network fault, lost no acknowledged change, and every trie agreed.
- A grid of kills at 0 to 60 ms (steps of 3 ms) after `ac.first_sync_sent`: the cell at 3 ms
  failed (finding 1).
- Grids of power cuts at 0 to 3,000 ms (steps of 250 ms) after an acknowledged upload and after
  any acknowledged change, 26 schedules: all passed. The server keeps SQLite's default journal
  and full syncs, and writes each budget file to a temporary file that it syncs before the
  rename.
- Power cuts at 1 to 5 ms after `ac.first_sync_sent`: 1 to 4 ms failed (finding 1).

## How far `hydo onboard --auto` got

`hydo onboard --auto --compose packages/sync-server/docker-compose.yml` ran in a copy of the tag
`v26.12.0`:

| run | step | what happened | time |
|---|---|---|---|
| 1 | 1, the client | The route scan chose `POST /access/transfer-ownership/` (`packages/sync-server/src/app-admin.js:360`), with a guessed body. | under 1 s |
| 1 | 2, the images | The image was fetched by digest. | 6 s |
| 1 | 3, the build | The build warned that the root needs `guest.ram_mib: 1280` or more, and kept 1024. | 37 s |
| 1 | 4, the run without faults | `ERROR the root does not fit in guest RAM`. The run stopped. | 45 s |
| 2 | 3 and 4 | With `ram_mib: 1536` set by hand, the trial write got `404`: Express serves the route under `/admin` (`app.ts:79`). `ERROR provision failed`. | 88 s |

The whole run took 92 s and 88 s. With the prefix, the route still needs an admin's session,
and it moves a budget's ownership: it writes no budget data.

## What hydo lacked

- `--auto` does not apply the build's own advice for `guest.ram_mib` on the Mac (open item 240
  has it for campaign L).
- The route scan reads Express routes without the prefix of the `app.use` call that mounts
  their router.
- The scan chose an admin route; the routes that write the user's data (`/sync/sync`,
  `/sync/upload-user-file`) take protobuf or a raw file, with headers from earlier answers.
- `hydo-drive`'s plan cannot encode protobuf, keep a hybrid logical clock, or carry a field of
  an earlier answer (the `groupId` of the upload) into a header.

## Summary

Actual Budget 26.12.0's sync server (Milestone 442, tentative number):
`hydo/onboard/examples/actual` (RESULTS.md). One container with SQLite, as its Compose file
runs it, on the Mac engine. A Go client sends a budget's changes as protobuf sync messages and
uploads budget files; the checks read every message and file back and compare the server's
Merkle trie with its messages. One candidate, not posted:

- New: a kill or a power cut in the first milliseconds of a new budget's first sync leaves the
  budget's message store without a table, and every later sync of that budget answers `500`
  (`A=ac.first_sync_sent+3:kill-now-actual_server`, `A=ac.first_sync_sent+1:cut`).

Power cuts after acknowledged changes lost nothing. Open item 244 has what `hydo onboard --auto`
lacked.
