# Vaultwarden under hydo: the password manager server with SQLite

Vaultwarden (github.com/dani-garcia/vaultwarden) is a server for the Bitwarden password manager
clients, written in Rust. A client saves each vault item, such as a website's login, through the
server's API, and every other device of the user gets the item at its next sync. This example
runs Vaultwarden as its README's Compose file deploys it, in one guest of hvx on the bare-metal
machine, and looks for bugs that nobody reported.

## The short answers

- **What was found?** One candidate, not posted: a power cut rolls back vault items and password
  changes that Vaultwarden acknowledged (section "What was found").
- **What held?** Every acknowledged save, edit and delete under kills, graceful stops, pauses,
  network faults and clock steps (section "The explorations").
- **How far did `hydo onboard --auto` get?** Step 4 of 5, in 1 minute 24 seconds. Its plan
  wrote to a route that does not exist, and the trial write stopped the run (section "How far
  `hydo onboard --auto` got").
- **What did hydo lack?** A client for the Bitwarden API. The account needs keys that a client
  makes, the sign-in is a form, and each item names the account's id (section "What hydo
  lacked").

## The version

Vaultwarden 1.37.5, the newest release, from the image `vaultwarden/server:latest` (linux/amd64
`sha256:f8863ab2519364bfc657144006682a830784e0bb501606d5e34516ee76b60b5c`, whose label
`org.opencontainers.image.version` is 1.37.5). The source was read at the tag `1.37.5`
(`6ed6921`) and on `main` at `d181d2a` (2026-12-13).

## The promises

- A vault item that the server answered `200` for is there at the next sync.
- A password change that the server answered `200` for is the item's password from then on.
- A delete that the server answered `200` for stays.
- The account's revision date moves with every change, because a client syncs only when that
  date moved since its last sync.

## The workload

The test client `vwc` (`client/`, Go, standard library only) registers one account as a
Bitwarden client does. It asks for a registration token
(`/identity/accounts/register/send-verification-email`, which answers the token when the server
sends no email), registers with keys in the client's format, signs in with a form
(`/identity/connect/token`), and makes a folder. Each command `parallel_driver_save` then saves
one login item, changes its password once or twice, and in one command of four deletes it.
Vaultwarden stores the client's encrypted strings as they come, so the client puts the item's
key and version in plain text into the data part of each string and decodes it at the end.

## The checks

- `writes` (a messages check with `acked_outcome` and `effects: at-most-one`): `vwc readback`
  reads the account's items and judges each write. The last acknowledged password of each item
  must be there, unless a later write of unknown outcome replaced it.
- `final_sync`: every item is in `/api/sync`, and the account's revision date is not older
  than any item's. A run whose clock stepped back is not judged on the dates, because
  Vaultwarden dates each change with the wall clock.
- `eventually_serves`: within 300 s of the heal, a new item is saved and read back.

## Without faults

`disk=none | run` passed: 46 commands, 129 acknowledged writes read back
(`fp=54edc214eea0a38a`).

## What was found

### 1. New: a power cut rolls back vault items and password changes that the server acknowledged

Vaultwarden opens SQLite in WAL mode and sets `PRAGMA synchronous = NORMAL` on every
connection (`src/db/mod.rs:317` and `494` at the tag; `340` and `571` on `main`). In that mode
SQLite syncs the WAL file only at a checkpoint. A commit is in the page cache when Vaultwarden
answers `200`, and the kernel writes it out about 30 s later. A power cut before that rolls the
commit back. SQLite's documentation says so for this setting.

| schedule | verdict | fingerprint |
|---|---|---|
| `disk=none \| run C=20` | VIOLATION `writes.acked-outcome`: 26 of 88 judged writes lost; the account held 0 items after the restart | `828b04a56c1b1cc2` (twice) |
| the same with `DATABASE_CONN_INIT` set to `synchronous = FULL` | OK | `ef5ba0a154bb833b` (twice) |
| `disk=none \| run K=vaultwarden@10+2` | OK | `a047d4b27e38b2a5` |
| `disk=none \| run K=vaultwarden@20+2:term` | OK | `481b6f3793159d78` |
| `disk=none \| run C=180`, 200 rounds, the last write 64 s before the cut | OK, 286 writes judged | `ed9bbe9bdb9cd6b5` (twice) |

A Bitwarden client applies the server's state at its next sync. So after such an outage a
password that the user changed goes back to the old one on every device, and a new item is
gone. The issues and discussions of the project hold no report of it (the searches are in the
candidate's file, outside the repository). `regressions/power-cut-rolls-back-saved-items.schedule`
replays it.

## The explorations

`hydo explore --seeds 1-20 --strategy process --no-shrink` took 294 s with one worker. 14 of
20 schedules failed:

- 5 of the 7 schedules with a power cut lost acknowledged writes: seeds 1, 6, 12, 17 and 20
  (7, 1, 23, 16 and 2 judged writes). This is finding 1.
- 9 schedules failed `final_sync` after a backward clock step. Vaultwarden dates each change with
  the wall clock, so a change after the step has an older date than a change before it. A client
  then misses the change until the clock passes the old date again, which takes as long as the
  step. This is not a candidate. The check now leaves the dates out after a backward step.
- Kills, graceful stops, pauses, network faults and steps forward lost nothing.

## How far `hydo onboard --auto` got

`hydo onboard --auto` ran in a copy of the tag `1.37.5` with the README's Compose file as
`compose.yaml`. It stopped at step 4 of 5, 1 minute 24 seconds after the start:

| step | what happened | time |
|---|---|---|
| 1, the client | The route scan chose `POST /accounts/api-key` (`src/api/core/accounts.rs:1520`), with a guessed body and a read at `/accounts/api-key/{id}`. | under 1 s |
| 2, the images | The image was fetched by digest. | 2 s |
| 3, the build | The image was built: root 512 MiB, data 512 MiB. | 36 s |
| 4, the run without faults | `hydo-drive init`'s trial write got `404`, because Rocket mounts the route under `/api`, and the run stopped with `ERROR provision failed`. | 45 s |

With the prefix, the route still asks for a signed-in user, and it makes an API key, not an
item of the vault.

## What hydo lacked

- The route scan reads Rocket's attribute routes (`#[post("/accounts/api-key")]`) without the
  prefix of the `mount` call that serves them (`/api` and `/identity`, `src/main.rs:584` and
  `587`).
- The scan has no way to tell a route that writes the user's data from a route of the account's
  settings, and it took the first `POST`.
- `hydo-drive`'s plan cannot sign in with a form (`application/x-www-form-urlencoded`), and a
  write's body cannot carry a field of an earlier answer, such as the account's id that
  `encryptedFor` needs.
- A Bitwarden account needs keys that a client makes. A plan of fixed requests can send fixed
  keys, but no generator knows this protocol.

## Summary

Vaultwarden 1.37.5 (Milestone 436, tentative number): `hydo/onboard/examples/vaultwarden`
(RESULTS.md). One container with SQLite, as the README's Compose file runs it. A Go client
registers a Bitwarden account and saves, edits and deletes login items; the checks read every
item back and compare the account's sync. One candidate, not posted:

- New: a power cut rolls back vault items and password changes that the server acknowledged,
  because SQLite runs in WAL mode with `synchronous = NORMAL` (`C=20`; `FULL` passes).

Open item 239 has what `hydo onboard --auto` lacked.
