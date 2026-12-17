# Metabase under hydo: dashboards and public links with PostgreSQL

Metabase (github.com/metabase/metabase) is a server for business-intelligence questions and
dashboards. It is written in Clojure and TypeScript, and it keeps its own data, the app's
database, in PostgreSQL. This example runs Metabase as its documentation's Compose file deploys it,
in one guest of hvx on the bare-metal machine, and looks for bugs that nobody reported.

## The short answers

- **What was found?** One candidate, not posted: two requests for a dashboard's public link at
  once both get `200` with different links, and all but one are dead. It needs no fault (section
  "What was found").
- **What held?** Every acknowledged save, edit, and delete of a dashboard under kills, graceful
  stops, power cuts, pauses, clock steps, network faults, and one-way faults (section "The
  explorations").
- **How far did `hydo onboard --auto` get?** Step 4 of 5, in 6 minutes 12 seconds. Metabase did
  not start, because the image's start script writes to `/etc/group` and other files of the
  read-only root (section "How far `hydo onboard --auto` got").

## The version

Metabase 0.66.1, the newest release, from the image `metabase/metabase:v0.66.1` (linux/amd64
`sha256:e980325b5d6c96eea242e436849f287a415215aa6ff5f8e3213959d1d122b0e8`), with `postgres:16`.
The source was read at the tag `v0.66.1` (`a32bb10f7`) and on `master` at `64a1e041b`
(2026-12-17).

## The promises

- A dashboard that `POST /api/dashboard` answered `200` for is there with that content until a
  later edit or a delete, and an edit that `PUT /api/dashboard/<id>` answered `200` for stays.
- `POST /api/dashboard/<id>/public_link` gives the dashboard's public link. Its documentation says
  that for a dashboard that was shared before, it returns the existing link and makes no new one.
  So every answer for one dashboard names one link, and the link opens the dashboard.

## The workload

The test client `mbc` (`client/`, Go, standard library only) makes the first user through
`POST /api/setup` with the setup token and logs in. `first_init` also makes the collection `hydo`
and 30 shared dashboards. Two kinds of command run, four at once:

- `parallel_driver_save` makes its own dashboard, edits its description once or twice, and
  deletes it in one command of four.
- `parallel_driver_share` sends two requests at once for the public link of one shared
  dashboard. Two commands in a row use the same dashboard, so the requests of two commands meet
  too.

## The checks

- `writes` (a messages check with `acked_outcome` and `effects: at-most-one`): `mbc readback`
  reads each dashboard of the run by its id and counts the dashboards of the collection by name.
- `final_shares`: all acknowledged answers for one dashboard name one link, and each acknowledged
  link opens its dashboard (`GET /api/public/dashboard/<uuid>` answers `200`).
- `eventually_serves`: within 300 s of the heal, a new dashboard is saved and read.

## Without faults

`disk=none | run` failed `final_shares` (finding 1). Every dashboard write held: 86 acknowledged
writes were read back as acknowledged. The contrast ran the two requests of each share command
one after the other, and one command at a time. It passed: 34 acknowledged links of 11 dashboards, one link
each, all open (`fp=d6faa4eedf274f81`).

## What was found

### 1. New: two requests for a dashboard's public link both get `200` with different links, and all but one are dead

`POST /api/dashboard/<id>/public_link` reads the dashboard's stored public link and, when there is
none, writes a new random one, with no transaction or condition between the read and the write
(`src/metabase/dashboards_rest/api.clj`):

| step | v0.66.1 | `master` |
|---|---|---|
| the endpoint | 602 | 605 |
| the stored link is read (`dashboard-public-uuid`) | 613 | 616 |
| the new link is written (`update-dashboards!`), with no condition | 618 | 621 |

Two requests that both read "no link" both write, and both answer `200` with their own link. The
dashboard keeps the later one, and `GET /api/public/dashboard/<uuid>` answers `404` for the other.
The endpoint's documentation says that it returns the existing link of a dashboard that was shared
before. Questions have the same code (`POST /api/card/<id>/public_link`,
`src/metabase/queries_rest/api/card.clj:909-926`).

| schedule | verdict | fingerprint |
|---|---|---|
| `disk=none \| run` | VIOLATION `shares`: the dashboard `s2` got 4 links and `s3` to `s6` 2 each; 6 acknowledged links answer `404` | `7d922a1f0e307fc8` (twice) |
| the same with the two requests one after the other, four commands at once | VIOLATION: two commands in a row still meet on one dashboard | `ffa679f48641e33e` |
| the same, one command at a time | OK | `d6faa4eedf274f81` |

A person who shares a dashboard or a question while another person or a script does the same can
hand out a link that answers "Not found" from the start. The issues hold no report of it (the
searches are in the candidate's file, outside the repository).
`regressions/two-shares-at-once.schedule` replays it.

## The explorations

Both ran without `parallel_driver_share`, whose race fails every run without a fault.

| exploration | schedules | failed | time |
|---|---|---|---|
| `disk=none \| run C=20` | 1 | 0: 101 acknowledged writes read back (`fp=9bc372edb8ba8694`) | about 10 min |
| `--seeds 1-10 --strategy process`: 7 kills, 3 graceful stops, 4 power cuts, 10 pauses, 8 clock steps, 3 network faults, 2 one-way faults | 10 | 0 | 1761 s |

Each schedule boots the guest anew and waits for Metabase's start, so the blind exploration ran 10
seeds instead of 20.

## How far `hydo onboard --auto` got

`hydo onboard --auto` ran in a sparse copy of the tag `v0.66.1` (`src`, `resources/migrations`,
`docs`) with the documentation's Compose file as `compose.yaml`, the image changed to `v0.66.1`.
It stopped at step 4 of 5, 6 minutes 12 seconds after the start:

| step | what happened | time |
|---|---|---|
| 1, the client | PostgreSQL got hydo-sql's set and bank workloads. Metabase got no resource: its routes are Clojure (`api.macros/defendpoint`), which the scan does not read. | under 1 s |
| 2, the images | The two images were fetched by digest. | 15 s |
| 3, the build | The image was built: root 2112 MiB, data 1280 MiB. The RAM stayed at the import's guess, 1024 MiB. | 285 s |
| 4, the run without faults | Metabase did not start. The image's start script adds a user to `/etc/group` and `/etc/passwd`, makes `/metabase.db`, and changes the mode of `/app/metabase.jar`, all in the read-only root. `--auto` named only `/etc/group`. | 71 s |

## What hydo lacked

- `--auto`'s hint after a write to the read-only root names the first path that failed. The
  image's start script writes four places, and only `writable: true` covers them; the import's
  build warned only about `/plugins`.
- The guest's hostname is `(none)`, and `/etc/hosts` has no line for it. Docker gives each
  container its own hostname and a line for it. Metabase's scheduler (Quartz) resolves the host's
  name in the first start's migration and stopped with `Couldn't get host name`. The Compose
  file's `hostname: metabase` does not reach the service.
- With `writable: true`, the services' writable layers (1408 MiB here) come on top of
  `data.size_mib`, and a data disk of 3072 MiB passed hvx's 4096 MiB map. The build said so before
  the boot.

## Summary

Metabase 0.66.1 (Milestone 448, tentative number): `hydo/onboard/examples/metabase`
(RESULTS.md). Metabase with PostgreSQL 16, as the documentation's Compose file runs it. A Go client
saves, edits, and deletes dashboards, and two clients at once ask for one dashboard's public link.
One candidate, not posted:

- New: two requests for a dashboard's public link both get `200` with different links, and all but
  the last are dead, without any fault (`disk=none | run`).

Every acknowledged save, edit and delete of a dashboard held under the faults of the process
strategy. Open item 249 has what `hydo onboard --auto` lacked.
