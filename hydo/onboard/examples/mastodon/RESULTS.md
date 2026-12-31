# Mastodon under hydo: the social network server with Sidekiq, PostgreSQL and Redis

Mastodon (github.com/mastodon/mastodon) is the server of a social network. Its web service
(Ruby on Rails behind Puma) takes the API's writes: posts (statuses), favourites, deletes.
It answers after the write's row is in PostgreSQL, and leaves the rest to Sidekiq jobs that it
puts into Redis: the fan-out of a post into the home timelines of the followers, the
notifications, the removal of a deleted post, and the removal of a favourite that a user took
back. This example runs Mastodon as its `docker-compose.yml` runs it, in one guest of hvx on the
bare-metal machine, and looks for bugs that nobody reported.

## The short answers

- **What was found?** Two candidates, not posted.
  1. **New: a favourite given right after taking it back is undone by the background job.** An
     unfavourite answers at once and leaves the delete to a Sidekiq job. A favourite sent right
     after finds the old row and changes nothing, and the late job deletes it: the status is not
     favourited, although the last answer said it is
     (`regressions/favourite-undone-by-a-late-unfavourite-job.schedule`).
  2. **New: favourites that arrive at the same moment lose counts in `favourites_count`.** The
     count is read in Ruby and written back, so two favourites at once write the same number;
     the first favourites of a new status can also fail with `422 Duplicate record`
     (`regressions/favourite-counts-lost-by-concurrent-favourites.schedule`).
- **What held?** Every acknowledged status, reply and delete, under kills, graceful stops,
  pauses, network faults, power cuts and clock steps; no status of a request
  sent again with the same `Idempotency-Key` was found twice; every account's `statuses_count` and every
  status's `replies_count` matched the rows; and every home timeline got every live status
  in the runs without a loss that Mastodon's setup documents.
- **How far did `hydo onboard --auto` get?** To an exploration of Redis and PostgreSQL in 17
  minutes, after one fix by hand, but not to Mastodon's API: it had no resource for it, and
  reached neither finding (section "How far `hydo onboard --auto` got").
- **What did hydo lack?** A write-route scan of Ruby on Rails, a warning about a directory that
  the image's user writes at its start, and explorations that do not wait a check's whole
  deadline in every schedule of a known finding (section "What hydo lacked").

## The version

Mastodon 5.0.2, the newest release on 2026-12-15 (tag `v5.0.2`, 2026-12-14), from the images
`ghcr.io/mastodon/mastodon:v5.0.2` (amd64
`sha256:2c3f866f1828db407981cfd6ceaf56589511fb0b3f2f50d4830bf42ee1b5c978`) and
`ghcr.io/mastodon/mastodon-streaming:v5.0.2` (amd64
`sha256:49eb4addb4f97240ad95cce91173288db8eea4d4f923a14060d6140e6685d4b8`). The databases are
the Compose file's `postgres:14-alpine` (amd64
`sha256:33aaef7032af664d3570377b9f73877a55caca56661da7297516287f238b6354`) and `redis:7-alpine`
(amd64 `sha256:e4ee3e03ce8f75471f40937a7c6b2b0e500390b6812fcdf5cb32c01295ded446`). The code of
each finding is the same on the default branch `main` (`ae5e2df9`, 2026-12-14). The runs used
hydo built from the campaign's tree (0.11.0 and the milestones after it) on hvx.

## The promises

Unconfirmed by the owner; taken from Mastodon's documentation and API:

- A status that the API acknowledged stays, also after a crash, a power cut, or a restart of
  Redis or PostgreSQL. A deleted status stays deleted.
- The last acknowledged favourite or unfavourite of a user on a status stands.
- The counters match the rows: a status's `favourites_count` and `replies_count`, and an
  account's `statuses_count`.
- Every follower's home timeline gets every new status of the accounts it follows, through the
  Sidekiq jobs that the post enqueued.

## The project

`hydo/hydo.yaml` is written by hand from `docker-compose.yml` and `.env.production.sample` of
the tag `v5.0.2`. The changes are listed at the top of `hydo/hydo.yaml`:

- The Compose file's first start is `docker compose run --rm web bundle exec rails db:setup`
  by hand. Here the web service's script runs `rails db:prepare` and a seed script once, before
  Puma starts: five users `u1` to `u5`, each following the other four, with fixed access tokens.
  A marker on the volume `public/system` makes a later start run Puma at once, as in production.
- The seed script turns off the e-mail domain's DNS lookup for its own users: the guest has no
  DNS. Doorkeeper makes its own token at create, so the seed sets the fixed token after.
- `/opt/mastodon/tmp` is a tmpfs in web and sidekiq: Bootsnap's cache, Puma's pid file and
  Sidekiq's start marker are written there, and an image root is read-only.
- PostgreSQL gets `max_wal_size=256MB`, so that its write-ahead log fits its storage of 512 MiB.
- No Elasticsearch (commented out in the Compose file), no S3, no mail server.

The services keep the Compose file's defaults: Puma with 2 workers of 5 threads, Sidekiq with 5
threads, Redis with its default snapshots (RDB). The guest has 3,584 MiB.

## The workload

The test client `mdc` (`../client`, Go). It talks to the web service directly with the Host
header of `LOCAL_DOMAIN` and `X-Forwarded-Proto: https`, as the TLS proxy in front of Mastodon
does. `first_init` posts two statuses of `u1` (`h1`, `h2`) that half of the favourites aim at.
Each command acts as a user drawn from the seed. The commands:

- `parallel_driver_post` and `parallel_driver_reply`: a new public status, or a reply to a live
  one, through `POST /api/v1/statuses` with an `Idempotency-Key`, sent again with the same key
  while the answer is not certain, at most 3 times.
- `parallel_driver_fav`, `parallel_driver_unfav` and `parallel_driver_refav`: a favourite, an
  unfavourite, or an unfavourite and at once a favourite again (a user who changes their mind).
- `parallel_driver_delete`: `DELETE /api/v1/statuses/<id>` by its author.
- `parallel_driver_burst`: a new status, which the five users then favourite at the same moment.

A 2xx acknowledges, a 4xx fails, and every other answer, a timeout and no answer leave the
outcome unknown.

## The checks

- `writes` (a messages check with `acked_outcome`): `mdc readback` lists every account's
  statuses, finds each status by the marker in its text, and reads each favourite as its user.
  Every acknowledged post must be there once, every acknowledged delete gone, and every
  favourite as its last acknowledged write left it.
- `eventually_counters`: within 240 s of the heal, every live status's `replies_count` equals
  its live replies, and every account's `statuses_count` its live statuses. A delete is a row
  that `RemovalWorker` removes later, so the check is polled until the counts settle.
- `final_favourite_counts`: every live status's `favourites_count` equals the accounts that
  `favourited_by` lists. A lost increment never heals, so the check runs once, at the end.
- `eventually_home`: within 240 s of the heal, every user's home timeline holds every live
  status. It leaves out the runs whose faults lose Sidekiq's jobs by design, which it reads from
  `$HYDO_FAULTS` (`guest.faults_file: true`): a power cut, or a kill or a power loss of Redis
  (the Compose file's Redis keeps only its default snapshots), and a kill or a power loss of
  Sidekiq (the open-source Sidekiq takes a job off the queue when it starts it).
- `eventually_serves`: within 300 s of the heal Mastodon takes a new status and shows it.

## Without faults, and the regressions

Before the command `burst` existed, `disk=none | run` passed with `fp=3efa636fd97ba281`, twice:
93 acknowledged writes, each as acknowledged, every counter equal to its rows, every home
timeline whole. On the final folder the run without faults fails finding 2
(`fp=c22ca087f64af0cd`: 6 statuses with a `favourites_count` below their favourites), because its
composition has bursts; a composition of single favourites passes every check
(`fp=961989a3cd1cd812`, below).

| regression | finding | verdict | fingerprint |
|---|---|---|---|
| `favourite-undone-by-a-late-unfavourite-job.schedule` | 1 | VIOLATION `writes.acked-outcome` | `492a8056660b5d61`, twice |
| `favourite-counts-lost-by-concurrent-favourites.schedule` | 2 | VIOLATION `[favourite_counts]` | `48f43a233935775b`, twice |

## What was found

### 1. New: a favourite given right after taking it back is undone by the background job

The command `parallel_driver_refav` takes a favourite back (`POST
/api/v1/statuses/:id/unfavourite`, 200 with `favourited: false`) and gives it again at once
(`POST .../favourite`, 200 with `favourited: true`). After the heal the status reads
`favourited: false` for that user.

| schedule | verdict | fingerprint |
|---|---|---|
| `disk=none dseed=0 \| run K=sidekiq@6+3:term P=sidekiq@27+3 W=5764a73c,p3,q2,r1000` (exploration seed 2, before the command `burst` existed) | VIOLATION: `f.f18.u1.4.1 was acknowledged ... but its effect is not there` | `f70005028af35d74`, twice |
| `disk=none \| run P=sidekiq@27+3 W=5764a73c,p3,q2,r1000`: only a pause of Sidekiq of 3 s | the same VIOLATION | `fe809630456a8c11` |
| `disk=none \| run W=5764a73c,p3,q2,r1000` (contrast, no pause) | OK | `87e9846d5a534262` |
| `disk=none \| run P=sidekiq@27+3 W=5764a73c,p3,q2,r1000,oparallel_driver_burst` on the final folder (the regression): `refav` of u3 on h2 | VIOLATION: `f.fh2.u3.5.1 ...` | `492a8056660b5d61`, twice |
| `disk=none \| run W=5764a73c,p3,q2,r1000,oparallel_driver_burst`: no fault | the same VIOLATION | `f6ef5473afb9686f`, twice |
| `disk=none \| run W=5764a73c,p1,q2,r1000,oparallel_driver_burst`: no fault, one command at a time | the same VIOLATION | `d573b1c885ce0fd7` |

`Api::V1::Statuses::FavouritesController#destroy` does not delete the favourite: it enqueues
`UnfavouriteWorker.perform_async(current_account.id, @status.id)` and answers with
`favourited: false` (`app/controllers/api/v1/statuses/favourites_controller.rb:13-30`, the job at
`:19`). On the final folder the race needs no fault: the favourite, sent right after the
unfavourite's answer, reaches the web service before an idle Sidekiq has run the job. `#create` calls `FavouriteService#call`, which finds the favourite that still exists
and returns it (`app/services/favourite_service.rb:14-16`). The job then runs
`UnfavouriteService#call`, which finds the favourite by account and status and destroys it
(`app/workers/unfavourite_worker.rb:6-8`, `app/services/unfavourite_service.rb:6-8`). The job runs
late whenever Sidekiq has a queue, restarts or is stopped for a deploy.

### 2. New: favourites that arrive at the same moment lose counts in `favourites_count`

The command `parallel_driver_burst` posts a status and has the five users favourite it at the
same moment, as a popular post gets favourites. `final_favourite_counts` compares each live
status's `favourites_count` with `favourited_by`.

| schedule | verdict | fingerprint |
|---|---|---|
| `disk=none \| run W=5764a73c,p3,q2,r1000,o<all-but-burst>`: 6 bursts, no fault | VIOLATION `[favourite_counts]`: `favourites_count 4, 5 accounts favourite it` and `favourites_count 2, 3 accounts favourite it` | `48f43a233935775b`, twice (`ecfc937199858908`, twice, before the seed's sign-in) |
| `disk=none \| run W=5764a73c,p1,q1,r1000,o<all-but-fav>` (contrast: 7 favourites, one at a time) | every count equal to its favourites; every check held | `961989a3cd1cd812` |

Every schedule of the exploration that had bursts lost counts too. `Favourite` increments the
count after its insert (`app/models/favourite.rb:31, 37-39`), and `Status#increment_count!`
reads the count in Ruby and writes the sum through `status_stat.update`
(`app/models/status.rb:324-332, 419-423`). Two favourites in two Puma threads read the same count.
The same runs show a second effect: 4 to 7 of the 30 favourites of the bursts failed with `422
{"error":"Duplicate record"}`, because `Status#status_stat` builds the missing row
(`app/models/status.rb:396-398`) in two requests at once, and the unique index refuses one. The
account's counters do not have the race: they increment in SQL
(`app/models/concerns/account/counters.rb:44-63`), and `statuses_count` held in every run.

### Losses that Mastodon's setup documents

- A power cut, or a kill or a power loss of Redis, loses the Sidekiq jobs and the home-feed
  entries written since Redis's last snapshot: the Compose file's Redis keeps its default RDB
  snapshots. Home timelines then miss statuses for good, and a deleted status's
  `statuses_count` is not decremented, because its `RemovalWorker` job is lost.
- A kill of Sidekiq loses the jobs it was running: the open-source Sidekiq takes a job off the
  queue when it starts it.
- Mastodon fans a post out only to the followers that signed in within the last 7 days, so a
  clock step forward of 7 days or more leaves the home timelines without the new posts.

`eventually_home` leaves such runs out. The first exploration counted them: seeds 1, 3 and 4 of
round 1 failed `home` after a power cut, a kill of Redis and a kill of Sidekiq.

## The duplicate searches

`gh search issues` and `gh search prs` in mastodon/mastodon on 2026-12-15:

- Finding 1: "unfavourite", "unfavorite", "UnfavouriteWorker", "unfavourite worker",
  "unfavourite async", "favourite removed", "favorite removed", "favourite lost", "favourite
  again", "favorite reverts", "favourite disappears", "unlike like", and the recent pull requests
  about favourites. #37999 (open: favourite and unfavourite of a reblog give other counts), #3166
  (closed: the counts in the answer of unfavourite) and #24365 and #4204 (merged: the answer of
  unfavourite) are other problems.
- Finding 2: "favourites_count", "favourite count", "favourites count wrong", "status_stat",
  "status_stats", "counter race condition", "counter cache race", "race condition count",
  "Duplicate record", "RecordNotUnique status_stats", "atomic counter", "counters upsert". #3166,
  #6113 (closed: the web interface showed old numbers), #22199 (counts of remote posts) and #33277
  (open pull request: a replies count of visible replies) are other problems. `tootctl cache
  recount statuses` exists to repair the counts.

## The explorations

On hvx, `--strategy process --no-shrink --workers 2`:

| round | seeds | failures | judged |
|---|---|---|---|
| 1 (before `burst`, the home check without exemptions) | 1-4 of 20, stopped | 4 | seed 2 finding 1 (`f.f18.u1.4.1`); seeds 1, 3 and 4 `home` after a power cut, a kill of Redis and a kill of Sidekiq (documented, above) |
| 2 (with `burst`) | 1-4 of 20, stopped | 4 | every schedule finding 2, 1 to 10 statuses; seed 1 also `statuses_count 10, 9 live statuses` after a power cut (a lost `RemovalWorker` job) |
| 3 (the final folder) | 1-20 | 20, each reproduced with its fingerprint | 13 finding 2 first (1 to 7 statuses); finding 1 also in seeds 2, 13 and 19, without a documented loss; 7 `counters` first: six of them after a power cut or a kill of Redis or Sidekiq (a lost `RemovalWorker` job, documented), and seed 18, below |

Rounds 1 and 2 were stopped early: every failing schedule waited the whole 240 s or 360 s of an
`eventually_` check and was then run again, about 3 minutes each. Round 3 ran on the final
folder, with `final_favourite_counts` (no wait) and the exemptions of `eventually_home`, and took
54 minutes for 20 schedules. Its other lost writes were unfavourites whose job a kill of Sidekiq
or a power cut lost (seeds 4, 8, 15 and 20): the API answers `favourited: false` before anything
durable happened.

Seed 18, `disk=none dseed=0 | run K=streaming@32+8:term P=redis@21+5 T=8:-2592000
W=06dd08ca,p2,q3,r1000`, is held back. A delete sent while Redis was paused timed out (unknown
outcome); the status is gone from the API, but `statuses_count` and its parent's
`replies_count` still count it. `#destroy` marks the status deleted first
(`app/controllers/api/v1/statuses_controller.rb:84`) and enqueues `RemovalWorker` after it
(`:88`), outside a transaction, so a Redis that does not answer leaves a status that is hidden
and not removed: its counts, and the `Delete` that `RemovalWorker` sends to other servers, wait.
Mastodon expects this: `Scheduler::UserCleanupScheduler` sends `RemovalWorker` for every status
deleted more than 30 days ago (`app/workers/scheduler/user_cleanup_scheduler.rb:29-35`). Not
replayed.

## How far `hydo onboard --auto` got

From a folder with only `docker-compose.yml` and a `.env.production` (with the first start's
`rails db:prepare` in the web service's command, as the Compose file's setup step runs it by
hand):

- The plan has no resource for Mastodon itself: `hydo rules scan --kind writes` reads no Ruby on
  Rails routes, the folder has no OpenAPI description, and Mastodon is not a web app that the
  plan writer knows. It drives Redis (`SET` with `SAVE`, `ack save`) and PostgreSQL
  (`hydo-sql`'s `set` and `bank` in the database `postgres`).
- The first try stopped after 15.5 minutes in the run without faults: Sidekiq writes a marker
  into `/opt/mastodon/tmp` at its start, and the image root is read-only (`Errno::EROFS`).
  `hydo build --check` had warned about `/usr/local/bundle` only.
- With a tmpfs at `/opt/mastodon/tmp` added by hand, `--auto` went on: the image in 222 s, the run
  without faults passed in 129 s, and 20 schedules in 643 s, 17 minutes in all. One schedule
  failed: after a clock step back of 30 days and a power cut, the web service's `rails
  db:prepare` refused the migrations (`ActiveRecord::InvalidMigrationTimestampError`: a
  migration's timestamp is after the clock), an effect of the folder's own start command, not a
  Mastodon bug. Every run also reported PostgreSQL's start-up and shutdown lines as error lines.
- It reached neither finding: both need the Mastodon API and a user's token.
- Since Milestone 432 (tentative number) `--auto` drives Mastodon's API from the same folder: a
  first command makes a user with a fixed token through `rails runner`, `--auto` mounts a tmpfs
  on `/opt/mastodon/tmp` by itself, and the items are replies to one thread. The run without
  faults passed 812 s after the start. 11 of 20 schedules failed, 102 minutes after the start.
  One failure is a thread whose `replies_count` was 18 with 22 replies after a power cut (seed
  12), the counter code of finding 2. The favourite findings were not reached, because the plan
  has no favourites and one user. The other failures were the web service's slow answers after
  the heal, and the streaming service's restart after a power cut (open item 234).

## What hydo lacked

- **A write-route scan of Ruby on Rails.** `hydo rules scan --kind writes` reads the routers of
  Rust, Go, JavaScript, Python and Java, not `config/routes.rb`. So `--auto` gave Mastodon no
  resource. Mastodon's API also needs an OAuth token, which only the OAuth flow or a Rails
  console makes; the example's seed script makes fixed tokens.
- **A warning about a directory that the image's user writes.** `hydo build --check` warns
  about a directory that the image's build made writable for every user (`/usr/local/bundle`),
  not about `/opt/mastodon/tmp`, which the user `mastodon` owns and where Sidekiq writes at its
  start.
- **Explorations past a known finding.** A schedule whose `eventually_` check fails waits the
  whole deadline and is run again. With a finding in every schedule, 20 schedules of Mastodon
  took about an hour. `--known-findings` skips the second run, not the wait; a `final_` check of
  its own for the finding avoided it.
- **A `tmpfs` at `/tmp`** is refused with a message that lists `/tmp` among the paths that are
  not allowed, without saying what to use instead.

## The API consistency check (Milestone 571, tentative number)

`consistency/hydo/` runs the same services with hydo-drive's consistency workload instead of the
client's workload: the user u1 posts, edits, reads and deletes statuses from three clients at
once, and the check `api.r0` (`type: api-consistency`) judges what they saw. The plan has no list,
because a status's text is HTML. On hvx two runs without faults gave `a912243e6063260d` with 112
reads judged, and seeds 1 to 20 found no stale read, no read that went back in time, and no
deleted status that came back. `docs/design/api-consistency.md` has the numbers.

At the fingerprint epoch 12 (Milestone 578, tentative number), with the re-pinned hydo-drive
(`f72e324a…`) and the programs of the epoch 12's pass over the published 0.16.0 Linux release, two
runs without faults on hvx gave `4d2a45b8746aba82` with 112 reads judged. The seeds 1 to 20 were not
run again.

## Summary (moved from AGENTS.md)

**Mastodon 5.0.2 with Sidekiq, PostgreSQL 14 and Redis 7 (M430, tentative number).** Mastodon's
web, streaming and Sidekiq services run with PostgreSQL 14 and Redis 7 from the official images in
one hvx guest of 3,584 MiB, in `hydo/onboard/examples/mastodon` (RESULTS.md), in the shape of
`docker-compose.yml`. A Go client posts, replies, favourites, takes favourites back, deletes, and
has five users favourite a new status at once; the checks read every write back, compare the
counters with the rows, and read every home timeline. Two candidates, not posted:

- New: a favourite given right after taking it back is undone by the late `UnfavouriteWorker`
  job, without any fault, and more often with a Sidekiq queue (`disk=none | run P=sidekiq@27+3 ...`).
- New: favourites at the same moment lose counts in `favourites_count`, a read-modify-write in
  Ruby, without any fault.

Open item 232 has what is left.
