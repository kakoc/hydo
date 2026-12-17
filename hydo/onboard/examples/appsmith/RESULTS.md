# Appsmith under hydo: queries of an app with the embedded MongoDB

Appsmith (github.com/appsmithorg/appsmith) is a builder of internal apps: pages of widgets bound
to queries of databases and APIs. Its server is written in Java with Spring, and its editor in
TypeScript. The community edition's one container also runs MongoDB, Redis, Caddy, and a Node.js
server. This example runs Appsmith as its repository's Compose file deploys it, in one guest of hvx
on the bare-metal machine, and looks for bugs that nobody reported.

## The short answers

- **What was found?** One candidate, not posted: two creates of a query with one name at once
  both succeed, and the page holds two queries of that name. It needs no fault (section "What was
  found").
- **What held?** Every acknowledged create, edit and delete of a query under kills, graceful
  stops, power cuts, pauses, clock steps and network faults (section "The explorations").
- **How far did `hydo onboard --auto` get?** Step 4 of 5, in 5 minutes 37 seconds. The route
  scan wrote a request without a path, and the readiness probe passed on the loading page before
  the server was up (section "How far `hydo onboard --auto` got").

## The version

Appsmith 2.8.2, the newest release, from the image `appsmith/appsmith-ce:v2.8.2` (linux/amd64
`sha256:d2856979982f751bc1929dde6c71e7e93d547474381a6de259c5f0f91b754b7d`). The repository's
Compose file (`deploy/docker/docker-compose.yml`) names the tag `release`; the example pins the
release. The source was read at the tag `v2.8.2`.

## The promises

- A query that `POST /api/v1/actions` answered `201` for is there with that content until a later
  edit or a delete, and an edit or a delete that was answered `200` stays.
- A page has at most one query of a name: a create with a name that the page already has is
  refused with `AppsmithError.DUPLICATE_KEY_USER_ERROR`.

## The workload

The test client `asc` (`client/`, Go, standard library only) signs up the first user
(`POST /api/v1/users/super`) and keeps its session cookie. `first_init` makes the workspace and
the app `hydo`. The queries are GET requests of the REST API plugin on the app's
first page. Two kinds of command run, four at once:

- `parallel_driver_save` makes its own query, edits its path once or twice, and deletes it in
  one command of four.
- `parallel_driver_dup` sends two creates of a query with one new name at once.

## The checks

- `writes` (a messages check with `acked_outcome` and `effects: at-most-one`): `asc readback`
  lists the app's queries and finds each query of the run by its name.
- `final_names`: no two queries of the page have one name, and at most one create of each name of
  `parallel_driver_dup` was acknowledged.
- `eventually_serves`: within 300 s of the heal, a new query is saved and read.

## Without faults

`disk=none | run` failed `final_names` (finding 1). Every other query's write held: 78
acknowledged writes were read back as acknowledged.

## What was found

### 1. New: two creates of a query with one name both succeed, and the page holds the name twice

`LayoutActionServiceCEImpl.validateAndGenerateActionDomainBasedOnContext`
(`app/server/appsmith-server/.../services/ce/LayoutActionServiceCEImpl.java`) checks the new
query's name with `isNameAllowed` (`:513`) and refuses a name that the page has (`:527`).
`createAction` saves the query after the check (`:445`). The check is a read, and nothing keeps a
second create from passing it before the first is saved. The lines are the same on `release`.

| schedule | verdict | fingerprint |
|---|---|---|
| `disk=none \| run` | VIOLATION `names`: 18 names held by two queries of the page each, both creates acknowledged | `166e270a5a62b1a8` (twice) |
| the same with the two creates of a command one after the other, one command at a time | OK: 13 names, each held once; each second create was refused | `faaa299160a5b63e` |

Widgets bind to queries by name (`{{Api1.data}}`), and issue #2684 shows a lookup by name failing
with "returned non unique result" when a page held two queries of one name. Two editors who add a
query at the same moment can both get the editor's next default name. The issues hold no report of
the race (the searches are in the candidate's file, outside the repository).
`regressions/two-creates-of-one-name.schedule` replays it.

## The explorations

Both ran without `parallel_driver_dup`, whose race fails every run without a fault.

| exploration | schedules | failed | time |
|---|---|---|---|
| `disk=none \| run C=20` | 1 | 0: 100 acknowledged writes read back (`fp=d97fcdb01940a424`) | about 10 min |
| `--seeds 1-6 --strategy process`: 5 kills, 2 graceful stops, 3 power cuts, 6 pauses, 5 clock steps, 2 network faults | 6 | 0 | 1326 s |

Each schedule boots the guest anew, and Appsmith's start takes about 160 s of it, so the blind
exploration ran 6 seeds instead of 20.

## How far `hydo onboard --auto` got

`hydo onboard --auto` ran in a sparse copy of the tag `v2.8.2` (`app/server`, `deploy`) with
`deploy/docker/docker-compose.yml` at the root, its image pinned to `v2.8.2`. It stopped at step 4
of 5, 5 minutes 37 seconds after the start:

| step | what happened | time |
|---|---|---|
| 1, the client | The route scan took `POST` of `ActionCollectionControllerCE.java:53`, a `@PostMapping` without a path under the class's `@RequestMapping`, and wrote a plan line without a path. | under 1 s |
| 2, the images | The image was fetched by digest. | 17 s |
| 3, the build | The image was built with the import's guesses: 1024 MiB of RAM and the CPU level `v2`. | 218 s |
| 4, the run without faults | The readiness probe `hydo-drive ready http` passed 13 s after the boot on the loading page that Caddy serves while the Java server starts. Then `hydo-drive` refused the plan line `POST  {...}`. | 88 s |

The hand-written example needed four more changes before the server ran:

- 6 GiB of RAM and the CPU level `v3`, because its MongoDB needs AVX.
- tmpfs copies of `/etc`, `/.mongodb` and `/usr/local/share`, because the start script renews
  `/etc/ssl/certs`.
- The variable `HOSTNAME` and a line for the guest's hostname in `/etc/hosts`, because
  supervisord names its log file after `$HOSTNAME`.

## What hydo lacked

- A readiness probe that a loading page passes. Appsmith's Caddy answers `200` before the server
  can serve the API.
- Docker's `HOSTNAME` and the line for the container's own hostname. supervisord stopped with
  the error that its log file's name "contains names ('ENV_HOSTNAME') which cannot be expanded."
- `writable: true` copies the image onto the data disk, and Appsmith's 2.4 GB image does not fit
  beside a data disk in hvx's 4 GiB. The example lists four tmpfs copies instead.

## Summary

Appsmith 2.8.2 (Milestone 448, tentative number): `hydo/onboard/examples/appsmith`
(RESULTS.md). The community edition's one container, as the repository's Compose file runs it. A
Go client creates, edits, and deletes queries of a page, and two clients at once create a query
with one name. One candidate, not posted:

- New: two creates of a query with one name on a page both succeed, and the page holds the name
  twice, without any fault (`disk=none | run`).

Every acknowledged create, edit and delete of a query held under kills, graceful stops, power
cuts, pauses, clock steps, and network faults. Open item 249 has what `hydo onboard --auto` lacked.
