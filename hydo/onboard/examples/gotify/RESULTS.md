# Gotify under hydo: the push notification server with SQLite

Gotify (github.com/gotify/server) is a self-hosted server that sends and receives notifications,
written in Go. An application sends a message with its token, and the user's clients list it and
get it over a WebSocket. This example runs Gotify as its documentation's Compose file deploys it,
in one guest of hvx on the bare-metal machine, and looks for bugs that nobody reported.

## The short answers

- **What was found?** One candidate, not posted. A power cut rolls back the last user that
  `POST /user` answered `200` for (section "The power cut of the `--auto` folder"). The
  hand-written client found nothing: every acknowledged application, rename, message, and delete
  was there after kills, graceful stops, pauses, network faults, power cuts, and clock steps
  (section "The explorations").
- **Why did the hand-written client's writes hold?** Gotify keeps SQLite in its default
  rollback-journal mode and lets one connection write at a time (section "Why it held").
- **How far did `hydo onboard --auto` get?** In Milestone 444 (tentative number), step 4 of 5, in
  1 minute 15 seconds. The route scan read a route of a `gin` group without its path and wrote a
  plan line that `hydo-drive` refused (section "How far `hydo onboard --auto` got"). In
  Milestone 479 (tentative number) its run without faults passed with no hand edit, and its
  exploration found the power-cut loss (the folder `auto/`).

## The version

Gotify 3.2.0, the newest release, from the image `gotify/server:latest` (linux/amd64
`sha256:52ef667159da66e0af71b53f080ed7ebbb4690a5e828c78b3b78a9074f0ded5c`, whose label
`org.opencontainers.image.version` is 3.2.0 and whose revision is `f9b1bc6`). The source was read
at the tag `v3.2.0`.

## The promises

- A message that `POST /message` answered `200` for is in the user's message list until a delete.
- An application that `POST /application` answered `200` for exists, and a change of its
  description that `PUT /application/<id>` answered `200` for stays.
- A delete that `DELETE /message/<id>` answered `200` for stays.
- The message list, read page by page with `since=`, holds each message once, newest first.

## The workload

The test client `gtc` (`client/`, Go, standard library only) uses the user `admin` that the
Compose file's `GOTIFY_DEFAULTUSER_PASS` makes. `first_init` creates the application `hydo`,
whose token sends the messages. Each command `parallel_driver_save` creates its own application,
changes its description once or twice, and sends one to three messages, of which one in three is
deleted again. Three commands run at once.

## The checks

- `writes` (a messages check with `acked_outcome` and `effects: at-most-one`): `gtc readback`
  reads every application and every page of the messages and judges each write.
- `final_paging`: the message list, read 50 at a time, holds each message once, newest first,
  and agrees with the application's own list.
- `eventually_serves`: within 300 s of the heal, a new message is taken and listed.

## Without faults

`disk=none | run` passed: 46 commands, 203 acknowledged writes read back, 53 messages in the
paged list (`fp=3013ea5faa58cef3`).

## The explorations

| exploration | schedules | failed | time |
|---|---|---|---|
| `--seeds 1-20 --strategy process` | 20: 14 kills (5 of them graceful stops), 7 power cuts, 17 pauses, 16 clock steps, 9 network faults, 4 one-way faults | 0 | 244 s |
| `disk=none \| run C=20` | 1 | 0 (`fp=9bda0a2a4df79949`) | 51 s |
| `--reactive-at gt.save_acked@20 --react-delays 0..120/8 --react-actions cut,kill-now`: a power cut or a kill 0 to 120 ms after the twentieth acknowledged create | 32 | 0 | 423 s |

## Why it held

Gotify opens SQLite through `gorm` with the path `data/gotify.db` and no options
(`config/config.go:118-119`), so SQLite runs in its rollback-journal mode. The driver
`mattn/go-sqlite3` sets `synchronous = NORMAL` on every connection, which in that mode still
syncs the journal and the database at each commit. Gotify also limits SQLite to one connection
(`database/database.go:74-79`), and a new application's sort key is chosen inside a transaction
with a unique index (`database/application.go:41-47`, `model/application.go:66`).

The folder `auto/` later found that a power cut can roll back the last commit (section "The power
cut of the `--auto` folder"). Why the power cuts of the hand-written client did not show it was
not investigated.

## How far `hydo onboard --auto` got

`hydo onboard --auto` ran in a copy of the tag `v3.2.0` with the documentation's Compose file as
`compose.yaml`. It stopped at step 4 of 5, 1 minute 15 seconds after the start:

| step | what happened | time |
|---|---|---|
| 1, the client | The route scan chose `POST /` (`router/router.go:168`), with a guessed body and a read at `/{id}`. | under 1 s |
| 2, the images | The image was fetched by digest. | 2 s |
| 3, the build | The image was built: root 320 MiB, data 512 MiB. | 25 s |
| 4, the run without faults | `hydo-drive init` refused the plan: its line `write POST  {...}` has no path. | 46 s |

`router/router.go:168` is `g.Group("/user").Use(authentication.OptionalAdmin).POST("", ...)`: the
route is `POST /user`, which makes a user. With the path, the write would still need the
administrator's password, and a message needs an application's token.

## What hydo lacked

- The route scan does not join a `gin` group's path to a route that is chained after `.Use(...)`.
  It wrote a plan line with an empty path, which `hydo-drive` rejects when the run starts.
- The plan sends no credentials. The Compose file sets the administrator's password
  (`GOTIFY_DEFAULTUSER_PASS`), and `hydo-drive` has no way to use it as basic authentication.
- A message needs the token that `POST /application` answers. A plan of fixed requests cannot
  carry a token from an earlier write (open item 239 has the same for Vaultwarden).

## The power cut of the `--auto` folder

Milestone 479 (tentative number) ran `hydo onboard --auto --workers 1` again in a copy of the tag
`v3.2.0`, with the documentation's Compose file as `compose.yaml`. The folder `auto/` holds what
it wrote: `auto/compose.yaml` and `auto/hydo/`. Its run without faults passed after 43 s with no
hand edit. The plan of `hydo-drive` (`auto/hydo/workload/helper_drive.conf`) signs in as the
Compose file's administrator `admin` and makes users with `POST /user`. The check `writes` reads
each acknowledged user back with `GET /user/{id}` after the faults.

**The exploration.** `--seeds 1-20` failed 6 of its 20 schedules (seeds 1, 5, 6, 12, 17 and 20).
Each failed schedule has a power cut, and 7 of the 20 had one. Each run lost one user, the last
one acknowledged before the cut. Seed 1 lost `r0-28` (system id 14), and its replays gave the same
fingerprint `c94f8a3c11bf691d` 4 times with two builds of `hydo`.

**The cause.** Gotify's default connection is `data/gotify.db` without options
(`config/config.go:119`). So SQLite runs in its rollback-journal mode (`DELETE`), and
`mattn/go-sqlite3` v1.14.32 sets `synchronous = NORMAL` on every connection (`sqlite3.go:1108`,
`1746`). A commit in this mode ends when SQLite deletes `gotify.db-journal`. SQLite syncs the
folder after that delete only with `synchronous = EXTRA`. ext4 writes the delete at its next
journal commit, 5 s later by default, or at the next `fsync`. A power cut in that window brings the
journal back, and SQLite rolls the committed transaction back when Gotify opens the database.

**The disk at the restart.** `hydo inspect` of the replay of seed 1 showed the data folder at the
recovery boot's stop before Gotify started:

- `gotify.db` (69,632 bytes) held the row of `r0-28`.
- `gotify.db-journal` (21,032 bytes, 5 pages, a valid header) was there, from the same second as
  the acknowledged `POST /user`.

At the stop after Gotify was ready, the journal was gone and `gotify.db` lacked the row. The next
user that the check made got the id 14 again.

**The setting that matters.** The 7 schedules with a power cut ran once each with
`GOTIFY_DATABASE_CONNECTION` set:

| `GOTIFY_DATABASE_CONNECTION` | schedules that failed |
|---|---|
| `data/gotify.db` (the default, written out) | 5 of 7 |
| `data/gotify.db?_sync=FULL` | 6 of 7 |
| `data/gotify.db?_sync=EXTRA` | 0 of 7 |
| `data/gotify.db?_journal=WAL&_sync=FULL` | 0 of 7 |

**A plain power cut.** `disk=cut | run C=20` cuts the power before step 20, with no other fault.
It ran on hvx with this repository's `hydo` after the merges of Milestones 491 to 496 (its
`hydo-drive` is `63a44a1f…`):

| image | `disk=cut \| run C=20` | `disk=cut \| run C=12` |
|---|---|---|
| `auto/hydo/hydo.yaml` | `VIOLATION [writes.acked-outcome]`: `r0-30` (system id 20) lost, `fp=7199db362ed9f6d3` twice | `VIOLATION [writes.acked-outcome]`: `r0-19` (system id 16) lost, `fp=411724f83f066b5f` twice |
| the same with `GOTIFY_DATABASE_CONNECTION: "data/gotify.db?_sync=EXTRA"` | `OK`, 18 acknowledged users read back, `fp=e4ce97ae2fffbbea` | `OK`, 14 acknowledged users read back, `fp=3514004756aeba77` |

`auto/hydo/regressions/power-cut-rolls-back-last-user.schedule` saves the schedule `disk=cut |
run C=20`. The fingerprints depend on the image, and the bytes of `hydo-drive` are in it. Milestone
479's build gave `abf0644150c1b1cc` for the default image and `9a657e6c1d91af1b` with `_sync=EXTRA`.

At the fingerprint epoch 11 (Milestone 553, tentative number) the image carries the re-pinned
hydo-drive (`d2172da5…`) and is of the epoch 11. The programs of the epoch 11's pass, over the
published 0.15.1 Linux release, ran both images on hvx, each schedule twice with the same
fingerprint. The verdicts and the lost users are the same:

| image | `disk=cut \| run C=20` | `disk=cut \| run C=12` |
|---|---|---|
| `auto/hydo/hydo.yaml` | `VIOLATION [writes.acked-outcome]`: `r0-30` (system id 20) lost, `fp=045e01bd43f8fda3` | `VIOLATION [writes.acked-outcome]`: `r0-19` (system id 16) lost, `fp=a79a94c8c79e25ad` |
| the same with `GOTIFY_DATABASE_CONNECTION: "data/gotify.db?_sync=EXTRA"` | `OK`, 18 acknowledged users read back, `fp=4081d45c88bc76d8` | `OK`, 14 acknowledged users read back, `fp=4280d2eaeae2c0d7` |

At the fingerprint epoch 12 (Milestone 578, tentative number) the image carries the re-pinned
hydo-drive (`f72e324a…`) and is of the epoch 12. The programs of the epoch 12's pass, over the
published 0.16.0 Linux release, ran both images on hvx, each schedule twice with the same
fingerprint. The verdicts and the lost users are those of the epoch 11:

| image | `disk=cut \| run C=20` | `disk=cut \| run C=12` |
|---|---|---|
| `auto/hydo/hydo.yaml` | `VIOLATION [writes.acked-outcome]`: `r0-30` (system id 20) lost, `fp=e135c863a70e714f` | `VIOLATION [writes.acked-outcome]`: `r0-19` (system id 16) lost, `fp=85dff6aa32d43f9d` |
| the same with `GOTIFY_DATABASE_CONNECTION: "data/gotify.db?_sync=EXTRA"` | `OK`, 18 acknowledged users read back, `fp=0905a5e0a05f3ee4` | `OK`, 14 acknowledged users read back, `fp=a642830520240ace` |

## Summary

Gotify 3.2.0 (Milestone 444, tentative number): `hydo/onboard/examples/gotify` (RESULTS.md). One
container with SQLite, as the documentation's Compose file runs it. A Go client makes
applications, changes their descriptions, and sends and deletes messages; the checks read every
write back and page through the messages. The hand-written client found nothing: 20 blind
schedules and 32 aimed power cuts and kills held. Open item 243 has what `hydo onboard --auto`
lacked then. One candidate, not posted:

- New: the folder `auto/` (Milestone 479's `hydo onboard --auto`, users through `POST /user`)
  found that a power cut rolls back the last acknowledged user. SQLite's rollback journal with
  `synchronous = NORMAL` does not sync the delete of the journal that ends a commit (`C=20`;
  `?_sync=EXTRA` passes).
