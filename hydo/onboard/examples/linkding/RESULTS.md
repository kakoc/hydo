# Linkding under hydo: the bookmark manager with SQLite

Linkding (github.com/sissbruecker/linkding) keeps bookmarks and their tags, with a web page, a
REST API and a browser extension. It is a Django app that stores its data in SQLite in WAL mode
and runs background tasks (favicons, previews, snapshots) beside its web server. This example
runs Linkding as its Compose file deploys it, in one guest of the Mac engine, and looks for bugs
that nobody reported.

## The short answers

- **What was found?** One candidate, not posted: two saves of the same new URL at the same moment
  make two bookmarks, although the API says that a save of a known URL updates it (section "What
  was found").
- **What held?** Every acknowledged save, edit and delete, and every bookmark's tags, under kills,
  graceful stops, pauses, network faults, power cuts and clock steps (section "The
  explorations").
- **How far did `hydo onboard --auto` get?** Step 4 of 5, in three runs and under 4 minutes. The first
  stopped at the import for lack of `.env`. The second stopped because the root did not fit in
  the guest's RAM. In the third, its plan wrote to a Django route whose path still held its
  converter, `<int:bookmark_id>` (section "How far `hydo onboard --auto` got").
- **What did hydo lack?** Django's path converters and REST framework routers, a first user, and
  an API token that only the settings page makes (section "What hydo lacked").

## The version

Linkding 1.47.0, the newest release, from the image `sissbruecker/linkding:latest` (linux/arm64
`sha256:36318731b9be48b516c0d27cbebd0d98588e4d4a849cbf5cc7cbdcb9a41ea02e`, whose
`/etc/linkding/version.txt` says 1.47.0). The source was read at the tag `v1.47.0` (`24b5ad6`)
and on `master` at `33a9c58` (2026-12-06). Linkding switches SQLite to WAL mode at each start
(`bootstrap.sh`, `enable_wal`) and sets no `synchronous`, so SQLite's default applies; 7 power
cuts lost no acknowledged write.

## The promises

- A bookmark that the API acknowledged is there with its last acknowledged notes, and an
  acknowledged delete stays.
- A save of a URL that is already bookmarked updates that bookmark (the API documentation,
  `POST /api/bookmarks/`).
- Each tag name is one tag; Linkding looks tags up without case.

## The workload

The test client `ldc` (`client/`, Go, standard library only) makes an API token for the superuser
`hydo` with Django's shell in the service (`hydo-oci linkding python manage.py shell`), as the
settings page makes one. The example sets `LD_SUPERUSER_NAME` and `LD_SUPERUSER_PASSWORD`, the
installation guide's option for a first user.

- `parallel_driver_save`: one bookmark with one of three tags that all commands share and a tag
  of its own; a save, one or two edits of its notes, and in one command of four a delete.
- `parallel_driver_same`: a save of one of three pages that other commands save too.
- `parallel_driver_pair`: two saves at the same moment that share a new tag, and two saves at the
  same moment of one new page, as two devices, or a client that sends a save again after a
  timeout. The exploration below ran before this command was added.

## The checks

- `writes` (a messages check with `acked_outcome` and `effects: at-most-one`): `ldc readback`
  lists the bookmarks and judges each write.
- `final_tags`: each tag name of the run is one tag, and every bookmark has the tags it was
  saved with.
- `final_unique`: each URL of the run is at most one bookmark.
- `eventually_serves`: within 300 s of the heal, a new bookmark is saved and read back.

## Without faults

`disk=none | run` passed before `parallel_driver_pair` was added: 46 commands, 29 tags each once
(`fp=626cc1bf348e2141`). With it, `final_unique` fails (finding 1).

## What was found

### 1. New: two saves of the same new URL at the same moment make two bookmarks

`create_bookmark` looks for a bookmark of the URL and inserts a new one when there is none, in
two statements without a lock, and the table has no unique constraint on the owner and the URL
(`bookmarks/services/bookmarks.py:12-37` at the tag and on `master`). Two requests in two uWSGI
workers both find none and both insert.

| schedule | verdict | fingerprint |
|---|---|---|
| `disk=none \| run`, with `parallel_driver_pair` | VIOLATION `unique`: 13 of 19 pairs made two bookmarks | `026f2d76eaead724` (twice) |
| seed 1 of the exploration (a pause of Linkding among other faults) | VIOLATION `unique`: a shared URL is 2 bookmarks | `00beff8cc6c2b973` (twice) |
| seed 6 of the exploration (a pause of Linkding among other faults) | the same | `2e8a602676600f2f` (twice) |

The tags have the same pattern without a unique constraint (`bookmarks/services/tags.py`), but
40 tags saved by pairs at the same moment were each one tag: each request commits its bookmark
first, which spaces the two lookups apart. Issue #1516 reports another symptom of the missing
transaction in `create_bookmark` (a read between the bookmark's save and its tags).
`regressions/same-url-saved-at-once-makes-two-bookmarks.schedule` replays it.

## The explorations

`hydo explore --seeds 1-20 --strategy process --no-shrink` took 315 s with one worker. 2 of 20
schedules failed `final_unique` (finding 1), both with a pause of Linkding, after which the queued
saves of one URL ran at once; the explorer ran each again with the same fingerprint. `writes`,
`final_tags` and `eventually_serves` held in all 20, which had 14 kills (5 of them graceful
stops), 17 pauses, 9 network faults, 4 one-way faults, 7 power cuts and 16 clock steps.

One new error line came in 14 runs, after a kill: `Another program is already listening
on a port that one of our HTTP servers is configured to use`. `bootstrap.sh` starts supervisord,
which runs the background tasks, as a daemon, and that daemon still answered on its socket after
hydo killed the service, so the new one could not start. Docker kills a whole container. It is
in `known-errors.yaml` as expected; uWSGI started each time.

## How far `hydo onboard --auto` got

`hydo onboard --auto` ran in a copy of the tag `v1.47.0` with its `docker-compose.yml`:

| run | step | what happened | time |
|---|---|---|---|
| 1 | the import | `env file .env does not exist`. | 2 s |
| 2, with `.env.sample` as `.env` (the installation guide) | 1, the client | The route scan chose `POST /bookmarks/<int:bookmark_id>/edit` (`bookmarks/urls.py:43`), the web page's edit form, with a guessed body. | under 1 s |
| 2 | 2 and 3 | The image was fetched by digest (6 s). The build warned that the root needs `guest.ram_mib: 1280` or more, and kept 1024 (47 s). | 53 s |
| 2 | 4, the run without faults | `ERROR the root does not fit in guest RAM`. | 48 s |
| 3, with `ram_mib: 1536` | 4 | The trial write sent the path with `<int:bookmark_id>` in it and got `404`. `ERROR provision failed`. | 64 s |

The runs took 2 s, 104 s and 113 s. With `LD_SUPERUSER_NAME` empty, as in `.env.sample`, no user
exists until a person runs `createsuperuser`, and the API takes only a token that a signed-in
user makes on the settings page.

## What hydo lacked

- A Compose file whose `env_file` is missing in the repository stops the import (open item 239).
- `--auto` does not apply the build's own advice for `guest.ram_mib` on the Mac.
- The route scan keeps Django's path converters in the path, and it does not read the routes of
  Django REST framework's routers (`bookmarks/api/routes.py`), which serve the API.
- A first user, set by an option that the sample leaves empty, and an API token that only the
  settings page or Django's shell makes.
- A daemon that a service's entrypoint starts outlives hydo's kill of the service, where Docker
  stops the whole container.

## Summary

Linkding 1.47.0 (Milestone 442, tentative number): `hydo/onboard/examples/linkding`
(RESULTS.md). One container with SQLite, as its Compose file runs it, on the Mac engine. A Go
client makes an API token with Django's shell, saves, edits and deletes bookmarks with shared
tags, and saves the same pages from several commands and from two at once; the checks read every
bookmark back and count tags and URLs. One candidate, not posted:

- New: two saves of the same new URL at the same moment make two bookmarks, although the API says
  that a save of a known URL updates it (13 of 19 pairs without a fault; 2 of 20 exploration
  schedules after a pause).

Every acknowledged write held, also after power cuts. Open item 241 has what `hydo onboard
--auto` lacked.
