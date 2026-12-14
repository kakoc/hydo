# Paperless-ngx under hydo: the document archive with PostgreSQL and Valkey

Paperless-ngx (github.com/paperless-ngx/paperless-ngx) keeps scanned and uploaded documents. Its
container runs a web server (Django under granian), a Celery worker that consumes each upload,
and Celery beat. It keeps the documents' rows in PostgreSQL, its task queue in Valkey (a Redis
fork), and the files in its media directory. This example runs Paperless as its PostgreSQL
Compose file runs it, in one guest of hvx on the bare-metal machine, and looks for bugs that
nobody reported.

## The short answers

- **What was found?** Two candidates. The empty original after a power cut is posted as
  [paperless-ngx/paperless-ngx#15052](https://github.com/paperless-ngx/paperless-ngx/issues/15052);
  the worker kill is held.
  1. **New: a document that the API accepted is lost when the worker stops during its
     consumption.** Celery acknowledges the task when it starts it, so a killed worker drops it
     for good; the file stays in the scratch directory
     (`regressions/document-lost-when-the-worker-stops-during-its-consumption.schedule`).
  2. **New: a consumed document's original is an empty file after a power cut.** The consumer
     writes the original without an fsync and commits the row; every document of the last
     30 s before the cut downloads as 0 bytes
     (`regressions/empty-original-after-a-power-cut.schedule`).
- **What held?** Every acknowledged tag change, note, trash and restore, and every document
  consumed more than 30 s before a power cut, under kills, graceful stops, pauses, network
  faults, one service's power loss, power cuts and clock steps of up to 30 days.
- **What did hydo lack?** An image whose supervisor must be process 1, a top-level `env:` that
  does not reach image services, a graceful stop that signals every process of a service, and
  no output of the setup and the final commands (section "What hydo lacked").

## The version

Paperless-ngx 3.5.1, the newest release on 2026-12-01 (tag `v3.5.1`, 2026-11-18, commit
`35b0439`), from the image `ghcr.io/paperless-ngx/paperless-ngx:3.5.1` (amd64
`sha256:f477d12a1ff8740d9a32bccc50814cd7740bf00d5e2694c294ae0334bb956539`), with
`postgres:18.7` and `valkey/valkey:9-alpine`, the images of
`docker/compose/docker-compose.postgres.yml`. The code of each finding is the same on the
default branch `dev` at `8464a91b` (2026-12-01). The runs used hydo built from the campaign's
tree (0.10.0 and the milestones after it) on hvx.

## The promises

Unconfirmed by the owner; taken from Paperless's documentation and API:

- A document that the API accepted (`post_document` answers 200 with a task's id) becomes a
  document, or a task that failed and says why.
- A document is stored once, with its row and its original file.
- Tag changes, notes, trash and restore stay as Paperless acknowledged them.

## The project

`hydo/hydo.yaml` is written by hand from `docker/compose/docker-compose.postgres.yml` and its
`docker-compose.env`. The changes are listed at the top of `hydo/hydo.yaml`:

- The image's supervisor, s6-overlay's `/init`, must run as process 1, and no service of a hydo
  guest is process 1. The container's three long-running programs therefore run as three
  services of one image (`root.share_images: true`), with the commands of the image's s6
  scripts: `webserver` (the scripts' migrations, superuser and search index, then granian),
  `worker` (the Celery worker) and `scheduler` (Celery beat).
- The folder consumer (`svc-consumer`) is left out, because the client uploads through the API.
- As in the one container, the three services share the volumes `data` and `media` and the
  scratch directory `/tmp/paperless`, where an upload waits for its consumption. Here they are
  directories of the data disk, and each service gets a `/dev/shm` as Docker gives one.

The guest has 3,072 MiB. The root of 3,456 MiB holds about 3,207 MiB, because the disk image must
stay under the 4,096 MiB that hvx maps.

## The workload

The test client `plc` (`../client`, Go) speaks Paperless's REST API with HTTP basic
authentication as the admin that `PAPERLESS_ADMIN_USER` creates. `first_init` creates two tags.
The commands:

- `parallel_driver_upload` and `parallel_driver_upload2`: `POST /api/documents/post_document/`
  of a new text file of 20 to 220 words, with its title. Text needs no OCR: each consumption
  takes about 2 s. An answer that is not certain is sent again with the same bytes, at most 3
  times. The command then waits up to 40 s for the document, to learn its id.
- `parallel_driver_tag`: `PATCH /api/documents/<id>/` with another of the four sets of the two
  tags.
- `parallel_driver_note`: `POST /api/documents/<id>/notes/`.
- `parallel_driver_trash` and `parallel_driver_restore`: `DELETE /api/documents/<id>/` into the
  trash, and `POST /api/trash/` with `action: restore`.

A 2xx acknowledges a write, and a 4xx fails it. Every other answer, a timeout and no answer
leave its outcome unknown.

## The checks

- `writes` (a messages check with `acked_outcome`): the read-back waits up to 420 s until every
  accepted upload is a document, then lists every document, live and in the trash, by its title.
  It downloads each original and compares its sha256, and reads each document's tags and notes.
  Every acknowledged write must end as acknowledged, unless a later write of the same document
  replaced it. For an accepted upload that is no document, it writes the task and the files in
  the scratch directory to the console.
- `eventually_serves`: within 420 s of the heal, Paperless consumes a new document.

## Without faults, and the regressions

`disk=none | run` passed with `fp=a4b5d6964241f5c6`: 30 uploads became 30 documents, and 14 tag
changes, 13 notes, 12 trashes and 10 restores ended as acknowledged.

| regression | finding | verdict | fingerprint |
|---|---|---|---|
| `document-lost-when-the-worker-stops-during-its-consumption.schedule` | 1 | VIOLATION `[writes.acked-outcome]` | `0e0ca4257b8ad728`, twice |
| `empty-original-after-a-power-cut.schedule` | 2 | VIOLATION `[writes.acked-outcome]` | `5ce2fe261e7d87eb`, twice |

The fingerprints are those of `hydo run` of each schedule on the final client.

## What was found

### 1. New: a document that the API accepted is lost when the worker stops during its consumption

`disk=none | run K=worker@11+1` (SIGKILL to the worker before round 11, a restart before round
12) fails `writes.acked-outcome`. On an earlier client it gave `fp=51583dcf18d5f29b` twice:
`i.d17.1.b63f715877e3 was acknowledged and ended succeeded, but its effect is not there`. The
worker's log before the kill ends with `Consuming d17.txt`. The worker after the restart is ready
and never receives d17's task. At the end, 420 s after the heal, there is no document d17, its
task is still listed, and `d17.txt` is still in the scratch directory, with the working copy
beside it. On the final client the same schedule gave `fp=0e0ca4257b8ad728` twice and lost d13,
d17 and d19. The worker had received their tasks and not started them: their files wait in the
scratch directory without a working copy.

`PostDocumentView` writes the upload to the scratch directory, queues `consume_file` and answers
with the task's id (`src/documents/views.py:3472-3515`). The Celery settings set no
`task_acks_late` (`src/paperless/settings/__init__.py:705-740`), so Celery acknowledges a task
to the broker when the worker starts it. A worker that stops during the task leaves nothing to
deliver again, and no code looks at the scratch directory at start. A task that the worker had
received but not started stays unacknowledged in Valkey; Kombu's Redis transport gives it back
only after its `visibility_timeout` of 3,600 s (`kombu/transport/redis.py:644` in the image's
Kombu 5.6.2), because Paperless sets no other value.

A clock step forward of 3,700 s after the kill brings those back: `K=worker@11+1 T=20:3700`
(`fp=f89f29b05347e9e2`), `K=worker@10+1 T=20:3700` (`fp=7ba593ff9cd62bda`) and
`K=worker@13+1 T=20:3700` (`fp=2a4f81de6b32dd8e`) passed with all 79 acknowledged operations.
So a task that was received and not started waits an hour; the task that runs at the kill, as d17
did on the earlier client, is acknowledged already and does not come back. None of the three
kills with the clock step hit a running consumption.

Contrast: `K=webserver@11+1`, the web server killed at the same moment instead, passed
(`fp=e3412be9c4aa39cd`). A realistic trigger is `docker compose restart` during a long OCR:
Docker kills the container 10 s after its SIGTERM.

A kill of Valkey loses an accepted document the same way. Seed 3 of the exploration
(`K=broker@37+2 N=broker@1-4:loss,61% P=webserver@14+5 T=28:-86400`) lost d51: its task was
queued and not yet in Valkey's snapshot. With the default configuration that the Compose file
keeps, Valkey writes a snapshot 300 s after 100 changes, or 60 s after 10,000. After the restart, `d51.txt` waits in the scratch directory without a
working copy, so no consumption started.

### 2. New: a consumed document's original is an empty file after a power cut

`disk=cut | run C=10` failed `writes.acked-outcome` (`fp=14bd1672b8cc4ad7` twice on an earlier
client, `fp=5ce2fe261e7d87eb` twice on the final one): the documents d1, d5, d6 and d10 and the
restored d0 exist after the recovery boot, and each
original downloads as the empty file (`the document is filee3b0c44298fc`, the first digits of
the empty file's sha256).

`ConsumerPlugin._write` copies the file with `shutil.copyfileobj` and closes it without an
fsync (`src/documents/consumer.py:1013-1018`). Inside the same transaction the consumer saves
the document, deletes the upload from the scratch directory, and commits
(`consumer.py:608-774`). PostgreSQL syncs the row; the original's data waits in the page cache
for the writeback.

`disk=cut | run C=40` shows the window (`fp=4e5a371eb6cc04d8`). The 11 uploads acknowledged up to
40 s before the cut read back with their bytes. The 8 acknowledged in the last 32 s read back
as empty files, and the last one has no file at all.

## The duplicate searches

`gh search issues` and the discussions' search (GraphQL) in paperless-ngx/paperless-ngx on
2026-12-01:

- Finding 1: "acks_late", "acks late", "task_reject_on_worker_lost", "visibility_timeout",
  "WorkerLostError", "task lost restart", "celery worker killed", "document lost", "document
  never consumed", "stuck in queue after restart", "upload lost container restart", "scratch",
  in issues, pull requests and discussions. Nothing about a task lost by a worker that stops.
  Related, not the same: discussion 13923 (a failed enqueue from the consume folder while the
  broker is down, fixed by PR #13935), discussion 12183 (a pool child killed, which Celery
  records as a failed task), discussion 11845 (keep failed documents).
- Finding 2: "fsync", "power outage", "power loss", "empty file after power", "original file
  empty", "0 bytes", "zero byte", "checksum mismatch power", "sanity checker checksum mismatch",
  "corrupted after power failure". Nothing names the missing sync. Related: #1144 (closed in
  2022, "~200 files now 0 bytes in archive/original/thumbnail folder", no cause found),
  discussions 12549 and 14036 (checksum mismatches and missing originals, no cause).

## The explorations

On hvx, `--strategy process --storage-faults --no-shrink`, `--workers 2`:

| seeds | failures | judged |
|---|---|---|
| 1-8 | 5, each reproduced once | 4 finding 2 (power cuts at step 40; seed 1 also kills the worker at step 1), 1 finding 1 (seed 3, a kill of Valkey) |

The three other schedules held every check, with kills and graceful stops of the scheduler, a
pause of PostgreSQL, a power loss of Valkey or PostgreSQL, packet loss to Valkey, and clock
steps back of up to 30 days. A run takes about 12 minutes, because the read-back waits up to
420 s for the consumptions; no second round ran, because the first round found both
candidates. The directed runs of the findings are in "What was found".

## What hydo lacked

- **An image whose supervisor must be process 1.** The image's `/init` (s6-overlay) refuses to
  run as any other process, so the example splits the container into three services and copies
  the commands of the s6 scripts. A change of those scripts in a later image is not followed.
- **A top-level `env:` for image services.** The first run failed with `PAPERLESS_SECRET_KEY is
  not set`: the top-level `env:` reaches the commands but not the image services, and `hydo
  build --check` said nothing. Each service now carries its own `env:`.
- **Docker's `/dev/shm`.** Celery's pool failed with `PermissionError` at its first lock until
  each service got a tmpfs on `/dev/shm`.
- **A graceful stop of the main process only.** `K=worker@11+1:term` sent SIGTERM to the pool's
  child too (`Process 'ForkPoolWorker-9' exited with 'signal 15 (SIGTERM)'`), while `docker stop`
  signals the container's process 1, whose warm shutdown waits for the running task. The stop
  could not serve as the contrast of finding 1.
- **The output of the setup and of the final command.** Neither the console of `first_init` nor
  the read-back's own output is kept in the run directory, so the read-back writes its notes to
  the console.
- **`ready:` for a service without a port.** The worker's readiness asks Celery's `inspect
  ping`, and beat's is `true`.

## Summary (moved from AGENTS.md)

**Paperless-ngx with PostgreSQL and Valkey (M423, tentative number).** Paperless-ngx 3.5.1 runs
with PostgreSQL 18.7 and Valkey 9 from the official images in one hvx guest of 3,072 MiB, in
`hydo/onboard/examples/paperless` (RESULTS.md), in the shape of
`docker/compose/docker-compose.postgres.yml`. The image's s6 supervisor must be process 1, so its
web server, Celery worker and Celery beat run as three services of one image. A Go client uploads
text files through `post_document`, changes tags, adds notes, and moves documents to the trash
and back. A messages check with `acked_outcome` waits for the consumptions and judges every
write and every original's bytes. Two candidates; the empty original is posted as paperless-ngx/paperless-ngx#15052, the worker kill is held:

- New: a document that the API accepted is lost when the worker stops during its consumption,
  because Celery acknowledges the task when it starts it (`disk=none | run K=worker@11+1`).
- New: a consumed document's original downloads as an empty file after a power cut within
  about 30 s, because the consumer writes it without an fsync (`disk=cut | run C=10`).

Open item 225 has what is left.
