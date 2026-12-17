# Grafana under hydo: dashboards with the embedded SQLite

Grafana (github.com/grafana/grafana) is a server for dashboards and alerts. It is written in Go
and TypeScript. A user or a script saves a dashboard through the HTTP API, and every viewer then sees
the saved version. This example runs Grafana as its documentation's Compose file deploys it, in
one guest of hvx on the bare-metal machine, and looks for bugs that nobody reported.

## The short answers

- **What was found?** One candidate, not posted: two saves of a dashboard that both name the
  version they read are both accepted, and one acknowledged change is lost. It needs no fault
  (section "What was found").
- **What held?** Every acknowledged save, edit and delete of a dashboard under kills, graceful
  stops, pauses, network faults, power cuts and clock steps (section "The explorations").
- **How far did `hydo onboard --auto` get?** Step 4 of 5, in 5 minutes 45 seconds. Its plan wrote
  to the teams API without the administrator's password and got `401` (section "How far `hydo
  onboard --auto` got").

## The version

Grafana 13.4.0, the newest release, from the image `grafana/grafana-enterprise:latest`
(linux/amd64 `sha256:7e0a86a7ee54e4f6c748b01c639f769f1b977cc435ea61f7e3d8fe0912f067b8`). The
source was read at the tag `v13.4.0` (`4382f47`) and on `main` at `c6f8830` (2026-12-17).

## The promises

- A dashboard that `POST /api/dashboards/db` answered `200` for is there with that content until
  a later save or a delete.
- A save with `overwrite: false` names the version that the client read. If another save came
  first, Grafana refuses it ("The dashboard has been changed by someone else"), so no
  acknowledged change is overwritten without the client knowing.
- A delete that `DELETE /api/dashboards/uid/<uid>` answered `200` for stays.

## The workload

The test client `gfc` (`client/`, Go, standard library only) uses Grafana's default
administrator (`admin`, password `admin`). `first_init` makes the folder `hydo` and a shared
dashboard whose description is a counter, `n0`. Two kinds of command run, four at once:

- `parallel_driver_save` makes its own dashboard with a uid that the client chooses. It edits it
  once or twice, and deletes it in one command of four. Each edit reads the dashboard and saves
  with the version it read.
- `parallel_driver_bump` reads the shared dashboard, adds one to its counter, and saves it with
  the version it read. Its journal keeps the version that each save started from.

## The checks

- `writes` (a messages check with `acked_outcome` and `effects: at-most-one`): `gfc readback`
  reads each dashboard of the run by its uid and compares the search's list.
- `final_bumps`: the shared dashboard's counter equals the number of acknowledged bumps, and no
  two acknowledged bumps started from the same version.
- `final_versions`: each dashboard's version history lists each version once.
- `eventually_serves`: within 300 s of the heal, a new dashboard is saved and read.

## Without faults

`disk=none | run` failed `final_bumps` (finding 1). With one command at a time
(`test.parallel: 1`) it passed: 30 commands, 13 bumps, the counter 13 (`fp=9ea22444624b9635`).

## What was found

### 1. New: two saves from the same version are both accepted, and one acknowledged change is lost

`postDashboard` (`pkg/api/dashboard.go`) reads the stored dashboard, compares the version that
the request names with it, and then updates the dashboard without a resource version:

| step | v13.4.0 | `main` |
|---|---|---|
| the request's resource version is cleared (`meta.SetResourceVersion("")`) | 484 | 500 |
| the stored dashboard is read (`client.Get`) | 512 | 528 |
| the version check, `409` when it differs | 540 | 556 |
| the update (`client.Update`), with no precondition | 559 | 575 |

When two saves that read the same version overlap, both pass the check before either writes.
The second overwrites the first, and both get `200`.

| schedule | verdict | fingerprint |
|---|---|---|
| `disk=none \| run` | VIOLATION `bumps`: the bumps 49 and 50 both started from version 21 and both got `200`; the counter is 24 after 25 acknowledged bumps | `1c48daca25de46fe` (twice) |
| the same workload, one command at a time | OK, the counter 13 after 13 bumps | `9ea22444624b9635` |

In the same run, saves from an old version that did not overlap got `409 "Dashboard already
exists. Use overwrite flag to update."`, so the check works outside the race. (The API's
documentation and the error that the dashboard service defines name `412` and
`version-mismatch` for this case.)

Two people who edit one dashboard, or a script and a person, can each get "saved" while one of
the two changes is gone. The issues hold no report of it (the searches are in the candidate's
file, outside the repository). `regressions/two-saves-from-one-version.schedule` replays it.

## The explorations

(filled in below)

## How far `hydo onboard --auto` got

`hydo onboard --auto` ran in a copy of the tag `v13.4.0` with the documentation's Compose file
("Use Docker volumes (recommended)") as `compose.yaml`. It stopped at step 4 of 5, 5 minutes 45
seconds after the start:

| step | what happened | time |
|---|---|---|
| 1, the client | The OpenAPI description (`packages/grafana-openapi/src/api/openapi3.json`) gave a counter: a team's `memberCount`, written by adding members to `/teams/{team_id}/members`. | under 1 s |
| 2, the images | The image was fetched by digest. | 8 s |
| 3, the build | The image was built: root 2112 MiB, data 512 MiB. | 234 s |
| 4, the run without faults | The plan's `setup POST /api/teams` got `401 Unauthorized`, and the run stopped with `ERROR provision failed`. | 85 s |

## What hydo lacked

- The plan sends no credentials. Grafana's API needs a user, and its first administrator is
  `admin` with the password `admin`, which the documentation names. `--auto` neither knows such
  documented defaults nor asks for them.
- The build of a large image (234 s here) comes before the trial write (item 239 has it).
