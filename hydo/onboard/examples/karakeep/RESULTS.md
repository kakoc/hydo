# Karakeep under hydo: the bookmark manager with a search index

Karakeep (github.com/karakeep-app/karakeep, formerly Hoarder) keeps bookmarks, notes and saved
pages. It stores them in SQLite, runs background workers from a job queue in a second SQLite
file, and sends each bookmark to Meilisearch, which serves the full-text search. This example
runs Karakeep and Meilisearch as the project's Compose file deploys them, in one guest of the
Mac engine, and looks for bugs that nobody reported.

## The short answers

- **What was found?** Two candidates, not posted. A bookmark changed while its search indexing
  job runs keeps its old words in the search index for good, with no fault at all. A bookmark
  saved or changed while Meilisearch restarts never reaches the index (section "What was
  found").
- **What held?** Every acknowledged save, edit and delete, under kills, graceful stops, pauses,
  network faults, power cuts and clock steps: Karakeep keeps SQLite's default journal and full
  syncs (section "The explorations").
- **How far did `hydo onboard --auto` get?** Step 4 of 5, in three runs and 15 minutes. The
  first stopped at the import for lack of `.env`. The second stopped because the root did not
  fit in the guest's RAM. The third stopped because the image starts s6-overlay, which must be
  process 1 (section "How far `hydo onboard --auto` got").
- **What did hydo lack?** A client for the API, which needs a sign-up and an API key, and a way
  to start an s6-overlay image (section "What hydo lacked").

## The version

Karakeep 0.36.0, the newest release, from the image `ghcr.io/karakeep-app/karakeep:release`
(linux/arm64 `sha256:8bac73fe91e91eed31e3b4680882571f6c0a097294fe38446b1f69cee4708567`, whose
`SERVER_VERSION` is 0.36.0), with `getmeili/meilisearch:v1.55.0`. The source was read at the tag
`v0.36.0` (`99bd991`) and on `main` at `27bf814` (2026-12-14), and the queue library liteque
0.10.0 at `9376f07`.

## The promises

- A bookmark that the API acknowledged is there with its last acknowledged note, and an
  acknowledged delete stays.
- The search finds a bookmark by the words it has now, and not by words it no longer has.

## The workload

The test client `kkc` (`client/`, Go, standard library only) signs up a user as the web page
does (`/api/auth/sign-up/email`, with the server's origin) and gets an API key as the browser
extension does (`apiKeys.exchange`). Each command `parallel_driver_save` saves one text bookmark
with a note, edits the note once or twice, and in one command of four deletes the bookmark. Each
note holds a word made from the bookmark's key and version, which no other note shares.

The Compose file's `chrome` service is left out: text bookmarks are not crawled. The service
`web` runs the image's three s6-overlay services from a shell: the database migration, the
workers and the web server.

## The checks

- `writes` (a messages check with `acked_outcome` and `effects: at-most-one`): `kkc readback`
  lists the user's bookmarks and judges each write.
- `eventually_search`: within 300 s of the heal, a full-text search for the word of each
  bookmark's current note finds it, and a search for the word of an older note does not. On a
  failure the client prints the note that Meilisearch's document holds.
- `eventually_serves`: within 300 s of the heal, a new bookmark is saved and read back.

## Without faults

`disk=none | run` fails `eventually_search` (finding 1): 20 of 37 bookmarks are not found by
their current note (`fp=f1503abae78a4b38`, twice). With 5 s before each edit (`hydo build --set
edit_pause_ms=5000`) it passes: 46 commands, every bookmark found by its current note 20 s after
the heal (`fp=9c1fa68131197ec4`, twice). The explorations use that build.

## What was found

### 1. New: a change made while the bookmark's index job runs never reaches the search

Every change of a bookmark enqueues an index job with the idempotency key `index:<id>`
(`packages/shared-server/src/queues.ts:283-296`, the same on `main`). liteque drops an enqueue
whose key a job in the queue holds, and a job holds it while it runs, until it completes
(liteque `src/queue.ts:37-62` and `198-229`). The index job reads the bookmark first and then
waits for Meilisearch's batch (500 ms) and task. A change committed in that time enqueues nothing,
and the job writes what it read before. The search then shows the bookmark under its old words
until its next change.

| schedule | verdict | fingerprint |
|---|---|---|
| `disk=none \| run`, edits 200 to 999 ms after the save | VIOLATION `search`: 20 of 37 bookmarks keep their first note in Meilisearch | `f1503abae78a4b38` (twice) |
| the same with 5 s before each edit | OK | `9c1fa68131197ec4` (twice) |

The key came in September 2025 to skip a second job while one is pending. Edits, tags (also the
browser extension's tags right after a save), the crawler's result and the inference worker's
tags all reindex through it. The issues hold no report of it.
`regressions/edit-during-index-job-stays-out-of-search.schedule` replays it.

### 2. New: a bookmark saved or changed while Meilisearch restarts never reaches the search

The search queue gives an index job 5 retries and keeps no failed job
(`packages/shared-server/src/queues.ts:211-219`). liteque puts a failed run back with the time of
now, and the worker polls every second (liteque `src/runner.ts:130-156`;
`apps/workers/workers/searchWorker.ts:53-57`). While Meilisearch is down each run fails at once,
so a job is gone after about six seconds, and nothing enqueues the bookmark again. In the run with
a 10 s outage the worker's log holds 53 index jobs that failed six times, each within 4.4 s. The search
then misses the bookmarks saved during the outage and shows the ones edited during it under their
old words. These runs use the build with 5 s before each edit, which passes without faults:

| schedule | verdict | fingerprint |
|---|---|---|
| `disk=none \| run K=meilisearch@10+2` | VIOLATION `search`: 4 of 37 bookmarks not found by their current note, one of them without a document | `a66a784b9c012b9a` (twice) |
| `disk=none \| run K=meilisearch@10+20` | VIOLATION `search`: 25 of 37 | `a244fe5c041a8c07` |
| `disk=none \| run K=meilisearch@10+40`, past the end of the writes | VIOLATION `search`: 25 of 37 | `c7a2a80ff8deabad` |

`regressions/meilisearch-restart-drops-index-jobs.schedule` replays the first.

## The explorations

`hydo explore --seeds 1-20 --strategy process --no-shrink`, with the build that waits 5 s before
each edit, was stopped after 8 schedules (16 minutes; each failed run waits 300 s for its
`eventually` check). 7 failed `eventually_search`, and `writes` held in all 8, also after the 4
power cuts:

- Seeds 1, 2, 3, 5, 6 and 7 had a kill, a graceful stop, a pause or a network loss of
  Meilisearch, or a loss of its answers to Karakeep. Their bookmarks were missing from the index
  or held an older note (finding 2; in seed 1 and 3 also finding 1, because a long Meilisearch
  task holds the index job's key).
- Seed 4 had no fault of Meilisearch: a pause of Karakeep and a backward clock step of 30 days.
  Three bookmarks had no document. liteque dates each job by the wall clock (`availableAt`), so a
  job queued before a backward step waits for the step's length. With a realistic step of
  seconds this is a short delay; it is not a candidate.
- Seed 8 (a power cut and a pause of Karakeep) passed.

## How far `hydo onboard --auto` got

`hydo onboard --auto --compose docker/docker-compose.yml` ran in a copy of the tag `v0.36.0`:

| run | step | what happened | time |
|---|---|---|---|
| 1 | the import | `env file docker/.env does not exist`. | 1 s |
| 2, with the `.env` of the installation guide | 1, the client | `meilisearch`: its documents API. `web`: the route scan chose `POST /archive-page` (`apps/workers/workers/sandbox/server.ts:316`), a route of the crawler's internal sandbox server. `chrome`: no resource. | under 1 s |
| 2 | 2, the images | Three images fetched by digest. | 47 s |
| 2 | 3, the build | The build warned that the roots need `guest.ram_mib: 7168` or more, and kept 1024. | 198 s |
| 2 | 4, the run without faults | The engine could not load the root (`the kernel or the initramfs does not fit in guest RAM`); no verdict. | 92 s |
| 3, with `ram_mib: 7168` | 3 and 4 | `ERROR service start (web)`: `s6-overlay-suexec: fatal: can only run as pid 1`. | 205 s and 369 s |

The repository has an OpenAPI description, `packages/open-api/karakeep-openapi-spec.json`, which
`--auto` did not read.

## What hydo lacked

- `--auto` looks for an OpenAPI description only in files named `openapi.*` or `swagger.*`.
- The route scan cannot tell an app's internal helper server from its public API.
- `--auto` does not apply the build's own advice for `guest.ram_mib` on the Mac, and when the
  compressed root alone does not fit, the run gives no verdict and no diagnosis.
- An image whose entrypoint is s6-overlay's `/init` does not start; the example names the three
  s6 services in a shell command.
- `hydo-drive`'s plan cannot sign up a user and exchange the password for an API key.

## The API consistency check (Milestone 571, tentative number)

`consistency/hydo/` runs the same services with hydo-drive's consistency workload: three clients
at once create, update, read and delete text bookmarks, and the list is the search for `hydo`,
which Meilisearch answers. The check `api.r0` (`type: api-consistency`) judges what they saw. On
hvx two runs without faults gave `6ab9add6551fe879` with 96 reads judged. Seeds 1 to 20 found one
violation of `list-agrees`, shrunk to `K=web@3+2 T=16:-675` (`74a2805fa835a3b4` twice): a
bookmark made just before the kill was missing from the search for 120 s after the heal. With a
read-back of 900 s the search showed it 690 s after the heal, so its index job came late by the
clock's step back, and nothing was lost. Five runs after a power cut or on a lying disk ended in
an ERROR of the read-back: the plan's API key has a fixed name, which Karakeep refuses a second
time, so the recovery boot cannot sign in (open item 329).

At the fingerprint epoch 12 (Milestone 578, tentative number), with the re-pinned hydo-drive
(`f72e324a…`) and the programs of the epoch 12's pass over the published 0.16.0 Linux release,
two runs without faults on hvx gave `2e3cd6136366497c` with 96 reads judged. The minimal schedule
`K=web@3+2 T=16:-675` still fails `list-agrees`: the search misses the bookmark `r0-5o4`
(`ad470f495b40dac1`, twice). The seeds 1 to 20 were not run again.

## Summary

Karakeep 0.36.0 with Meilisearch 1.55.0 (Milestone 442, tentative number):
`hydo/onboard/examples/karakeep` (RESULTS.md). Karakeep and Meilisearch as the Compose file runs
them, without Chrome, on the Mac engine. A Go client signs up, gets an API key, and saves, edits
and deletes text bookmarks; the checks read every bookmark back and search each by a word of its
current note. Two candidates, not posted:

- New: a change made while the bookmark's index job runs never reaches the search, with no fault
  (`disk=none | run`; 5 s before each edit passes). The job's idempotency key drops the change's
  job.
- New: the index jobs of bookmarks saved or edited while Meilisearch restarts are deleted after
  six retries in about six seconds, and the search misses those bookmarks for good
  (`K=meilisearch@10+2`).

Every acknowledged write held, also after power cuts. Open item 244 has what `hydo onboard
--auto` lacked.
