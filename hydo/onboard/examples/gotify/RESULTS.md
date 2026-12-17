# Gotify under hydo: the push notification server with SQLite

Gotify (github.com/gotify/server) is a self-hosted server that sends and receives notifications,
written in Go. An application sends a message with its token, and the user's clients list it and
get it over a WebSocket. This example runs Gotify as its documentation's Compose file deploys it,
in one guest of hvx on the bare-metal machine, and looks for bugs that nobody reported.

## The short answers

- **What was found?** Nothing. Every acknowledged application, rename, message, and delete was
  there after kills, graceful stops, pauses, network faults, power cuts, and clock steps
  (section "The explorations").
- **Why did it hold?** Gotify keeps SQLite in its default rollback-journal mode and lets one
  connection write at a time (section "Why it held").
- **How far did `hydo onboard --auto` get?** Step 4 of 5, in 1 minute 15 seconds. The route scan
  read a route of a `gin` group without its path and wrote a plan line that `hydo-drive` refused
  (section "How far `hydo onboard --auto` got").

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

## Summary

Gotify 3.2.0 (Milestone 444, tentative number): `hydo/onboard/examples/gotify` (RESULTS.md). One
container with SQLite, as the documentation's Compose file runs it. A Go client makes
applications, changes their descriptions, and sends and deletes messages; the checks read every
write back and page through the messages. Nothing was found: 20 blind schedules and 32 aimed
power cuts and kills held. Open item 243 has what `hydo onboard --auto` lacked.
