# Outline under hydo: the wiki with PostgreSQL and Redis

Outline (github.com/outline/outline) is a team wiki. Its server is one Node.js process that
serves the API, the editor's collaboration, and the background worker. It keeps documents,
revisions, and attachments' records in PostgreSQL, its job queue in Redis, and uploaded files on
local storage. This example runs Outline as its Docker documentation runs it, in one guest of hvx
on the bare-metal machine, and looks for bugs that nobody reported.

## The short answers

- **What was found?** TODO
- **What held?** TODO
- **What did hydo lack?** TODO

## The version

Outline 1.13.0, the newest release on 2026-12-01 (tag `v1.13.0`, 2026-11-15), from the official
image `outlinewiki/outline:1.13.0` (amd64
`sha256:d3b1499bcc0de9522cda85f0d9d884bc5ee79e77a83bdb3fd012620a60810d43`), with
`postgres:18.7` and `redis:8.12.0`. The code of each finding is the same on `main` at
`14242309ad` (2026-12-01). The runs used hydo built from the campaign's tree (0.9.0 and the
milestones after it) on hvx.

## The promises

Unconfirmed by the owner; taken from Outline's documentation and code:

- A document that Outline saved stays saved, also across a crash or a restart of a service.
- A document's history keeps its versions: Outline makes a revision 5 minutes after the last
  edit of a document (`server/queues/processors/DebounceProcessor.ts`).
- An uploaded attachment stays readable with its bytes.
- A search finds a document by its text.

## The project

`hydo/hydo.yaml` is written by hand from the Compose file of Outline's Docker documentation
(docs.getoutline.com, "Docker"): `outline`, `postgres` and `redis`, each with its data on a file
system of its own. The changes are listed at the top of `hydo/hydo.yaml`:

- the https-portal service is left out, because the test client speaks HTTP to Outline;
- Redis runs with the image's default configuration (snapshots, no append-only file), because
  the documentation's command names a `/redis.conf` that it mounts only in a comment;
- `ENABLE_UPDATES=false`, because the guest has no network;
- Redis's data directory is given to the image's user `redis` in `setup:`. The image's
  entrypoint leaves it to root when the directory holds `lost+found`, and Redis then fails
  every snapshot and refuses every write ("MISCONF").

The guest has 3,072 MiB. The build parameter `restore` (`yes` by default) makes
`parallel_driver_restore` restore deleted documents; `restore=no` leaves it out, for the
explorations past finding 1.

## The workload

The test client `olc` (`../client`, Go, net/http, one request per command, no retries) speaks
Outline's API with an API key. `first_init` creates the workspace and its admin with
`installation.create`, then an API key and two collections. The commands:

- `parallel_driver_create`: `documents.create` of a new document, published into a collection;
- `parallel_driver_update` and `parallel_driver_update2`: `documents.update` of a document's
  text;
- `parallel_driver_delete` and `parallel_driver_restore`: `documents.delete` into the trash and
  `documents.restore` from it;
- `parallel_driver_upload`: `attachments.create` and the upload of 2 to 64 KiB to
  `/api/files.create`, for a live document;
- `anytime_read`: `documents.info` of one document, for the timeline.

A 200 acknowledges a write, and a 4xx fails it. Every other answer, a timeout and no answer
leave its outcome unknown.

## The checks

- `writes` (a messages check with `acked_outcome`): the read-back lists every document, live and
  in the trash, and reads each uploaded file back through `attachments.redirect`. Every
  acknowledged write must end as acknowledged, unless a later write of the same document
  replaced it, and every acknowledged upload must read back with its bytes.
- `eventually_revisions`: within 600 s of the heal, every live document's newest revision holds
  its text.
- `eventually_search`: within 600 s of the heal, a search for each live document's text finds
  it.
- `eventually_serves`: within 180 s of the heal, Outline creates a document.

## Without faults, and the regressions

TODO

## What was found

TODO

## The duplicate searches

TODO

## The explorations

TODO

## What hydo lacked

TODO

## Summary (moved from AGENTS.md)

TODO
