# Plausible Analytics under hydo: the web analytics server with PostgreSQL and ClickHouse

Plausible Analytics (github.com/plausible/analytics) counts the page views and events of web
sites. Its server (Elixir) takes each event at `POST /api/event`, keeps the events of the last
5 s in memory and writes them to ClickHouse in one insert. It keeps the users, the sites and the
goals in PostgreSQL. This example runs the Community Edition as its `compose.yml` runs it, in
one guest of hvx on the bare-metal machine, and looks for bugs that nobody reported.

## The short answers

- **What was found?** One candidate, not posted.
  1. **New: events that `/api/event` accepted are lost when ClickHouse restarts or stalls.** A
     flush that ClickHouse does not take raises, the buffer process crashes, and its events are
     dropped, although Plausible answered 202 for each
     (`regressions/events-lost-when-clickhouse-restarts.schedule`,
     `regressions/events-lost-when-clickhouse-stalls.schedule`).
- **What held?** FILL
- **What did hydo lack?** FILL

## The version

Plausible CE 3.2.2, the newest release on 2026-12-14 (tag `v3.2.2` of
plausible/community-edition, 2026-11-23), from the image
`ghcr.io/plausible/community-edition:v3.2.2` (amd64
`sha256:f1c2fd0dc9793364f10c135c0ac47e3c821e36469cc84dc480cb2e740ced0de7`), built from
plausible/analytics `8ace1f34`. The databases are `postgres:16-alpine` and
`clickhouse/clickhouse-server:24.12-alpine`, the images of `compose.yml`. The code of the finding
is the same on the default branch `master` on 2026-12-14. The runs used hydo built from the
campaign's tree (0.11.0 and the milestones after it) on hvx.

## The promises

Unconfirmed by the owner; taken from Plausible's documentation and API:

- An event that `/api/event` accepted (202 without the header `x-plausible-dropped`) is counted
  once in the dashboard and in the Stats API.
- A goal that the Plugins API created stays, and a deleted goal stays deleted.
- Plausible counts new events again after a fault heals.

## The project

`hydo/hydo.yaml` is written by hand from `compose.yml` of the tag `v3.2.2`. The changes are
listed at the top of `hydo/hydo.yaml`:

- ClickHouse runs `clickhouse-server` directly, as root, because the image's `entrypoint.sh`
  changes owners in the read-only root. Its four configuration files are mounted as in
  `compose.yml`, and the guest has the CPU level `v3` that the official ClickHouse binaries
  need.
- `compose.yml`'s `ulimits` are not modelled.
- Plausible runs `compose.yml`'s command, `sh -c "/entrypoint.sh db createdb && /entrypoint.sh
  db migrate && /entrypoint.sh run"`.

The guest has 3,072 MiB; the three services' peaks add up to 1,245 MiB.

## The workload

The test client `pac` (`../client`, Go). `first_init` creates the administrator, the site
`site1.hydo.test` (with stats since 2026-01-01), a Stats API key and a Plugins API token with one
`rpc` into the running release. Then it waits until Plausible takes an event for the site. The commands:

- `parallel_driver_event`, `event2` and `event3`: 1 to 3 pageviews through `POST /api/event`,
  each on its own page `/e/<cmd>x<i>`, with a browser's User-Agent and an address from the seed.
- `parallel_driver_goal`: a new custom-event goal through `PUT /api/plugins/v1/goals`.
- `parallel_driver_ungoal`: the deletion of an acknowledged goal through
  `DELETE /api/plugins/v1/goals/<id>`.

A 202 without `x-plausible-dropped`, or another 2xx, acknowledges; a 4xx or a dropped event
fails; every other answer, a timeout and no answer leave the outcome unknown.

## The checks

- `eventually_counted`: within 120 s of the heal, the Stats API (`POST /api/v2/query`,
  breakdown by `event:page` over the fixed range 2025-01-01 to 2027-12-31) counts every
  acknowledged event once, no refused event, and no page that the client never sent. The range is
  fixed because `all` ends at the server's today, which a clock step moves. Plausible counts no
  event older than the site's `native_stats_start_at`, so `first_init` gives the site the history
  of a site that has run since 2026-01-01; a new site would lose every event of a clock step
  back. It exempts the events that a fault may lose by
  design: those acknowledged in the 7 s before a kill or a power loss of Plausible (its buffer
  lives in memory), and those of the 40 s before a power cut or a power loss of ClickHouse
  (ClickHouse does not sync its parts by default). It learns the faults from `$HYDO_FAULTS`
  (`guest.faults_file: true`). When it fails it prints ClickHouse's own count of the first
  pages.
- `final_goals`: every acknowledged goal is there, every acknowledged deletion holds, and no
  refused goal is there.
- `eventually_serves`: within 180 s of the heal, Plausible counts a new event.

## Without faults, and the regressions

`disk=none | run` passed with `fp=ec76e265bf765529`: 85 acknowledged events counted once each,
15 acknowledged goal changes held.

| regression | finding | verdict | fingerprint |
|---|---|---|---|
| `events-lost-when-clickhouse-restarts.schedule` | 1 | VIOLATION `[counted]` | `04569e9b54895ec6`, FILL |
| `events-lost-when-clickhouse-stalls.schedule` | 1 | VIOLATION `[counted]` | `72de7423830b3cb6`, FILL |

## What was found

### 1. New: events that `/api/event` accepted are lost when ClickHouse restarts or stalls

**What breaks.** Plausible answers `202 ok` to `POST /api/event` before it writes anything. The
event goes into an in-memory buffer, which a timer writes to ClickHouse every 5 s. When
ClickHouse does not take that insert, the buffer process crashes, and its events are gone. Plausible
keeps answering 202, logs no lost events, and never retries.

**The runs.**

- A graceful restart of ClickHouse, `disk=none | run K=events@10+5:term`: VIOLATION, `lost 9 of
  85 acknowledged events`. The lost events are those that Plausible accepted while ClickHouse
  was down; ClickHouse has no row of them. Plausible's log
  (`hydo inspect logs <run> plausible --lines 45`) has a `gen_server` crash with
  `Last message: :tick`.
- A stall of ClickHouse of 25 s, `disk=none | run P=events@10~0:25000`: VIOLATION, `lost 41 of
  85 acknowledged events`, every event of the 17 s after the stall began.
- Contrast: a stall of 5 s, under the query timeout of 15 s, passes; so does the run without
  faults, and a graceful stop of Plausible itself (`K=plausible@10+3:term`), whose `terminate/2`
  flushes the buffer to a ClickHouse that is up.
- The exploration found the same loss three more ways: a kill of ClickHouse for 8 rounds (seed
  1, the events of the whole downtime), and a pause of Plausible itself for 60 s and for 190 s
  (seeds 7 and 5, the events of the last 2 s before the pause and the first after it). After a
  long pause, the first flush fails on the connections that ClickHouse closed meanwhile.
- A kill of ClickHouse for 5 rounds (`K=events@10+5`) passed once: there, the flush waited in the
  connection pool's queue until ClickHouse was back.

**The cause** (read at `v3.2.2` and on `master`):
`lib/plausible/ingestion/write_buffer.ex`. `insert/2` (lines 12-14) is a `GenServer.cast`.
`handle_info(:tick, ...)` (63-67) calls `do_flush/1`, which runs `IngestRepo.query!` (85-101); it
raises on a refused connection, a closed socket or the timeout of 15 s. `terminate/2` (79-82)
tries the same insert once more at once, fails again, and the process exits with its buffer;
events cast to it while it was blocked go with its mailbox. The supervisor starts an empty
buffer. The 202 comes before any write
(`lib/plausible_web/controllers/api/external_controller.ex:13-21`).

**Why it matters.** Restarting ClickHouse (`docker compose restart plausible_events_db`, an
upgrade, a restart after an out-of-memory kill) or pausing the Plausible container loses the
traffic of that time without a trace, although the tracker was told 202.

## The duplicate searches

FILL

## The explorations

FILL

## What hydo lacked

FILL

## Summary (moved from AGENTS.md)

FILL
