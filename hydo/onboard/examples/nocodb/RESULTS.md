# NocoDB under hydo: the spreadsheet database with PostgreSQL and Redis

NocoDB (github.com/nocodb/nocodb) puts a spreadsheet interface and a REST API on top of a SQL
database. Its server is a Node.js program. It keeps its metadata and the rows of its default data
source in PostgreSQL, its cache and job queue in Redis, and the files of attachment fields in its
data directory. A second container of the same image, the worker, runs the jobs. This example runs
NocoDB as its quickstart Compose file runs it, in one guest of hvx on the bare-metal machine, and
looks for bugs that nobody reported.

## The short answers

- **What was found?** FINDINGS
- **What held?** HELD
- **What did hydo lack?** LACKED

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
