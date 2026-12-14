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
- **What held?** Every acknowledged goal and goal deletion, under kills, graceful stops,
  pauses, network faults, power cuts and clock steps of up to 30 days. No event was counted twice,
  also when `terminate/2` sent an insert again after a timeout. Every event that a crash of
  Plausible or a power cut does not take by design was counted.
- **What did hydo lack?** A violation keeps no service log, and `hydo inspect logs --lines 400`
  cut the end of a long log; Compose's `ulimits` are not modelled (section "What hydo lacked").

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

`disk=none | run` passed with `fp=8ddcc8fcd302e945` on the final client: every acknowledged event was
counted once, and every acknowledged goal change held.

| regression | finding | verdict | fingerprint |
|---|---|---|---|
| `events-lost-when-clickhouse-restarts.schedule` | 1 | VIOLATION `[counted]` | `3a5e8f90b9f787af`, twice |
| `events-lost-when-clickhouse-stalls.schedule` | 1 | VIOLATION `[counted]` | `d371599b4910c100`, twice |
| `plausible-pause-loses-events.schedule` | 1 | VIOLATION `[counted]` | `fd8dc3a9115d5ae7`, twice |

## What was found

### 1. New: events that `/api/event` accepted are lost when ClickHouse restarts or stalls

**What breaks.** Plausible answers `202 ok` to `POST /api/event` before it writes anything. The
event goes into an in-memory buffer, which a timer writes to ClickHouse every 5 s. When
ClickHouse does not take that insert, the buffer process crashes, and its events are gone. Plausible
keeps answering 202, logs no lost events, and never retries.

**The runs** (the final client; the fingerprints are those of `hydo run`):

- A graceful restart of ClickHouse for 10 rounds, `disk=none | run K=events@10+10:term`:
  VIOLATION, `lost 15 of 85 acknowledged events`, `fp=3a5e8f90b9f787af` twice. The lost events
  are those that Plausible accepted while ClickHouse was down; ClickHouse has no row of them. In
  the same run with an earlier client, Plausible's log (`hydo inspect logs <run> plausible
  --lines 45`) has a `gen_server` crash with `Last message: :tick`.
- A stall of ClickHouse of 25 s, `disk=none | run P=events@10~0:25000`: VIOLATION, `lost 41 of
  85 acknowledged events`, `fp=d371599b4910c100` twice: every event of the 17 s after the stall
  began.
- A pause of Plausible itself for 7 rounds (about 36 s), `disk=none | run P=plausible@6+7`:
  VIOLATION, `lost 3 of 74 acknowledged events`, `fp=fd8dc3a9115d5ae7` twice: the events that
  Plausible answered right after the pause. The first flush after the pause fails. Why it
  fails was not read in a log; ClickHouse closes idle connections after its keep-alive timeout.
- Contrasts that pass: no faults (`fp=8ddcc8fcd302e945`); a stall of ClickHouse of 5 s, under the
  query timeout of 15 s (`P=events@10~0:5000`, `fp=1b129834401f67ee`); pauses of Plausible of 5 s
  and 15 s (`fp=69cfd50182714e7e`, `fp=535e1ded676b6c3b`); and, with an earlier client, a
  graceful stop of Plausible itself (`K=plausible@10+3:term`), whose `terminate/2` flushes the
  buffer to a ClickHouse that is up.
- A downtime of ClickHouse loses events only when a flush tick fails during it. A graceful
  restart of 5 rounds (`K=events@10+5:term`) lost 9 events with an earlier client and none with
  the final one (`fp=5f39e26ef053d1cd`), and a kill of 5 rounds lost none once: there the flush
  waited in the connection pool's queue until ClickHouse was back.
- The exploration found the same loss with a kill of ClickHouse for 8 rounds (seed 1), a
  graceful stop of ClickHouse (seed 10), and pauses of Plausible of 15 s to 190 s (seeds 5, 7, 18
  and 19).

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

`gh search issues`, `gh search prs` and the discussions' search (GraphQL) in plausible/analytics
and plausible/community-edition on 2026-12-14: "WriteBuffer", "write buffer", "flush",
"ConnectionError", "clickhouse down", "clickhouse restart", "clickhouse timeout", "events lost",
"lost pageviews", "missing events", "data loss", "buffer". Nothing reports events lost when a
flush fails. Related, not the same: #6382 (closed 2026-07-15: a `FunctionClauseError` on
`{:EXIT, port, :normal}` crashes the buffer; fixed on `master` by #6454, not in v3.2.2), #6812
(closed 2026-12-10: timers that accumulate), #6680 ("Clickhouse keeps restarting", a ClickHouse
crash loop), and #3613 (2023, a dump of the buffer on an invalid insert).

## The explorations

On hvx, `--strategy process --no-shrink --workers 2`:

| seeds | failures | judged |
|---|---|---|
| 1-20 | 6, each reproduced with its fingerprint | 6 finding 1: kills or a graceful stop of ClickHouse (seeds 1 and 10), pauses of Plausible of 15 s to 190 s (seeds 5, 7, 18 and 19) |

The 14 other schedules held every check, with kills and pauses of PostgreSQL, network loss and
delay on every link, graceful stops of Plausible, power cuts at the end of the workload, and
clock steps of up to 30 days back. 20 schedules took 20 minutes. A first exploration with the
Stats API's `date_range: all` on a site created in the run also failed every schedule with a
clock step back of a day or more: `all` ends at the server's today, and Plausible counts no
event older than the site's `native_stats_start_at`. That is the check's mistake, not a bug of
a site that has run for a while; the check now reads a fixed range of a site with a history.
No second round ran, because the first round found the candidate in 6 of 20 schedules.

## What hydo lacked

- **The service logs of a violation.** A run whose check fails keeps no service log. Reading
  Plausible's log needed a replay with `hydo inspect logs <run> plausible`, which takes as long
  as the run. `--lines 400` printed the first 259 of those lines and then stopped at its byte
  limit, so the end of the log, with the crash, was missing; `--lines 45` showed it.
- **Compose's `ulimits`.** ClickHouse's `nofile` of 262,144 is not modelled; the folder cannot
  set it either.
- **A failing directed run takes two replays.** `hydo run` replays a failing run once more for
  its diagnosis's evidence. The directed runs of this example used `--no-diagnose` after the
  first ones.

## Summary (moved from AGENTS.md)

**Plausible Analytics CE with PostgreSQL and ClickHouse (M426, tentative number).** Plausible
CE 3.2.2 runs with PostgreSQL 16 and ClickHouse 24.12 from the official images in one hvx guest
of 3,072 MiB, in `hydo/onboard/examples/plausible` (RESULTS.md), in the shape of the community
edition's `compose.yml`. A Go client sends pageviews, each on its own page, and creates and
deletes goals through the Plugins API; the check asks the Stats API for each page's count. One
candidate, not posted:

- New: events that `/api/event` accepted are lost when a flush of Plausible's in-memory buffer
  to ClickHouse fails, because the buffer process crashes with its events
  (`disk=none | run K=events@10+10:term`, `P=events@10~0:25000`, `P=plausible@6+7`).

Open item 228 has what is left.
