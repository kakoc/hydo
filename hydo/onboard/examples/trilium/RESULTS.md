# Trilium under hydo: the note-taking server with SQLite

Trilium Notes (github.com/TriliumNext/Trilium) is a note-taking app for large personal
knowledge bases. It is written in TypeScript on Node.js. Its server keeps every note in one
SQLite database. The web app, the desktop app's sync, and scripts through ETAPI all write to
it. This example runs Trilium as its repository's `docker-compose.yml` deploys it, in one guest of
hvx on the bare-metal machine, and looks for bugs that nobody reported.

## The short answers

- **What was found?** One candidate, not posted: a power cut rolls back notes, content changes
  and deletes that ETAPI acknowledged (section "What was found").
- **What held?** Every acknowledged write under kills, graceful stops, pauses, network faults
  and clock steps (section "The explorations").
- **How far did `hydo onboard --auto` get?** Step 4 of 5, in 2 minutes 23 seconds. The route
  scan read ETAPI's OpenAPI description without its base path `/etapi`, and the trial write got
  `404` (section "How far `hydo onboard --auto` got").

## The version

Trilium Notes v0.108.1, the newest release, from the image `triliumnext/trilium:latest`
(linux/amd64 `sha256:a07b23d5e68fa2d685c7eb1bae5d95165a4935911cb09664511ef3bf9c1a23e0`, whose
label `org.opencontainers.image.version` is v0.108.1 and whose revision is `5335b28`). The source
was read at the tag `v0.108.1` and on `main` at `30d9a54` (2026-12-17).

## The promises

- A note that `POST /etapi/create-note` answered `201` for is there with its content.
- A content change that `PUT /etapi/notes/<id>/content` answered `204` for is the note's content
  from then on.
- A delete that `DELETE /etapi/notes/<id>` answered `204` for stays.
- Every note is in the tree: its parent lists it, once.

## The workload

The test client `tlc` (`client/`, Go, standard library only) does what a person does at the
first start. It asks for a new document (`POST /api/setup/new-document`), sets the password
(`POST /set-password`, a form), and gets an ETAPI token (`POST /etapi/auth/login`). Each command
`parallel_driver_save` makes one note under the root with an id that the client chooses, so a
second try of a create gets `409` and never makes a second note. It then changes the note's
content once or twice and deletes the note in one command of four. Three commands run at once.

## The checks

- `writes` (a messages check with `acked_outcome` and `effects: at-most-one`): `tlc readback`
  reads each note of the run by its id and judges each write.
- `final_tree`: every note of the run that Trilium holds is a child of the root, and the root
  lists each child once.
- `eventually_serves`: within 300 s of the heal, a new note is made and read.

## Without faults

`disk=none | run` passed: 46 commands, 129 acknowledged writes read back
(`fp=a9f09d5d7f126e64`).

## What was found

### 1. New: a power cut rolls back notes, content changes, and deletes that ETAPI acknowledged

Trilium opens its database in WAL mode and sets no sync level
(`apps/server/src/sql_provider.ts:34-35` at the tag and on `main`). Its SQLite comes from
better-sqlite3 13.2.0 (`apps/server/package.json:41`), which builds SQLite with
`SQLITE_DEFAULT_WAL_SYNCHRONOUS=1`, so the database runs with `synchronous = NORMAL`. In that mode
SQLite syncs the WAL file only at a checkpoint. A commit is in the page cache when ETAPI answers,
and a power cut before the kernel writes it out rolls it back.

| schedule | verdict | fingerprint |
|---|---|---|
| `disk=none \| run C=20` | VIOLATION `writes.acked-outcome`: 3 of 88 judged writes lost: a new note, a content change, and a delete (the deleted note is back) | `4b97f335248cf7ac` (twice) |
| the same, with `this.dbConnection.pragma("synchronous = FULL")` after the journal-mode line of the image's `main.mjs` (a patched copy mounted over `/usr/src/app/main.mjs`) | OK, 88 judged | `1a30068937cff9c9` (twice) |

A note that a user wrote in the last seconds before an outage is gone after it. A change goes
back to the old text, and a note that the user deleted comes back. The issues and discussions
hold no report of it (the searches are in the candidate's file, outside the repository).
`regressions/power-cut-rolls-back-notes.schedule` replays it.

## The explorations

`hydo explore --seeds 1-20 --strategy process --no-shrink` took 238 s with one worker. 4 of 20
schedules failed, all of them with a power cut: seeds 1, 6, 17 and 20 lost 4, 1, 11, and 9 judged
writes. 7 of the 20 schedules had a power cut. This is finding 1. The 20 schedules also had these
faults, and no schedule without a power cut lost a write:

- 9 kills and 5 graceful stops.
- 17 pauses and 16 clock steps.
- 9 network faults and 4 one-way faults.

| schedule | verdict | fingerprint |
|---|---|---|
| `disk=none \| run K=trilium@20+2`, a kill at the round of the cut | OK, 118 acknowledged writes read back | `6875634c99db6b71` |

## How far `hydo onboard --auto` got

`hydo onboard --auto` ran in a copy of the tag `v0.108.1` with its `docker-compose.yml`. It
stopped at step 4 of 5, 2 minutes 23 seconds after the start:

| step | what happened | time |
|---|---|---|
| 1, the client | The route scan chose `POST /attachments` from ETAPI's OpenAPI description (`apps/server/src/assets/etapi.openapi.yaml:684`), with a guessed body and a read at `/attachments/{id}`. | under 1 s |
| 2, the images | The image was fetched by digest. | 4 s |
| 3, the build | The image was built: root 576 MiB, data 512 MiB. | 29 s |
| 4, the run without faults | `hydo-drive init`'s trial write got `404 "Router not found for request POST /attachments"`, and the run stopped with `ERROR provision failed`. | 98 s |

`--auto` also printed that a program wrote to `/home/node` on the read-only root, and proposed a
tmpfs there. The image's start script changes the owner of everything in `/home/node`, and the
example has that tmpfs.

## What hydo lacked

- The OpenAPI description's `servers:` give the base path `/etapi`
  (`http://localhost:8080/etapi`); the scan used the paths without it.
- A new Trilium waits for the first start's choice (a new document, or a sync from a server) and
  a password. Its ETAPI needs a token that `POST /etapi/auth/login` gives for the password.
  `--auto` does neither, and a plan of fixed requests cannot carry the token.
- The scan took an attachment, which needs a note that exists; the note itself
  (`POST /etapi/create-note`) would have been the resource.

## Summary

Trilium Notes 0.108.1 (Milestone 444, tentative number): `hydo/onboard/examples/trilium`
(RESULTS.md). One container with SQLite, as the repository's `docker-compose.yml` runs it. A Go
client does the first start's setup and makes, changes, and deletes notes through ETAPI; the
checks read every note back. One candidate, not posted:

- New: a power cut rolls back notes, content changes, and deletes that ETAPI acknowledged,
  because SQLite runs in WAL mode with better-sqlite3's default `synchronous = NORMAL` (`C=20`;
  `FULL` passes).

Open item 243 has what `hydo onboard --auto` lacked.
