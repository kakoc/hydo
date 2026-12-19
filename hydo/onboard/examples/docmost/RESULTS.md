# Docmost under hydo: pages and appends with PostgreSQL and Redis

Docmost (github.com/docmost/docmost) is a wiki and documentation server, where several people edit
one page at once. It is written in TypeScript on NestJS, keeps its pages in PostgreSQL, and keeps
the lock of each page's live document and its job queues in Redis. A page's content changes through
a Yjs document, also when the HTTP API changes it. This example runs Docmost as its own Compose file
deploys it, in one guest of hvx on the bare-metal machine, and looks for bugs that nobody reported.

## The short answers

- **What was found?** No candidate. Docmost kept every acknowledged page write and append. Each power cut left the
  end of Redis's append-only file damaged, and Redis then refused to start, as its configuration
  documents (section "The explorations").
- **What held?** Every acknowledged page create, change, delete, and append, under kills, graceful
  stops, power cuts, pauses, clock steps, network faults, and one-way faults.
- **How far did `hydo onboard --auto` get?** Step 4 of 5, in 2 minutes 36 seconds. Docmost refused
  the Compose file's placeholder secret. With the secret that the README asks for, step 4 again,
  in 3 minutes 8 seconds: Docmost writes to its read-only root at each start (section "How far
  `hydo onboard --auto` got").

## The version

Docmost 0.98.1, the newest release (2026-12-02), from the image `docmost/docmost:latest` built for
it (linux/amd64 `sha256:57a95c86f2a3f5261bc041ac91e650b2efa7a37315b2ed61dea90c15406697c0`), with
`postgres:18` and `redis:8` (`--appendonly yes`). The source was read at the tag `v0.98.1`
(`b1008701`).

## The promises

- A page that `POST /api/pages/create` answered `200` for is there, and a change of its content that
  `POST /api/pages/update` answered `200` for stays until a later change or a delete. A delete
  moves the page to the trash.
- A paragraph that `POST /api/pages/update` with `"operation": "append"` answered `200` for is in
  the page once, also when another client appends to the same page at the same moment.

## The workload

The test client `dmc` (`client/`, Go, standard library only) makes the workspace and its first
user through `POST /api/auth/setup`, the space `hydo`, and ten shared pages. Two kinds of command
run, four at once:

- `parallel_driver_save` makes its own page with the content `v1`, replaces the content once or
  twice, and deletes the page in one command of four.
- `parallel_driver_append` sends two appends at once to one shared page. Two commands in a row use
  the same page, so the appends of two commands meet too.

## The checks

- `writes` (a messages check with `acked_outcome` and `effects: at-most-one`): `dmc readback`
  reads each page of the run by its id, with its content as Markdown, and counts the pages of the
  space by title.
- `final_appends`: every acknowledged paragraph is in its page once.
- `eventually_serves`: within 300 s of the heal, a new page is saved and read.

## Without faults

`disk=none | run` passed (`fp=e7e6327c0d985809`): 78 acknowledged page writes read back as
acknowledged, and 60 acknowledged appends to 9 pages, each once.

## The explorations

| exploration | schedules | failed | time |
|---|---|---|---|
| `--seeds 1-20 --strategy process`: 9 kills, 5 graceful stops, 7 power cuts, 17 pauses, 16 clock steps, 9 network faults, 4 one-way faults | 20 | 6, each with a power cut: Redis did not start | 889 s (a run took 35 s on average) |
| `--seeds 21-40` with Redis's `--aof-load-corrupt-tail-max-size 1048576`: 6 kills, 4 graceful stops, 5 power cuts, 17 pauses, 15 clock steps, 7 network faults, 5 one-way faults | 20 | 0 | 596 s (28 s on average) |

In the first exploration every power cut ended the same way. In the recovery boot Redis 8.12.2
stopped with `Bad file format reading the append only file appendonlydir/appendonly.aof.1.incr.aof
at offset 846110` and the advice to run `redis-check-aof --fix`. It stopped at each restart until
the limit of its readiness. Redis documents this in its `redis.conf`: the append-only file "may be
found to be corrupted at the end" after a crash, and `aof-load-corrupt-tail-max-size` is `0` by
default, which makes Redis refuse to start. So it is no candidate of Docmost or of Redis. The
Compose file runs Redis with that default, so after a power loss Docmost waits for a person. In
the second exploration Redis cut the damaged end and started, and Docmost passed all 20
schedules. Every check that ran held in both explorations. The read-back of the page writes and
the check of the appends ran in 14 and 20 schedules. The new page after the heal came within 121 s
at the slowest, of the 300 s allowed.

## How far `hydo onboard --auto` got

`hydo onboard --auto` ran in a copy of the tag `v0.98.1` with its `docker-compose.yml`:

| step | the first try | with the README's secret |
|---|---|---|
| 1, the client: Redis got a resource with its documented loss of the last second at a power cut, PostgreSQL got hydo-sql's set and bank workloads. Docmost got none: the scan chose `POST /attachments/delete` without the prefix `/api`, and Docmost needs a sign-in. | under 1 s | under 1 s |
| 2, the images | 7 s | 7 s |
| 3, the build (root 1,664 MiB) | 55 s | 48 s |
| 4, the run without faults | 76 s. Docmost stopped at once with `APP_SECRET should not be one of the following values: REPLACE_WITH_LONG_SECRET` | 117 s. Docmost stopped nine times with `Application failed to start` and no reason |
| all | 2 min 36 s | 3 min 8 s |

The reason of the second stop is in the code. At each start Docmost copies the web app's
`index.html` and writes it again with its settings, in `/app/apps/client/dist`
(`apps/server/src/integrations/static/static.module.ts:66-73`). Docker's writable container layer
allows that; hydo's read-only root does not. The example mounts a tmpfs there.

## What hydo lacked

- The scan missed NestJS's global prefix `/api` and ranked a delete route first.
- `--auto` kept the Compose file's placeholder secret, which Docmost refuses.
- The build warns about folders of the image that every user may write. `/app/apps/client/dist`
  belongs to the service's user, so it got no warning. `--auto` finds a write to the read-only
  root only in the service's log, and Docmost's logger left the error out.
- The run kept only the last start's output, two lines, of nine starts.
- The import warned that the variables come from `.env.example`, but the Compose file uses no
  variables.

## Summary

Docmost 0.98.1 (Milestone 477, tentative number): `hydo/onboard/examples/docmost` (RESULTS.md).
Docmost with PostgreSQL 18 and Redis 8, as its own Compose file runs it. A Go client saves,
changes and deletes pages, and two clients at once append to one page. Docmost kept every acknowledged page write and append under the faults of the process strategy.
After a power cut Redis refuses to start with its default `aof-load-corrupt-tail-max-size`, which
its documentation names. Open item 277
has what `hydo onboard --auto` lacked.
