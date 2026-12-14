# Outline under hydo: the wiki with PostgreSQL and Redis

Outline (github.com/outline/outline) is a team wiki. Its server is one Node.js process that
serves the API, the editor's collaboration, and the background worker. It keeps documents,
revisions, and attachments' records in PostgreSQL, its job queue in Redis, and uploaded files on
local storage. This example runs Outline as its Docker documentation runs it, in one guest of hvx
on the bare-metal machine, and looks for bugs that nobody reported.

## The short answers

- **What was found?** Three candidates. Two are posted:
  [outline/outline#15009](https://github.com/outline/outline/issues/15009) (an attachment lost after a
  power cut) and [outline/outline#15010](https://github.com/outline/outline/issues/15010) (an edit
  without a revision after a delete and a restore).
  1. **New: an edit that a delete and a restore follow within 5 minutes never gets a
     revision.** The debounce of revisions drops the edit's delayed event because the restore
     moved the document's `updatedAt`, and a restore queues no update. No fault is needed
     (`regressions/edit-without-revision-after-a-delete-and-a-restore.schedule`).
  2. **New: an acknowledged upload is gone after a power cut a few seconds later.** Local file
     storage writes the file without an fsync and answers at once; the attachment's record
     stays in PostgreSQL without its file
     (`regressions/attachment-lost-after-a-power-cut.schedule`).
  3. **Held back: an edit acknowledged just before a power cut, or a Redis restart, never gets a
     revision.** The job that makes it lives only in Redis, which runs without persistence as the
     documentation leaves it.
- **What held?** Every acknowledged create, edit, delete and restore of a document (PostgreSQL),
  the search, and Outline's service after the heal, under kills, graceful stops, pauses, network
  faults, one service's power loss, power cuts and clock steps.
- **What did hydo lack?** A reaction's power cut that came after the workload's last step,
  Redis's data directory on an own file system, and engines that the host's OOM killer ended
  (section "What hydo lacked").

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

`disk=none | run` with the default `restore=yes` gave `fp=59e957d08f759b6c` twice, with finding 1
as its one violation: `writes`, `eventually_search` and `eventually_serves` held, with 15 live
documents at the end.

| regression | finding | verdict | fingerprint |
|---|---|---|---|
| `edit-without-revision-after-a-delete-and-a-restore.schedule` (`restore=yes`) | 1 | VIOLATION `[revisions]` | `59e957d08f759b6c`, twice |
| `attachment-lost-after-a-power-cut.schedule` (`restore=no`) | 2 and 3 | VIOLATION `[revisions]` and `[writes.acked-outcome]` | `f792d94a64ac13d3`, twice |

The fingerprints are those of `hydo run` on the final client.

## What was found

### 1. New: an edit followed by a delete and a restore never gets a revision

The first run without faults failed `eventually_revisions`: `d25 holds w42, its newest revision
w25`. d25 was edited twice (`w33`, `w42`), deleted, and restored within 16 s. Its text is
`w42`, but 10 minutes later its history has only the revision of its creation. The events in
PostgreSQL, read with `hydo inspect` at the end of the run, show `documents.update` at
00:00:51.563, `documents.delete` at 00:00:58.587 and `documents.restore` at 00:01:03.613, and
`updatedAt` is the restore's time.

Each `documents.update` queues `documents.update.delayed` 5 minutes later
(`server/queues/processors/DebounceProcessor.ts:16-23`). The delayed event is dropped when the
document's `updatedAt` is later than the event's time (`:40-42`), "there must be another updated
event in the queue". A restore (`server/models/Document.ts:1531`), a delete (`:1576`) and an
archive (`:1754`) move `updatedAt` but queue no update, and only `documents.publish`,
`documents.update` and `documents.update.debounced` make revisions
(`RevisionsProcessor.ts:12-16`). So no revision ever holds the edit. The other 14 live documents
of the run, edited and never deleted, got their revisions.

`disk=none | run` (`restore=yes`) gave `fp=59e957d08f759b6c` twice. The schedule is
`regressions/edit-without-revision-after-a-delete-and-a-restore.schedule`. By the code an
archive within 5 minutes of the last edit has the same effect; no run archived a document.

### 2. New: an acknowledged upload is gone after a power cut a few seconds later

`disk=cut | run C=10` (`restore=no`) failed `writes.acked-outcome`: the two uploads of the run,
acknowledged at steps 3 and 8, read back as missing after the recovery boot
(`a.a13.1.1beae57c0655 was acknowledged and ended succeeded, but its effect is not there`). The
attachments' records are in PostgreSQL, and every document acknowledged before the cut is there.

`LocalStorage.store` creates the file and pipes the upload into it
(`server/storage/files/LocalStorage.ts:85-87`), and `files.create` answers as soon as the
stream ends (`plugins/storage/server/api/files.ts:81-96`). No code under `server/` calls
`fsync`. A power loss before the kernel writes the file back leaves the record without its
file, and every document that embeds it shows a broken image or file.

The schedule gave `fp=f792d94a64ac13d3` twice, and `disk=none | run C=10` (no disk cache: the
file was only in the guest's memory) lost the same two uploads (`fp=c1f96434d0753ced`). The
contrast: with the cut before step 40 (`disk=cut | run C=40`, `fp=fec16b80ceb9e07b`) all 14
acknowledged uploads read back with their bytes, the last one acknowledged about 6 s before the
cut. The schedule is `regressions/attachment-lost-after-a-power-cut.schedule`.

### 3. Held back: an edit acknowledged just before a power cut never gets a revision

The same power cut leaves `d7 holds w19, its newest revision w7`. The edit is in PostgreSQL, but
the job that makes its revision 5 minutes later lived only in Redis
(`server/models/Event.ts:86-88`, `DebounceProcessor.ts:16-23`). Redis runs with its default
snapshots and no append-only file, as the documentation's Compose file leaves it, so the job is
gone after the cut and nothing in PostgreSQL says that a revision is owed. Held back: Redis's
configuration decides the loss, and the impact is the history only; the next edit's revision
holds the newer text.

## The duplicate searches

`gh search issues` and `gh search prs` in outline/outline on 2026-12-01:

- Finding 1: "revision missing", "revision not created", "history missing", "restore revision",
  "debounce revision", "missing from history", "updatedAt debounce", "history archive",
  "revisions not saved", "DebounceProcessor", "documents.update.delayed", and the lists of
  "revisions" and "history". Nothing about a revision missing after a delete, a restore or an
  archive. Related, not the same: #1607 (closed, the debounce itself), #7868 (closed, API updates
  while a user has the page open), PR #14714 (merged, restored revisions overwritten on the next
  edit), #12964 (closed, the history's diff display).
- Finding 2: "fsync", "attachment lost", "uploads disappear", "local storage file",
  "FILE_STORAGE local", "attachment empty file", "attachment missing after restart". Nothing
  about lost uploads after a crash. Related, not the same: #9765 (closed, media that does not
  load), #13824 (closed, orphaned attachment rows on a failed upload), #14524 (closed, the
  storage directory's owner), #14166 (closed, signed URLs cached too long).
- Finding 3: "redis restart", "redis persistence", "redis queue lost", "bull jobs lost", "redis
  data loss". Nothing about lost jobs or revisions. Related: #13141 (closed, collaborative
  persistence gated on a Redis set).

## The explorations

All on hvx, `--strategy process --storage-faults --no-shrink`, on the build `restore=no`.

| seeds | workers | failures | judged |
|---|---|---|---|
| 1-3 | 2 (the exploration ended with status 141 after the host's OOM killer ended an engine) | 2 | 1 finding 3 (a power cut and a kill of Redis), 1 a clock step back of a day (seed 3): two documents had no revision within 600 s; not judged further, because a step of a day is not realistic |
| 4-9 | 1 | 2 | 2 finding 3 (power cuts) |

Every other check held in all nine schedules: no acknowledged write or upload ended other than
acknowledged, the search found every live document, and Outline served after the heal. The
directed runs of findings 2 and 3 are in "What was found".

## What hydo lacked

- **A reaction's power cut came at the end.** `disk=cut | run A=ol.upload_acked+200:cut` logged
  "power cut due" right after the first upload, but the workload ran its 40 steps and the cut
  came after the last one ("POWER CUT at the reaction ..."), so the upload was 40 s old. The
  campaign used `C=10` instead.
- **Redis's data directory on an own file system.** The Redis 8 image's entrypoint does not give
  `/data` to its user when the directory holds `lost+found` ("Unknown file './lost+found' found
  in data dir. Permissions will not be modified"). Redis then failed every snapshot, refused every
  write, and Outline's queue stopped. `setup: chown 999:999` fixed it; `hydo build` gave no
  warning for it.
- **The client's state across a power cut.** The test client kept the ids of its uploads in
  `/tmp`, which a power cut empties, so the first read-back after a cut could not judge the
  uploads. It now finds an attachment by its name through the API. hydo carries
  `$HYDO_OUTCOMES` across a cut, but no other file of the client.
- **Memory on a shared host.** As in the ScyllaDB example: two runs ended `ERROR harness boot vm`
  (`HVX_SET_DISK: Out of memory`) and one with "the engine exited" while other sessions ran.
- **Long builds.** The root of 2,496 MiB (Outline's image is 1,163 MiB) took about 25 minutes to
  build on the shared disk; the client partition made a client change take seconds.

## Summary (moved from AGENTS.md)

**Outline with PostgreSQL and Redis (M417, tentative number).** Outline 1.13.0 runs with
PostgreSQL 18.7 and Redis 8.12.0 from the official images in one hvx guest of 3,072 MiB, in
`hydo/onboard/examples/outline` (RESULTS.md), in the shape of the Compose file of Outline's Docker
documentation with local file storage. A Go client creates the workspace with
`installation.create`, then creates, edits, deletes and restores documents and uploads
attachments through the API. A messages check with `acked_outcome` judges every write and every
upload's bytes, and two `eventually_` checks judge the revisions and the search after the heal.
Three candidates; outline/outline#15009 and #15010 are posted:

- New: an edit that a delete and a restore follow within 5 minutes never gets a revision, without
  faults (`disk=none | run`).
- New: an acknowledged upload on local storage is gone after a power cut a few seconds later,
  because the file is not synced (`disk=cut | run C=10`).
- Held back: an edit acknowledged just before a power cut never gets a revision, because the job
  lives only in Redis.

Open item 218 has what is left.
