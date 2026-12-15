# Strapi under hydo: the headless content management system with PostgreSQL

Strapi (github.com/strapi/strapi) is a headless content management system in Node.js. Its
REST API creates, updates, publishes and deletes the entries of the content types that a
project defines, and its upload plugin keeps media files. Since version 5 every entry is a
document with a draft version and a published version. This example runs a Strapi app built
as Strapi's deployment guide builds it, with PostgreSQL, in one guest of hvx on the bare-metal
machine, and looks for bugs that nobody reported.

## The short answers

- **What was found?** Two candidates, not posted.
  1. **New: an upload that the API acknowledged is an empty file after a power cut.** The local
     upload provider writes the file without an `fsync`, and the file's row in PostgreSQL is
     synced, so after the cut the media library lists a file of 0 bytes
     (`regressions/upload-empty-after-a-power-cut.schedule`).
  2. **Held back: a create that a client sends again makes two entries with the same
     `unique: true` value.** The check of uniqueness reads before it inserts, without a lock or
     an index, so a slow first request and its retry both commit. Afterwards every update and
     publish of the entry is refused as not unique. The same class is reported for users in
     strapi/strapi#25299 (`regressions/unique-code-duplicated-by-a-retry.schedule`).
- **What held?** Every acknowledged draft change, update, publish, unpublish and delete,
  under kills, graceful stops, pauses, network faults, power cuts and clock steps of up to a
  year. Every document kept one draft and at most one published version, also when several
  commands updated and published the same two articles at once (`fp=33bddbf981f2b5ed` and
  `fp=69aafb2fabe5fb57`, 30 and 23 commands, at most 4 at once).
- **How far did `hydo onboard --auto` get?** Not past the images without Docker. With the
  image placed by hand, to an exploration of PostgreSQL in 10 minutes, but not to Strapi's API:
  it had no resource for it, and reached neither finding (section "How far `hydo onboard
  --auto` got").
- **What did hydo lack?** A writable root for an image with about 96,000 files, the build of an
  image without Docker, and a write-route scan of routes that a framework makes at run time
  (section "What hydo lacked").

## The version

Strapi 5.66.0, the newest release on 2026-12-15 (tag `v5.66.0`, 2026-12-09). Strapi publishes no
image, so `../build.sh` makes the app as the deployment guide says: `npx create-strapi@5.66.0`
with JavaScript and PostgreSQL, the content type of `../app`, `npm run build`, and the app added
as one layer to `node:22-bookworm-slim` (amd64
`sha256:7d44e1134e45410e9d513b5b0ca605e0d5b2140eee40fcf77e85f3dded87e4ce`, node 22.24.0) by
`../mkimage.py`. The image's config is `sha256:00df5062135a67643f5bf385d21e5a6c8f1a675b7c8627c0d55662a2f30ca5d9`.
The app's npm packages are not pinned by digest, so a rebuild later can give other bytes. The
database is `postgres:16-alpine` (amd64
`sha256:5d522d0586817f1c679d9ae2c1952fc2989fefe65d48738982b48501c558f6ee`). The code of each
finding is the same on the default branch `develop` (`384e5157`, 2026-12-14). The runs used hydo
built from the campaign's tree (0.11.0 and the milestones after it) on hvx.

## The promises

Unconfirmed by the owner; taken from Strapi's documentation and API:

- An entry that the REST API created, updated, published or unpublished, and acknowledged with
  a 2xx answer, stays as acknowledged, also after a crash or a power cut.
- A document has one draft version and at most one published version (per locale).
- An attribute with `unique: true` has no two entries with the same value.
- A file that the upload API acknowledged keeps its bytes.

## The project

`hydo/hydo.yaml` is written by hand. There is no Compose file in the app that `create-strapi`
makes; the deployment guide's `docker-compose.yml` has one Strapi container and one database,
and the folder has the same two services:

- `strapi` runs the image of `../build.sh` with the guide's command `npm run start`, as the user
  `node`, with the secrets of the app's `.env` as its environment. The uploads of the local
  provider (`public/uploads`) are a directory of the data disk, as the guide's volume is.
- `db` is PostgreSQL 16 with its data on a storage directory of 256 MiB and
  `max_wal_size=128MB`, so that its write-ahead log fits there.

The guest has 2,560 MiB.

## The workload

The test client `stc` (`../client`, Go). `first_init` registers the first admin, makes a
full-access API token, and creates the articles `h1` and `h2`. The content type `article` has
draft and publish, a `title`, a `code` with `unique: true`, a `body` and a `cover` (media). The
commands:

- `parallel_driver_create`: a new article, published (`POST /api/articles?status=published`),
  sent again with the same code while the answer is not certain, at most 3 times.
- `parallel_driver_draft` and `parallel_driver_update`: a new title in the draft only
  (`?status=draft`), or a new title published (`?status=published`).
- `parallel_driver_publish` and `parallel_driver_unpublish`: the admin panel's buttons, through
  the content manager's `actions/publish` and `actions/unpublish`.
- `parallel_driver_delete`: `DELETE /api/articles/<documentId>`.
- `parallel_driver_upload`: a file of 1 to 64 KiB through `POST /api/upload`.
- `parallel_driver_hot` and `parallel_driver_hotpub`: a new published title, or a publish, of
  `h1` or `h2`, from several commands at once.

A 2xx acknowledges, a 4xx fails, and every other answer, a timeout and no answer leave the
outcome unknown.

## The checks

- `writes` (a messages check with `acked_outcome`): `stc readback` lists every draft and every
  published version, finds each article by its code, and reads each upload's file back through
  `/uploads/...`. Every acknowledged write must end as acknowledged: the draft's and the
  published version's titles, a deleted article gone, an upload with its bytes.
- `final_versions`: every document has one draft and at most one published version, every
  published document has a draft, and no two documents share a code.
- `eventually_serves`: within 300 s of the heal Strapi takes a new article and shows it.

## Without faults, and the regressions

`disk=none | run` passed with `fp=fcd6d06dcf003e8d`, twice: 48 acknowledged writes, each as
acknowledged.

| regression | finding | verdict | fingerprint |
|---|---|---|---|
| `upload-empty-after-a-power-cut.schedule` (`disk=cut \| run C=20`) | 1 | VIOLATION `writes.acked-outcome` | `d943dd33010dfe47`, twice |
| `unique-code-duplicated-by-a-retry.schedule` (`disk=none \| run O=db-strapi@0-5:resp:loss,74% W=740c6cfa,p1,q3,r1000`) | 2 | VIOLATION `[versions]` | `faf6448b6ab757b5` |

## What was found

### 1. New: an upload that the API acknowledged is an empty file after a power cut

`disk=cut | run C=20`, a power cut of the machine before round 20 and nothing else, failed
`writes.acked-outcome` with `fp=d943dd33010dfe47` twice: each of the 5 uploads acknowledged
before the cut (at 51 s to 60 s of guest time, the cut at about 63 s) reads back through
`/uploads/...` as 0 bytes. The contrast `disk=none | run K=strapi@20+1`, Strapi killed at the same
moment, passed (`fp=e5cf10b988738e55`): the kernel keeps the page cache across a kill. Every
power cut of the two explorations lost uploads, also uploads acknowledged 34 s before the cut.

The local provider writes the file with `pipeline(stream, fs.createWriteStream(...))` and
resolves when the stream ends, without an `fsync` of the file or its folder
(`packages/providers/upload-local/src/index.ts:86-107`; `upload` at `:108-124` writes with
`fs.writeFile`). `uploadFileAndPersist` then inserts the file's row
(`packages/core/upload/server/src/services/upload.ts:490-508`, the insert at `:709`), which
PostgreSQL syncs at the commit, and the API answers. So the row survives the cut and the bytes
do not.

### 2. Held back: a retried create makes two entries with the same `unique: true` value

In `W=740c6cfa,p1,q3,r1000` command 5 creates the article a5 while PostgreSQL's answers to
Strapi are lost for 5 s. The first request times out after 30 s and the client sends it again;
the retry answers 201, and the first request commits too. The final check finds
`code a5-0: 2 documents (draft)`:

| schedule | verdict | fingerprint |
|---|---|---|
| `disk=none dseed=0 \| run P=db@28+2 T=17:-2592000 O=db-strapi@0-5:resp:loss,74% W=740c6cfa,p1,q3,r1000` (exploration seed 7) | VIOLATION `[versions]` | `ebe7cc2689876343`, twice |
| `disk=none \| run O=db-strapi@0-5:resp:loss,74% W=740c6cfa,p1,q3,r1000` | VIOLATION `[versions]` | `faf6448b6ab757b5` |
| `disk=none \| run W=740c6cfa,p1,q3,r1000` (contrast, no fault) | OK | `271a2bc27db773af` |

The explorations found it in seven schedules, most of them with a pause of Strapi of 7 s to 34 s
(seeds 3, 5, 17, 27 and 34, up to three documents for one code), the others with a lossy network
between Strapi and PostgreSQL (seeds 7 and 26). In seed 26 every later update and publish of the
client's document was refused with `400 ValidationError "This attribute must be unique"`,
because the other document holds the same code.

The `unique` test is a `findOne` of another published row with the same value, run before the
insert, and drafts are not checked at all
(`packages/core/core/src/services/entity-validator/validators.ts:423-480`). With draft and
publish the draft and the published row of one document share the value, so the column has no
unique index. `create` inserts the draft and publishes it in one transaction
(`packages/core/core/src/services/document-service/repository.ts:436-460`, wrapped at `:960`);
under READ COMMITTED a second create whose check runs before the first commits sees nothing.
It is held back because the same class is reported for the users of the users-permissions
plugin (#25299, open) and the design rules out an index.

## The duplicate searches

`gh search issues` and `gh search prs` in strapi/strapi on 2026-12-15:

- Finding 1: "fsync", "0 bytes", "zero bytes", "empty file", "empty file upload", "corrupted
  upload", "upload-local", "power outage", "crash upload". Nothing reports upload content lost
  by a crash or a power loss. #19735 (an empty upload from a wrong request body, 4.20.4) and
  #17779 (export and a symlinked uploads folder) are other problems.
- Finding 2: "unique", "unique field duplicate", "unique validation race condition", "unique
  constraint not enforced database", "race condition", "duplicated entries", "duplicate
  published", "concurrent requests". #25299 (open) reports the same race for `up_users`'
  e-mail; #20600 (closed by inactivity) is about the order of the admin panel's checks.

## The explorations

On hvx, `--strategy process --no-shrink --workers 2`:

| seeds | failures | judged |
|---|---|---|
| 1-20 | 7, each reproduced with its fingerprint | 3 finding 1 (seeds 6, 12 and 20: power cuts), 4 finding 2 (seeds 3, 5, 7 and 17: pauses of Strapi of 7 s to 34 s, or a loss of PostgreSQL's answers; up to three documents for one code) |
| 21-60 | 11, each reproduced | 9 finding 1 (every schedule with a power cut), 3 finding 2 (seeds 26, 27 and 34; seed 26 has both) |

The other 42 schedules held every check: kills, graceful stops and pauses of both services,
network loss, delay and one-way loss on every link, power cuts (apart from the uploads), and
clock steps from 30 s back to a year forward. The 60 schedules took 13 minutes.

Two directed runs wrote only `h1` and `h2`, with new published titles and publishes from up to 4
commands at once in rounds of 250 ms: `disk=none | run W=00000001,p4,q4,r250,o<every command but
hot and hotpub>` (`fp=33bddbf981f2b5ed`, 30 commands) and the same with `W=00000002`
(`fp=69aafb2fabe5fb57`, 23 commands). Both held: one draft and one published version of each.

## How far `hydo onboard --auto` got

From a folder with the deployment guide's `docker-compose.yml` (with `build: .`), its
`Dockerfile` and the app's source:

- The import and the plan took 6 s. The plan has no resource for Strapi: its routes come from
  `createCoreRouter` at run time, so `hydo rules scan --kind writes` finds none, and there is no
  OpenAPI description. It drives PostgreSQL (`hydo-sql`'s `set` and `bank` in the database
  `strapi`). The import also warned that the bind mount `./public/uploads` is copied into the
  read-only root, where the uploads would fail.
- It stopped at the images: Strapi's image is built locally, and the machine has no Docker.
- With the image of `../build.sh` placed under the name that the import chose, `--auto` went on:
  the image in 149 s, the run without faults passed in 79 s, and 20 schedules in 10 minutes from
  the start. 4 schedules stopped with an error of the generated check `sql_set` ("cannot read
  the set: pq: the database system is starting up"), which ran while PostgreSQL recovered from a
  kill near the end of the run. Every run reported 42 kinds of error line, most of them
  PostgreSQL's `relation ... does not exist` from Strapi's start.
- It reached neither finding: both need Strapi's API and an API token.
- Since Milestone 432 (tentative number) `--auto` reads Strapi's content types from the
  repository and writes through the administrator's content manager and upload route, and the
  uploads folder becomes a volume. With the image placed by hand as before, the run without
  faults passed 293 s after the start, and 7 of 20 schedules failed 10 minutes after the start.
  All 7 are finding 1: acknowledged uploads that are not there after a power cut (seed 5,
  `disk=cut dseed=0 | run C=20 P=strapidb@6+1 T=18:-2592000 W=3cc7df19,p1,q1,r300`,
  `fp=e3f0b08e52203869`). Finding 2 was not reached: the plan sends no create again.

## What hydo lacked

- **A writable root for an image with many files.** `writable: true` on the Strapi image (about
  96,000 files in `node_modules`) failed the build in `mke2fs` with "Could not allocate inode":
  the writable layer's file system is sized by bytes. `hydo build --check` said nothing. The
  example uses a tmpfs for npm's home instead.
- **An image without Docker.** Strapi publishes no image; the deployment guide builds one with a
  Dockerfile. Without Docker, `hydo compose` and `hydo onboard --auto` stop at the images, so
  `../mkimage.py` adds the app to `node:22-bookworm-slim` as one layer.
- **Routes made at run time.** Strapi's REST routes come from `createCoreRouter` when Strapi
  starts, so `hydo rules scan --kind writes` finds none, and `--auto` gives Strapi no resource.
- **A `tmpfs` at `/tmp`** is refused with a message that lists `/tmp` among the paths that are
  not allowed, without saying what to use instead.

## Summary (moved from AGENTS.md)

**Strapi 5.66.0 with PostgreSQL 16 (M430, tentative number).** A Strapi app built as the
deployment guide's Dockerfile builds it runs with PostgreSQL 16 in one hvx guest of 2,560 MiB, in
`hydo/onboard/examples/strapi` (RESULTS.md). A Go client creates, edits, publishes, unpublishes
and deletes articles with a `unique` code, and uploads files; the checks read every write and
every file back and count the drafts and published versions. Two candidates, not posted:

- New: an acknowledged upload is an empty file after a power cut, because the local provider
  writes it without an `fsync` (`disk=cut | run C=20`).
- Held back: a retried create makes two entries with the same `unique: true` value, and the
  entry can then not be updated or published (the class of strapi/strapi#25299).

Open item 232 has what is left.
