# Navidrome under hydo: the music server with SQLite

Navidrome (github.com/navidrome/navidrome) is a self-hosted music server for Subsonic clients,
written in Go. Clients keep playlists on it, add songs to them, and report each play
("scrobble"), which counts the song's plays. This example runs Navidrome as its repository's
Compose file deploys it, in one guest of hvx on the bare-metal machine, and looks for bugs that
nobody reported.

## The short answers

- **What was found?** One candidate, not posted: a power cut rolls back playlists, songs added
  to playlists, and plays that the Subsonic API acknowledged (section "What was found").
- **What held?** Every acknowledged write under kills, graceful stops, pauses, network faults
  and clock steps (section "The explorations").
- **How far did `hydo onboard --auto` get?** Step 4 of 5, in 2 minutes 29 seconds. The route
  scan read the native API's OpenAPI description without its base path `/api/v1`, chose a route
  that changes a password, and the trial write got `404` (section "How far `hydo onboard --auto`
  got").

## The version

Navidrome 0.65.0, the newest release, from the image `deluan/navidrome:latest` (linux/amd64
`sha256:318fc74c90d9483804c937c1e7c3481430f5e55f737026677413dc2f9183c975`, whose label
`org.opencontainers.image.version` is 0.65.0 and whose revision is `b2debbb`). The source was read
at the tag `v0.65.0` and on `master` at `71d9791` (2026-12-16).

## The promises

- A playlist that `createPlaylist` answered `status: ok` for is there, and a song that
  `updatePlaylist` added with `status: ok` is in it, until a later change.
- A playlist that `deletePlaylist` deleted with `status: ok` stays deleted.
- A play that `scrobble` (with `submission=true`) answered `status: ok` for is counted in the
  song's `playCount`.

## The workload

The test client `ndc` (`client/`, Go, standard library only) writes eight one-second WAV files
into the music folder. It makes the first administrator (`POST /auth/createAdmin`), starts a scan,
waits for the eight songs, and makes the shared playlist. The Compose file names the music
folder only in a comment (`/mnt/music:/music:ro`); here it is a folder of the data disk. Three
kinds of command run, four at once:

- `parallel_driver_save` makes its own playlist with one song, adds one or two songs, and deletes
  the playlist in one command of four.
- `parallel_driver_add` adds one song to the shared playlist.
- `parallel_driver_play` reports one play of the first song.

## The checks

- `writes` (a messages check with `acked_outcome` and `effects: at-most-one`): `ndc readback`
  reads every playlist and counts the songs of each, and judges each playlist write. Its value is
  the number of songs.
- `final_shared`: the shared playlist holds at least the acknowledged adds and at most the adds
  that may have taken effect.
- `final_plays`: the first song's play count is between the acknowledged plays and the plays that
  may have taken effect.
- `eventually_serves`: within 300 s of the heal, a new playlist is made and listed.

## Without faults

`disk=none | run` passed: 58 commands, 63 acknowledged playlist writes, 21 adds to the shared
playlist and 14 plays, all counted (`fp=b1725a0a04b223ef`).

## What was found

### 1. New: a power cut rolls back playlists, added songs, and plays that the API acknowledged

Navidrome's default database path asks for WAL mode and means to set the sync level:
`navidrome.db?cache=shared&_busy_timeout=15000&_journal_mode=WAL&_foreign_keys=on&synchronous=normal`
(`consts/consts.go:14` at the tag and on `master`). The SQLite driver,
`github.com/mattn/go-sqlite3` 1.14.53, reads that level only from `_synchronous` or `_sync`
(`sqlite3.go:1700-1715`), so the last option changes nothing. The driver sets `synchronous =
NORMAL` by itself (`sqlite3.go:1404` and, for `_journal_mode=WAL`, `1615-1617`) and runs that
pragma on every connection (`2068-2069`). In WAL mode SQLite then syncs the WAL only at a
checkpoint, so a commit is in the page cache when the API answers.

| schedule | verdict | fingerprint |
|---|---|---|
| `disk=none \| run C=20` | VIOLATION: the play count is 4 after 7 acknowledged plays, the shared playlist holds 12 of 14 acknowledged adds, and 4 of 45 judged playlist writes are gone | `533fb58b2eb74b13` (twice) |
| the same with `_synchronous=FULL` in the database path, from a configuration file (`ND_CONFIGFILE`) | OK: 45 judged, and every play and add counted | `6408b86899822ddc` (twice) |

The variable `ND_DBPATH` does not change the path: viper reads `ND_*` variables only for keys
that have a default (`conf/configuration.go:1199-1202`), and `DbPath` has none. A first contrast
with that variable ran the default path and lost plays as well (`8b04dfe3fce824d9`). The
configuration file works, and a debug log shows the path with `_synchronous=FULL`.

A playlist that a user curated just before an outage, or the songs added to it, are gone after
it, and so are the last plays and their scrobble history. Issue #1775 (2022, "Playlists
missing!" after a power outage, closed as stale) may be this. The issues and discussions hold no
report of the cause (the searches are in the candidate's file, outside the repository).
`regressions/power-cut-rolls-back-playlists.schedule` replays it.

A related weakness, not seen in a run: `scrobble` answers `status: ok` also when storing the play
failed. The handler logs the error and returns its answer
(`server/subsonic/media_annotation.go:188-202`), and the play tracker logs a failed `incPlay` and
goes on (`core/scrobbler/play_tracker.go:493-495`).

## The explorations

`hydo explore --seeds 1-20 --strategy process --no-shrink` took 138 s with one worker. 5 of 20
schedules failed, all of them with a power cut: the seeds 1, 5, 12, 17, and 20. 7 of the 20
schedules had a power cut. This is finding 1. The 20 schedules also had these faults, and no
schedule without a power cut lost a write:

- 9 kills and 5 graceful stops.
- 17 pauses and 16 clock steps.
- 9 network faults and 4 one-way faults.

A kill is the contrast of the power cut, and a run of many parallel writes looks for the races
that other servers had:

| schedule | verdict | fingerprint |
|---|---|---|
| `disk=none \| run K=navidrome@20+2`, a kill at the round of the cut | OK, 61 acknowledged playlist writes | `44dfc7480bb6994b` |
| `disk=none \| run` with only `parallel_driver_add` and `parallel_driver_play`, eight at once every 100 ms | OK: 189 commands, and 98 of 98 adds and 91 of 91 plays counted | `6b4df6e633d4e6fe` |

## How far `hydo onboard --auto` got

`hydo onboard --auto` ran in a copy of the tag `v0.65.0` with
`contrib/docker-compose/docker-compose.yml` as `compose.yaml`. It stopped at step 4 of 5, 2
minutes 29 seconds after the start:

| step | what happened | time |
|---|---|---|
| the import | `read_only: true` was ignored, and the named volume `navidrome_data` on `/data` was not mounted, because the image's `/data` is the data disk's root; the image's `VOLUME /data` got an anonymous folder instead. | under 1 s |
| 1, the client | The route scan chose `POST /auth/password` from the native API's OpenAPI description (`api/bundled/openapi.json:411`), with a guessed body and a read at `/auth/password/{id}`. | under 1 s |
| 2, the images | The image was fetched by digest. | 4 s |
| 3, the build | The image was built: root 448 MiB, data 512 MiB. | 59 s |
| 4, the run without faults | `hydo-drive init`'s trial write got `404 page not found`, and the run stopped with `ERROR provision failed`. | 59 s |

## What hydo lacked

- The OpenAPI description's `servers:` give the base path `/api/v1`; the scan used the paths
  without it. (For Grafana the same scan used the base path `/api` of its description.)
- The scan chose a route that changes the user's password, not one that writes the user's data
  (items 239 and 241 have the same for other apps).
- A music server needs music. The Compose file leaves the music folder in a comment, and the
  first administrator comes from a page (`POST /auth/createAdmin`). Navidrome's playlists and
  plays are calls of the Subsonic API, which takes the password in the query; `--auto` reaches
  none of it.

## Summary

Navidrome 0.65.0 (Milestone 444, tentative number): `hydo/onboard/examples/navidrome`
(RESULTS.md). One container with SQLite, as `contrib/docker-compose/docker-compose.yml` runs it,
with eight WAV files in the music folder. A Go client makes playlists, adds songs, and reports
plays through the Subsonic API; the checks read every playlist back and count the plays. One
candidate, not posted:

- New: a power cut rolls back playlists, added songs, and plays that the API acknowledged. SQLite
  runs in WAL mode with the Go driver's default `synchronous = NORMAL`, and the path's
  `synchronous=normal` has no effect (`C=20`; `_synchronous=FULL` passes).

Open item 243 has what `hydo onboard --auto` lacked.
