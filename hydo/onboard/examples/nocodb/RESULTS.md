# NocoDB under hydo: the spreadsheet database with PostgreSQL and Redis

NocoDB (github.com/nocodb/nocodb) puts a spreadsheet interface and a REST API on top of a SQL
database. Its server is a Node.js program. It keeps its metadata and the rows of its default data
source in PostgreSQL, its cache and job queue in Redis, and the files of attachment fields in its
data directory. A second container of the same image, the worker, runs the jobs. This example runs
NocoDB as its quickstart Compose file runs it, in one guest of hvx on the bare-metal machine, and
looks for bugs that nobody reported.

## The short answers

- **What was found?** One candidate, not posted.
  1. **New: an acknowledged attachment downloads as an empty file after a power cut.** The
     local storage writes each uploaded file without an fsync, and the row that holds the
     attachment commits; every attachment of the last 25 s before the cut is empty or missing
     (`regressions/empty-attachment-after-a-power-cut.schedule`).
- **What held?** Every acknowledged row insert, bulk insert (whole or not at all), update and
  delete, and every attachment older than about 30 s at a cut, under kills, graceful stops,
  pauses, network faults, one service's power loss, power cuts and clock steps of 30 days and
  one year, in two rounds of exploration (32 seeds).
- **What did hydo lack?** Nothing that stopped the example: the output of the setup and of the
  final command is still not kept, and `/tmp` cannot be a mount (section "What hydo lacked").

## The version

NocoDB 2026.11.0, the newest release on 2026-12-14 (tag `2026.11.0`, 2026-11-26, commit
`97aaa5aee6`), from the image `nocodb/nocodb:2026.11.0` (amd64
`sha256:8ece332c2ebcf55aba9f7b1669b41995b983e91641b305d67aff6d4e237e2897`), with
`postgres:17.10` and `redis:7` (7.4.12), the images of
`docker-compose/1_Auto_Upstall/docker-compose.yml`. The code of each finding is the same on the
default branch `develop` at `d9001b9e4f` (2026-12-14). The runs used hydo built from the
campaign's tree (0.10.0 and the milestones after it) on hvx.

## The promises

Unconfirmed by the owner; taken from NocoDB's documentation and API:

- A row that the API inserted, updated or deleted stays as the API answered.
- A bulk insert (one `POST /api/v2/tables/<t>/records` with a list) takes effect whole or not at
  all: NocoDB runs it in one transaction.
- A row is stored once.
- An attachment that the API accepted downloads with its bytes.

NocoDB's API has no idempotency key, so a request sent again after a timeout may insert a second
row by design. The client therefore sends no request again, and the example does not test the
promise "no duplicate rows from a retried request".

## The project

`hydo/hydo.yaml` is written by hand from `docker-compose/1_Auto_Upstall/docker-compose.yml`. The
changes are listed at the top of `hydo/hydo.yaml`:

- The release's tag `2026.11.0` instead of `latest`, and Redis 7 by its digest.
- The services `nocodb` and `worker` share the volume `nocodb_data` (`/usr/app/data`, where the
  attachments are). Here it is a directory of the data disk that both services mount.
- Telemetry is off (`NC_DISABLE_TELE`), because the guest has no network.
- No restart policy: the Compose file's `restart: unless-stopped` would retry a server that
  stops while it starts (section "Not a finding").

The guest has 3,072 MiB.

## The workload

The test client `ncc` (`../client`, Go) speaks NocoDB's REST API with an API token. `first_init`
signs up the first user, makes an API token, a base and the table `items` with the columns `key`
(text), `val` (number) and `files` (attachment). The commands:

- `parallel_driver_insert` and `parallel_driver_insert2`: `POST /api/v2/tables/<t>/records` with
  one row.
- `parallel_driver_bulk`: the same with 2 to 8 rows in one request.
- `parallel_driver_update`: `PATCH /api/v2/tables/<t>/records` with a new `val`.
- `parallel_driver_delete`: `DELETE /api/v2/tables/<t>/records`.
- `parallel_driver_attach`: `POST /api/v2/storage/upload` of a small text file, then `PATCH` of
  the row's `files` with the attachment that the upload answered.

A 2xx acknowledges a write, and a 4xx fails it. Every other answer, a timeout and no answer
leave its outcome unknown.

## The checks

- `writes` (a messages check with `acked_outcome`): the read-back lists every row of the table
  and finds each by its key. It marks a key that two rows hold and a bulk insert of which only
  some rows exist, and downloads every row's attachment and compares its sha256. Every
  acknowledged write must end as acknowledged, unless a later write of the same row replaced
  it.
- `eventually_serves`: within 420 s of the heal, NocoDB takes a new row.

## Without faults, and the regressions

`disk=none | run` passed twice with `fp=0af56232924e9b91`: 27 single inserts, 10 bulk inserts,
14 updates, 14 deletes and 13 attachments were acknowledged, and every one ended as
acknowledged.

| regression | finding | verdict | fingerprint |
|---|---|---|---|
| `empty-attachment-after-a-power-cut.schedule` | 1 | VIOLATION `[writes.acked-outcome]` | `c00164ff9ebabf00`, twice |

The fingerprints are those of `hydo repro --regressions` on the final client.

## What was found

### 1. New: an acknowledged attachment downloads as an empty file after a power cut

**What breaks.** A client uploads a file with `POST /api/v2/storage/upload` and stores the
answer in a row's attachment field. Both answer 200, and the row commits in PostgreSQL. A power
cut within about the next 30 s leaves the row with its attachment, but the file downloads as 0
bytes, or is not there at all.

**The evidence.** `disk=cut | run C=20` (a power cut before round 20 with a volatile disk
cache) fails `writes.acked-outcome`: `a.f17.1`, `a.f20.1` and `a.f26.1` end with `the row is
empty`. The three were acknowledged 3 to 6 s before the cut. Every insert, bulk insert, update
and delete of a row held. Of every attachment that a read-back judged in the cut runs and the
exploration, the 18 acknowledged 0 to 24.6 s before the cut were empty or had no file, and the 7
acknowledged 47.6 s or more before it read back with their bytes.

**The cause.** `packages/nocodb/src/plugins/storage/Local.ts:22-33`, `Local.fileCreate`, reads
the upload's temporary file, writes it to `nc/uploads/...` with `fs.writeFile` and unlinks the
temporary file, with no `fsync` of the file or of its directory.
`packages/nocodb/src/services/attachments.service.ts:174-200` answers with the attachment right
after it. With ext4's delayed allocation, the file's data reaches the disk at the next
writeback, about 30 s later by Linux's defaults. The code is the same on `develop`.

**How realistic.** Local storage is NocoDB's default. A self-hosted NocoDB without a UPS that
loses power within half a minute of an upload shows the attachment with an empty file.

## Not a finding

Exploration seed 25 and `disk=none | run K=nocodb@13+1` end with `ERROR nocodb restart failed`:
the restarted server stops at once with `Failed to start server: Error: Redis is already
connecting/connected`, from Bull's queue setup (`node_modules/bull/lib/queue.js:1384`). It is a
race at start (the same kill before round 11 passed). The Compose file restarts the server
(`restart: unless-stopped`), and with that policy in the folder the same kill passed
(`fp=770b235ca95a1bc7`). The folder sets no restart policy, so that its recorded values stay.

## The duplicate searches

NocoDB's issues, on 2026-12-14: "attachment fsync", "attachment empty file after restart",
"attachment lost power", "attachment 0 bytes", "attachment missing after crash", "attachment
corrupt", "attachment lost", "attachments disappeared", "file missing uploads", "zero byte",
"crash attachment", "fsync". Nothing names finding 1. #11995 (closed) is about attachments that
disappeared with Backblaze B2, another storage.

## The explorations

| exploration | seeds | options | failed | causes |
|---|---|---|---|---|
| n-exp1 | 1 to 20 | `--strategy process --storage-faults --no-shrink` | 4 (seeds 5, 6, 12, 20) | each finding 1, with `C=40` on `disk=cut` |
| n-exp2 | 21 to 32 | `--strategy process --no-shrink --without cut,powerloss --workers 1` | 1 (seed 25) | NocoDB did not start after a kill (section "Not a finding") |

## What hydo lacked

- **The output of the setup and of the final command.** As in open item 225, the run directory
  keeps each composed command's output, but not `first_init`'s and not the read-back's. The
  read-back's notes about a lost attachment are therefore only in the history records.
- **A mount on `/tmp`.** Compose gives each container its own `/tmp`. `hydo build --check`
  refuses a mount whose target is `/tmp`, so the services share the guest's `/tmp`, where
  NocoDB's uploads wait for the storage. Nothing failed from it. Milestone 431 (tentative
  number) found that each image service has its own `/tmp` already (the guest's folder
  `/tmp/oci/<service>`, since Milestone 331), so the services did not share it. A mount on
  `/tmp`, a tmpfs or a volume, is allowed since then.

## The API consistency check (Milestone 571, tentative number)

`consistency/hydo/` runs the same services with hydo-drive's consistency workload instead of the
client's workload: rows of a new table are created, updated, read, listed and deleted from three
clients at once, and the check `api.r0` (`type: api-consistency`) judges what they saw. On hvx two
runs without faults gave `1653de90610111af` with 96 reads judged, and seeds 1 to 20 found nothing:
no stale read through the cache in Redis, and a list that agreed with the reads after the faults.
`docs/design/api-consistency.md` has the numbers.

At the fingerprint epoch 12 (Milestone 578, tentative number), with the re-pinned hydo-drive
(`f72e324a…`) and the programs of the epoch 12's pass over the published 0.16.0 Linux release, two
runs without faults on hvx gave `c2f4d2d344f851a5` with 96 reads judged. The seeds 1 to 20 were not
run again.

## Summary (moved from AGENTS.md)

**NocoDB with PostgreSQL and Redis (M425, tentative number).** NocoDB 2026.11.0 runs with
PostgreSQL 17.10 and Redis 7 from the official images in one hvx guest of 3,072 MiB, in
`hydo/onboard/examples/nocodb` (RESULTS.md), in the shape of
`docker-compose/1_Auto_Upstall/docker-compose.yml`: the server and the worker of one image
share the data directory. A Go client inserts rows one at a time and in bulk, updates and
deletes them, and uploads attachments into them. A messages check with `acked_outcome` judges
every write, every bulk insert's atomicity and every attachment's bytes. One candidate, not
posted:

- New: an attachment that the API accepted downloads as an empty file after a power cut within
  about 30 s, because the local storage writes it without an fsync (`disk=cut | run C=20`).

Open item 227 has what is left.
