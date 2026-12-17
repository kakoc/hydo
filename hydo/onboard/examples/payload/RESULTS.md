# Payload under hydo: notes and logins with MongoDB

Payload (github.com/payloadcms/payload) is a headless content-management system on Next.js. A
team writes its collections in TypeScript. Payload gives them an administration panel, a REST API,
and a GraphQL API. This example runs an app from Payload's blank template with MongoDB, as the
template's Compose file runs it. It runs in one guest of hvx on the bare-metal machine, and it
looks for bugs that nobody reported.

## The short answers

- **What was found?** Two candidates, not posted. Two `PATCH`es of different fields of one note at
  once both get `200`, and one change is lost, without any fault. A power cut loses edits and
  deletes that the API acknowledged, because MongoDB runs with its default write concern. Two
  logins of one user at once lose a session, which issue #18132 reports (section "What was
  found").
- **What held?** Every acknowledged note write under kills, graceful stops, pauses, clock steps,
  network faults and one-way faults without a power cut (section "The explorations").
- **How far did `hydo onboard --auto` get?** Step 1 of 5, in 1 second. The app's API is one
  Next.js route for every path (`/api/[...slug]`), which the route scan cannot read (section "How
  far `hydo onboard --auto` got").

## The version

Payload 3.97.0, the newest release, in an app made by `create-payload-app@3.97.0 -t blank --db
mongodb` (`app/`). One collection was added, `notes` (`app/src/collections/Notes.ts`), with a
unique `name` and two text fields, `body` and `tag`. The app runs in `node:22.23.5-alpine`
(linux/amd64 `sha256:6a0bf90f61533d4e81c50cde9fef48e29ee57f96ad8c8fe55b1d2dbeb234cb5f`), as the
template's Compose file names it, with `mongo:latest` (MongoDB 8, linux/amd64
`sha256:d1abe5d5fdd87e8f4b69dc66cc7f969d56dc723de91cb17bb5a56ab428f06dd8`). The source was read at
the tag `v3.97.0`.

The template's Compose file starts the app with `corepack prepare pnpm@latest && pnpm install &&
pnpm dev`, which needs the network. The example builds the app for production on the bare-metal
machine (`build.sh`) and runs `next start` from a copy in the guest's root.

## The promises

- A note that `POST /api/notes` answered `201` for is there with that content until a later edit
  or a delete, and an edit (`PATCH /api/notes/<id>`) or a delete that was answered `200` stays.
- A `PATCH` changes only the fields that it names.
- A login that `POST /api/users/login` answered `200` for gives a token that the API accepts
  until it expires.

## The workload

The test client `pyc` (`client/`, Go, standard library only) makes the first user through
`POST /api/users/first-register` and logs in. Three kinds of command run, four at once:

- `parallel_driver_save` makes its own note, edits its `body` once or twice, and deletes it in
  one command of four.
- `parallel_driver_pair` makes a note with `body` `b0` and `tag` `t0`. Then two requests at once
  change one field each, `body` to `b1` and `tag` to `t1`, and the command reads the note.
- `parallel_driver_login` makes a user. Then two logins of that user run at once, and each asks
  `GET /api/users/me` with its own token right after.

## The checks

- `writes` (a messages check with `acked_outcome` and `effects: at-most-one`): `pyc readback`
  lists the notes and finds each note of the run by its name.
- `final_pairs`: when both changes of a pair were acknowledged, the note holds `b1` and `t1`.
- `final_logins`: every acknowledged login's token named its user right after the login.
- `eventually_serves`: within 300 s of the heal, a new note is saved and read.

## Without faults

`disk=none | run` failed `final_pairs` (finding 1) and `final_logins` (finding 2). Every note
write of `parallel_driver_save` held: 62 acknowledged writes were read back as acknowledged.

| schedule | verdict | fingerprint |
|---|---|---|
| `disk=none \| run` | VIOLATION: 10 pairs lost one change, and 14 acknowledged logins gave a token that names no user | `ae44a0401af3f92f` (twice) |
| the same with the two requests of each pair and each login one after the other, one command at a time | OK: 6 of 6 pairs keep both changes, 26 of 26 logins name their user | `8281b374041946ee` |

## What was found

### 1. New: two `PATCH`es of different fields of one note both get `200`, and one change is lost

The update reads the stored document, merges the request into it in the field hooks, and writes
the whole merged document:

| step | v3.97.0 | `main` |
|---|---|---|
| the stored document is read (`getLatestCollectionVersion`), `collections/operations/updateByID.ts` | 240 | 255 |
| the field hooks fill every field from the request or the stored document, `collections/operations/utilities/update.ts` | 328 | 325 |
| the data to write is the whole result (`dataToUpdate = { ...result }`) | 428 | 456 |
| the write (`db.updateOne`) | 474 | 509 |

So a `PATCH` writes the fields that it does not name with the values that it read. Two overlapping
`PATCH`es each put back the other's field, and the later write wins. In the runs, the note `q33`
ended with `body` `b1` and `tag` `t0` after both changes got `200`. Issue #13000 (closed) met the
same effect with two locales of one document, and a maintainer answered that Payload expects each
request to finish before the next one starts. The documentation of the REST and Local APIs does not
say so. `regressions/two-field-changes-at-once.schedule` replays it.

### 2. Known: two logins of one user at once lose a session

`addSessionToUser` (`auth/sessions.ts:49` and `:58` at the tag) adds the new session to the
user's `sessions` and writes the whole user. Of two logins at once, one session is lost. That
login's token passes its signature check, but its session id is gone, so `GET /api/users/me`
answers `200` with `user: null`. Issues #18132 and #16027 (both open) report it.

### 3. New, a default: a power cut loses acknowledged edits and deletes

The MongoDB adapter connects with the driver's defaults (`packages/db-mongodb/src/connect.ts:29`),
and the documentation says so. On a standalone `mongod` the default write concern is `w: 1`
without `j`. MongoDB answers when the write is in memory and syncs its journal every 100 ms, so
the writes of the last 100 ms before a power loss are gone. Payload's documentation does not
mention it.

| schedule | verdict | fingerprint |
|---|---|---|
| `disk=none \| run C=20`, only `parallel_driver_save` | VIOLATION `writes.acked-outcome`: the edit `e.n34.3.v3`, answered `200`, is gone (1 of 101) | `338ba670bca4fa4e` (twice) |
| the same with `DATABASE_URL=mongodb://mongo/app?journal=true` (`j: true`) | OK, 101 of 101 | `783bd847170c661e` |

## The explorations

They ran with `parallel_driver_save` only, because the races of findings 1 and 2 fail every run
without a fault. To run them so, move the two other drivers and their checks out of `hydo/`.

| exploration | schedules | failed | time |
|---|---|---|---|
| `--seeds 1-10 --strategy process`: 7 kills, 3 graceful stops, 4 power cuts, 10 pauses, 8 clock steps, 3 network faults, 2 one-way faults | 10 | 3: the seeds 1, 5 and 6, each with a power cut, lost acknowledged edits or deletes (finding 3). The seeds 2, 3 and 10 killed MongoDB without a cut and passed. | 310 s |
| `disk=none \| run C=20` | 1 | 1 (finding 3) | about 8 min |

## How far `hydo onboard --auto` got

`hydo onboard --auto` ran in the app's folder, as `create-payload-app` made it, with the
template's `docker-compose.yml`. It stopped at step 1 of 5, 1 second after the start: the route
scan found no resource. Payload serves its whole REST API from one Next.js route for every path,
`/api/[...slug]`, and the app has no OpenAPI description. The import also warned that the bind
mount `.` goes into the read-only root and the named volume `node_modules` starts empty. The
Compose file's command needs the network for `corepack` and `pnpm install`, so a run would have
stopped there too.

## What hydo lacked

- A route scan for an app whose framework makes the routes at run time, like Payload's
  collections.
- A way to run a Compose file whose command installs packages at start. The example builds the
  app on the host (`build.sh`) and copies it into the root.

## Summary

Payload 3.97.0 (Milestone 448, tentative number): `hydo/onboard/examples/payload` (RESULTS.md).
An app from the blank template with a collection `notes`, MongoDB 8 beside it. A Go client saves,
edits and deletes notes, changes two fields of one note at once, and logs one user in twice at
once. Two candidates, not posted:

- New: two `PATCH`es of different fields of one document both get `200`, and one change is lost,
  without any fault (`disk=none | run`). A maintainer's answer in issue #13000 calls concurrent
  updates of one document unsupported, so the project may call it expected.
- New, a default: a power cut loses acknowledged edits and deletes (`disk=none | run C=20`).

It also met issues #18132 and #16027, which are known: two logins at once lose a session.

With `?journal=true` in the database's URL the power cut passes. Open item 249 has what `hydo onboard --auto` lacked.
