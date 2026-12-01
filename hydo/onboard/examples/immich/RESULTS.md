# Immich under hydo: the photo library with PostgreSQL and Valkey

Immich (github.com/immich-app/immich) keeps photos and videos that its apps and its web page
upload. Its server is one Node.js process with an API worker and a background worker. It keeps
the assets' rows in PostgreSQL, its job queue in Valkey (a Redis fork), and the files in its
upload directory. This example runs Immich as the release's Compose file runs it, without the
machine-learning service, in one guest of hvx on the bare-metal machine, and looks for bugs that
nobody reported.

## The short answers

- **What was found?** One candidate, not posted.
  1. **New: a photo uploaded again soon after a permanent delete is answered "duplicate" and
     is gone.** The upload's duplicate check finds the deleted asset, which waits for its
     deletion job; the job then removes it. No fault is needed
     (`regressions/reupload-after-a-permanent-delete-is-gone.schedule`).
- **What held?** EXPLORATION
- **What did hydo lack?** A warning for an entrypoint that writes to the read-only root, the
  4,096 MiB disk of hvx, no output of the setup and the final commands, and a database storage
  that the WAL filled (section "What hydo lacked").

## The version

Immich 3.4.2, the newest release on 2026-12-01 (tag `v3.4.2`, 2026-11-18, commit `b6b4b80d`),
from the image `ghcr.io/immich-app/immich-server:v3.4.2` (amd64
`sha256:17eee2e51be12fe7c2d0bc0b5a851c5ffbdf62fca97b975373df7c5d62a13b4b`), with the database
image `ghcr.io/immich-app/postgres:14-vectorchord0.4.3-pgvectors0.2.0` and `valkey/valkey:9` at
the digests of the release's `docker-compose.yml`. The code of the finding is the same on `main`
at `95164fe7` (2026-12-01). The runs used hydo built from the campaign's tree (0.10.0 and the
milestones after it) on hvx.

## The promises

Unconfirmed by the owner; taken from Immich's API and code:

- An upload that Immich acknowledged (201 "created", or 200 "duplicate" with an asset's id) is
  an asset of the library whose original reads back with its bytes, also across a crash, a power
  cut, and a restart of the database or of Valkey.
- At most one asset holds one photo's bytes, also when an upload is sent again after an answer
  that was not certain.
- A trash, a restore, a permanent delete and an album change stay as Immich acknowledged them.

## The project

`hydo/hydo.yaml` is written by hand from the release's `docker-compose.yml` and `example.env`:
`database`, `redis` and `immich`, each with its data on a file system of its own. The changes are
listed at the top of `hydo/hydo.yaml`:

- The `immich-machine-learning` service is left out. The server's configuration file
  (`/etc/immich.json`) turns machine learning off, and the version check and the reverse
  geocoding, because the guest has no network.
- Valkey's `/data`, the image's volume that the Compose file leaves anonymous, is on a file
  system of its own, so it lives across a restart as the anonymous volume does.
- The database image's entrypoint writes `/etc/postgresql/postgresql.conf` at every start, so
  that directory is a tmpfs.

The guest has 4,096 MiB. The root of 3,008 MiB holds about 2,735 MiB, because the disk image must
stay under the 4,096 MiB that hvx maps.

Two build parameters change the workload. `reupload` (`yes` by default) makes
`parallel_driver_reupload` upload a photo deleted for good again; the explorations past finding 1
use `reupload=no`. `probe` (empty by default) takes delays in seconds, such as `1,3,10,30`:
`first_init` then measures a re-upload after a permanent delete once for each delay.

## The workload

The test client `imc` (`../client`, Go) speaks Immich's API with an API key. `first_init`
creates the admin with `admin-sign-up`, an API key and one album. A photo is a PNG of 8 to 64
pixels a side whose pixels come from the command's seed; its bytes are kept on the data disk for
a re-upload. The commands:

- `parallel_driver_upload` and `parallel_driver_upload2`: `POST /api/assets` of a new photo with
  the `x-immich-checksum` header. An answer that is not certain is sent again with the same
  bytes, at most 3 times.
- `parallel_driver_reupload`: the bytes of a photo deleted for good, uploaded again.
- `parallel_driver_trash`, `parallel_driver_restore` and `parallel_driver_purge`:
  `DELETE /api/assets` into the trash, `POST /api/trash/restore/assets`, and `DELETE /api/assets`
  with `force: true`.
- `parallel_driver_add` and `parallel_driver_remove`: `PUT` and `DELETE` of
  `/api/albums/<album>/assets`.

A 2xx acknowledges a write, and a 4xx fails it. Every other answer, a timeout and no answer
leave its outcome unknown.

## The checks

- `writes` (a messages check with `acked_outcome`): the read-back finds each photo by its sha1
  (`POST /api/search/metadata` with `withDeleted`), downloads its original, asks the trash's
  timeline whether it is in the trash, and lists the album. Every acknowledged write must end as
  acknowledged, unless a later write of the same photo replaced it; two assets with one photo's
  bytes fail it too. An asset deleted for good whose deletion job has not run counts as gone,
  and the read-back writes it to the console with the answer to an upload of the same bytes.
- `eventually_serves`: within 300 s of the heal, Immich takes a new upload.
- `eventually_probe`: every re-upload of the probe that Immich acknowledged is an asset of the
  library (without a probe it holds at once).

## Without faults, and the regressions

REGRESSIONS

## What was found

### 1. New: a photo uploaded again soon after a permanent delete is answered "duplicate" and is gone

The probe (`--set probe=1,3,10,30`, then `disk=none | run`) uploads a new photo, deletes it with
`force: true`, waits, uploads the same bytes again, and looks 60 s later:

| wait | answer to the second upload | 60 s later |
|---|---|---|
| 1 s | 200 `{"status":"duplicate","id":<the deleted asset>}` | `GET /api/assets/<id>`: 400 "Not found" |
| 3 s | 200 duplicate, the deleted asset | gone |
| 10 s | 200 duplicate, the deleted asset | gone |
| 30 s | 201 created, a new asset | there, its original reads back |

The workload found it first: in `disk=none | run` with `reupload=yes`, the re-upload `u.c0.5`,
1 s after a permanent delete, was answered `{"status":"duplicate","id":"e2591354-…"}`, the
deleted asset's id, and at the end no asset held the bytes.

A permanent delete only sets `status: deleted` and queues `AssetEmptyTrash`, which queues
`AssetDelete` for each asset (`server/src/services/asset.service.ts:374-386`,
`server/src/services/trash.service.ts:43-58`). The upload's interceptor asks
`getUploadAssetIdByChecksum`, which matches by owner and checksum and does not look at the
status (`server/src/repositories/asset.repository.ts:682-693`), and answers "duplicate" without
storing the file (`asset-media.service.ts:46-58`). The deletion job then removes the asset
(`asset.service.ts:302-336`). The times are guest time on hvx; on other hardware the window
is as long as the deletion job takes to run.

When the deletion job is lost, the window is longer. In `disk=cut | run C=10` on an earlier
client (`fp=2bbbbdb5ee3feba8` twice), a permanent delete 1 s before the cut left the asset's row, with its
`deletedAt` set, after the recovery boot: Valkey runs without persistence, as the Compose file
leaves it, and nothing queues the job again. The nightly `AssetDeleteCheck` removes such an
asset only when its `deletedAt` is older than the trash's 30 days
(`asset.service.ts:279-299`).

## The duplicate searches

`gh search issues`, `gh search prs` and the discussions' search (GraphQL) in
immich-app/immich on 2026-12-01: "getUploadAssetIdByChecksum", "permanently deleted duplicate",
"deleted permanently upload again", "empty trash re-upload", "upload after delete duplicate",
"duplicate status deleted asset", "AssetDeleteAll", "force delete duplicate upload",
"re-upload", "trash duplicate", "re-upload after permanently deleted". Nothing about a re-upload
after a permanent delete. Related, not the same:

- #25027 (closed as a duplicate) and #31453 (open): a re-upload of a photo in the trash is
  answered "duplicate" and the photo stays in the trash. There the photo still exists.
- PR #26625 (closed, not merged): restore a trashed asset when its duplicate is uploaded.
- #33737 (open): the Android app keeps an asset that the server deleted within seconds.
- #32726 (open): assets left without processing when queued jobs are lost.

## The explorations

EXPLORATIONS

## What hydo lacked

- **A warning for an entrypoint that writes to the read-only root.** The database image's
  entrypoint copies its configuration to `/etc/postgresql` at every start; the first run ended
  `ERROR service start (database)` after the service died, and `hydo build --check` had said
  nothing. A tmpfs on `/etc/postgresql` fixed it.
- **The disk of hvx.** The 4,096 MiB that hvx maps forced the root down to 1.1 times its
  content, and a storage of 32 MiB failed the build after 20 minutes
  (`Total journal size too big for filesystem`) although `--check` had accepted it.
- **A database storage for the WAL.** The image sets `max_wal_size = 5GB`; a storage of 384 MiB
  filled in a run of a few minutes (`PANIC: could not write to file "pg_wal/xlogtemp"`), and no
  warning compared the two.
- **The output of the setup and of the final command.** The probe runs in `first_init`, whose
  console is not kept, so it writes its lines to a file that the read-back prints.

## Summary (moved from AGENTS.md)

SUMMARY
