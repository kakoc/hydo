# Baserow under hydo: rows, links, and a count field with PostgreSQL

Baserow (github.com/baserow/baserow) is a no-code database: tables, fields, and rows that people
edit in the browser and programs change through the REST API. It is written in Python (Django)
and JavaScript (Nuxt), and it keeps its data in PostgreSQL. This example runs Baserow as its
repository's Compose file for separate services deploys it, in one guest of hvx on the bare-metal
machine, and looks for bugs that nobody reported.

## The short answers

- **What was found?** One candidate, not posted: two rows linked to one row at once leave its
  count field one short for good. It needs no fault (section "What was found").
- **What held?** Every acknowledged create, edit, and delete of a row under kills, a graceful
  stop, power cuts, pauses, clock steps, and network faults (section "The explorations").
- **How far did `hydo onboard --auto` get?** Step 4 of 5, in 13 minutes 43 seconds. Redis never
  passed its readiness check, because the check sends no password and the Compose file starts
  Redis with `--requirepass` (section "How far `hydo onboard --auto` got").

## The version

Baserow 3.0.1, the newest release, from the images `baserow/backend:3.0.1` (linux/amd64
`sha256:a80b7487d33f1f3d3819dabc84d20dee61d21127964ee4c8c8301c6b02213b5c`) and
`baserow/web-frontend:3.0.1`, with `caddy:2.11.7`, `pgvector/pgvector:pg15` and `redis:6`. The
source was read at the tag `3.0.1`.

## The promises

- A row that `POST /api/database/rows/table/<id>/` answered `200` for is there with that content
  until a later edit or a delete, and an edit or a delete that was answered `200` stays.
- A count field shows how many rows a link field of the row links.

## The workload

The test client `brc` (`client/`, Go, standard library only) signs up the first user and signs
in with its JSON web token. `first_init` makes the workspace `hydo` with a database and three
tables: `notes`, `projects` with ten rows, and `tasks` with a link field `project` to
`projects`. The link's other side in `projects` is the field `tasks`, and the field `count` counts
it. Two kinds of command run, four at once:

- `parallel_driver_save` makes its own row in `notes`, edits its field `Notes` once or twice,
  and deletes it in one command of four.
- `parallel_driver_link` sends two requests at once, each a new row of `tasks` linked to one
  project. Two commands in a row use the same project.

## The checks

- `writes` (a messages check with `acked_outcome` and `effects: at-most-one`): `brc readback`
  lists the rows of `notes` and finds each row of the run by its name.
- `final_links`: each project's `count` equals the number of tasks that its field `tasks` links,
  and every acknowledged task is linked to its project.
- `eventually_serves`: within 300 s of the heal, a new row is saved and read.

## Without faults

`disk=none | run` failed `final_links` (finding 1). Every row write of `parallel_driver_save`
held: 78 acknowledged writes were read back as acknowledged.

## What was found

### 1. New: two tasks linked to one project at once leave its count field one short

A count field is a formula column that Baserow stores in the table. A change of a link updates the
dependent cells in the same transaction, with one `UPDATE` whose expression counts the links in a
subquery: `_execute_pending_update_statements`
(`backend/src/baserow/contrib/database/fields/dependencies/update_collector.py:926`, the
statement at `:987`, the same lines on `develop`). PostgreSQL runs it at read committed. Of two
transactions that link a task to one project, each counts the committed links and its own, so the
second `UPDATE` writes a count without the first transaction's link. Nothing counts again later:
the periodic update recomputes only formulas marked `needs_periodic_update`, the ones that use the
time.

| schedule | verdict | fingerprint |
|---|---|---|
| `disk=none \| run` | VIOLATION `links`: 5 of 10 projects' counts one or two short, for example `p8`: 6 with 8 tasks linked | `53e483dae642a29b` (twice) |
| the same with the two creates of a command one after the other, one command at a time | OK: 26 acknowledged tasks, every count right | `0275647d79721551` |

Counts, lookups, and rollups are how Baserow users total linked rows. Two people or two
automations that link rows to one row at the same moment leave its total wrong for good. A view
that filters or sorts on it then acts on the wrong value. The issues on GitHub and on the old GitLab
tracker hold no report of it (the searches are in the candidate's file, outside the repository).
`regressions/two-links-at-once.schedule` replays it.

## The explorations

Both ran without `parallel_driver_link`, whose race fails every run without a fault.

| exploration | schedules | failed | time |
|---|---|---|---|
| `disk=none \| run C=20` | 1 | 0: 99 acknowledged writes and 3 with an unknown outcome read back (`fp=20caaab82c6f2362`) | about 30 min |
| `--seeds 1-3 --strategy process`: 3 kills, 1 graceful stop, 1 power cut, 3 pauses, 2 clock steps, 2 network faults | 3 | 0 | 1617 s |

Each schedule boots nine services anew and waits for the backend's start, so the blind
exploration ran 3 seeds.

## How far `hydo onboard --auto` got

`hydo onboard --auto` ran in a copy of the tag `3.0.1` with a `.env` from the repository's
`.env.example`, as the file's comment asks. It stopped at step 4 of 5, 13 minutes 43 seconds after
the start:

| step | what happened | time |
|---|---|---|
| import | 9 services; `email-receiver` is in a profile and was left out. The import wrote 1249 warnings, one for each empty variable, and made `$PWD/Caddyfile` an empty folder. | under 1 s |
| 1, the client | Redis got a resource (the answer of `SAVE` after a write). The backend got `POST /api/abuse-reports/` (`backend/src/baserow/api/abuse_reports/urls.py:8`), which is not the app's data. | under 1 s |
| 2, the images | The six images were fetched by digest. The disk would have been 4417 MiB, so `--auto` cut the data disk from 1536 to 1024 MiB. | 19 s |
| 3, the build | The image was built. | 241 s |
| 4, the run without faults | Redis never passed `hydo-drive ready redis`, because the check sends no password and the Compose file starts Redis with `--requirepass`. | 541 s |

## What hydo lacked

- `hydo-drive ready redis` has no password, although the import knows it from the Compose file's
  command line.
- The import leaves `$PWD` out, so a bind mount `$PWD/<file>` becomes an empty folder. Baserow's
  Caddy then runs without its configuration. One warning about it is among 1249 others.
- A start of nine services with the backend's migrations took most of a run's 30 minutes on the
  bare-metal machine. So the finding's run, its repeat, and its contrast took an hour and a half.

## Summary

Baserow 3.0.1 (Milestone 448, tentative number): `hydo/onboard/examples/baserow` (RESULTS.md).
Nine services, as the repository's Compose file for separate services runs them. A Go client
saves, edits and deletes rows, and two clients at once link a new task to one project, whose count
field counts its tasks. One candidate, not posted:

- New: two rows linked to one row at the same moment leave its count field one short for good,
  without any fault (`disk=none | run`).

Every acknowledged row write held under kills, a graceful stop, power cuts, pauses, clock steps,
and network faults. Open item 249 has what `hydo onboard --auto` lacked.
