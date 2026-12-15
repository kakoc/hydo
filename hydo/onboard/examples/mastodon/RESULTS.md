# Mastodon under hydo: the social network server with Sidekiq, PostgreSQL and Redis

Mastodon (github.com/mastodon/mastodon) is the server of a social network. Its web service
(Ruby on Rails behind Puma) takes the API's writes: posts (statuses), favourites, deletes.
It answers after the write's row is in PostgreSQL, and leaves the rest to Sidekiq jobs that it
puts into Redis: the fan-out of a post into the home timelines of the followers, the
notifications, the removal of a deleted post, and the removal of a favourite that a user took
back. This example runs Mastodon as its `docker-compose.yml` runs it, in one guest of hvx on the
bare-metal machine, and looks for bugs that nobody reported.

## The short answers

- **What was found?** RESULTS_FINDINGS
- **What held?** RESULTS_HELD
- **How far did `hydo onboard --auto` get?** RESULTS_AUTO
- **What did hydo lack?** RESULTS_LACKED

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

A 2xx acknowledges, a 4xx fails, and every other answer, a timeout and no answer leave the
outcome unknown.

## The checks

- `writes` (a messages check with `acked_outcome`): `mdc readback` lists every account's
  statuses, finds each status by the marker in its text, and reads each favourite as its user.
  Every acknowledged post must be there once, every acknowledged delete gone, and every
  favourite as its last acknowledged write left it.
- `eventually_counters`: within 240 s of the heal, every live status's `favourites_count` equals
  the accounts that `favourited_by` lists, its `replies_count` its live replies, and every
  account's `statuses_count` its live statuses.
- `eventually_home`: within 240 s of the heal, every user's home timeline holds every live
  status. It leaves out the runs whose faults lose Sidekiq's jobs by design, which it reads from
  `$HYDO_FAULTS` (`guest.faults_file: true`): a power cut, or a kill or a power loss of Redis
  (the Compose file's Redis keeps only its default snapshots), and a kill or a power loss of
  Sidekiq (the open-source Sidekiq takes a job off the queue when it starts it).
- `eventually_serves`: within 300 s of the heal Mastodon takes a new status and shows it.

RESULTS_REST
