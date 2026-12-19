# Umami under hydo: websites, page views, and ids with PostgreSQL

Umami (github.com/umami-software/umami) is a web-analytics server: a site's pages send it each
page view, and its users read the counts. It is written in TypeScript on Next.js and keeps its data
in PostgreSQL. This example runs Umami as its own Compose file deploys it, in one guest of hvx on
the bare-metal machine, and looks for bugs that nobody reported.

## The short answers

- **What was found?** One candidate, not posted. A website and a link made at the same moment with
  one id that the caller chose are both accepted. Umami refuses an id in use, but not in this race.
  It needs no fault (section "What was found").
- **What held?** Every acknowledged save, edit, and delete of a website held. Every acknowledged
  page view was counted once. The faults were kills, graceful stops, power cuts, pauses, clock
  steps, network faults, and one-way faults (section "The explorations").
- **How far did `hydo onboard --auto` get?** Step 4 of 5, in 2 minutes 28 seconds. Umami started,
  but the readiness check from the Compose file never passed, because of a fault of hydo (section
  "How far `hydo onboard --auto` got").

## The version

Umami 3.5.1, the newest release (2026-12-02), from the image `ghcr.io/umami-software/umami:latest`
built with it (linux/amd64
`sha256:1a925990b31b11674af0236bc8ce3bc7a43606327a756a59208942f2f92f99ad`), with
`postgres:15-alpine`. The source was read at the tag `v3.5.1` (`4ec811d7`), on `master` at
`71b7be54` (2026-12-03), and on `dev` at `dd514b32` (2026-12-18).

## The promises

- A website that `POST /api/websites` answered `200` for is there, and an edit that
  `POST /api/websites/<id>` answered `200` for stays until a later edit or a delete.
- Every page view that `POST /api/send` accepted is counted once.
- An id that a caller chooses names one entity: since October 2026 the creates of websites, links
  and pixels refuse an id that another entity or user has, with `400 "ID already in use."`.

## The workload

The test client `umc` (`client/`, Go, standard library only) signs in as the user `admin` that
Umami's first start makes, and makes the website `hydo-events`. Three kinds of command run, four at
once:

- `parallel_driver_save` makes its own website, edits its domain once or twice, and deletes it in
  one command of four.
- `parallel_driver_send` sends eight page views to `hydo-events`, each with its own path, as a
  browser does.
- `parallel_driver_claim` sends two creates at once with one new id: a website and a link.

## The checks

- `writes` (a messages check with `acked_outcome` and `effects: at-most-one`): `umc readback`
  reads each website of the run by its id and counts the websites by name.
- `final_views`: every acknowledged page view is in the events of `hydo-events` once, and no
  refused one is there.
- `final_ids`: no id was acknowledged to two creates.
- `eventually_serves`: within 300 s of the heal, a new website is saved and read.

## Without faults

`disk=none | run` failed `final_ids` (finding 1). Every website write held, with 40 acknowledged
writes read back as acknowledged, and every acknowledged page view was counted once. The contrast ran the two creates of each claim one after the other, and one command at a time. It passed: the second create of each id was refused with `400 "ID already in use."` (`fp=4460c363d5b88744`).

## What was found

### 1. New: a website and a link with one id are both accepted

The creates check the id with reads of every table, then insert, with nothing between the check
and the insert (`src/lib/entity.ts`, `src/app/api/websites/route.ts`, `src/app/api/links/route.ts`):

| step | the tag and `master` | `dev` |
|---|---|---|
| the check reads every table (`isEntityIdInUse`) | entity.ts:19-23 | entity.ts:19-23 |
| the website's check and insert | websites/route.ts:64, :80 | :52, :68 |
| the link's check and insert | links/route.ts:74, :90 | :74, :90 |

The tables have their own primary keys, so the database accepts a website and a link with one id.
Umami resolves an id to one entity, the website first (`entity.ts:12`), for its permission checks,
and it stores a link's clicks under the link's id. So the two share their counts.

| schedule | verdict | fingerprint |
|---|---|---|
| `disk=none \| run` | VIOLATION `ids`: 11 of 21 ids name a website and a link | `a28da065ed4e39d6` (twice) |
| the same with the two creates one after the other, one command at a time | OK: 13 ids, each acknowledged once | `4460c363d5b88744` |

The check came with commit `12cdf5777f` (2026-10-23), whose title is "Reject caller-supplied ids
already used by another entity or user on create." The issues hold no report of the race (the searches are in the
candidate's file, outside the repository). `regressions/one-id-two-creates.schedule` replays it.

## The explorations

The exploration ran without `parallel_driver_claim` and `final_ids`, whose race fails every run
without a fault.

| exploration | schedules | failed | time |
|---|---|---|---|
| `--seeds 1-20 --strategy process`: 9 kills, 5 graceful stops, 7 power cuts, 17 pauses, 16 clock steps, 9 network faults, 4 one-way faults | 20 | 0 | 458 s (a run took 21 s on average, the worker's boot 26 s) |

Every run's `views` check held: no acknowledged page view was lost or counted twice, also after a
power cut.

## How far `hydo onboard --auto` got

`hydo onboard --auto` ran in a copy of the tag `v3.5.1` with the `.env` file that the Compose file
needs (`APP_SECRET`). It stopped at step 4 of 5, 2 minutes 28 seconds after the start:

| step | what happened | time |
|---|---|---|
| 1, the client | PostgreSQL got hydo-sql's set and bank workloads. Umami got no resource. Its API is Next.js route files (`src/app/api/**/route.ts`), which the scan does not read. A script makes its OpenAPI description, which the repository does not keep. | under 1 s |
| 2, the images | The two images were fetched by digest. | 7 s |
| 3, the build | The image was built: root 1,792 MiB. | 40 s |
| 4, the run without faults | Umami applied its 27 migrations and started, but its readiness check, the Compose file's `curl` of `/api/heartbeat`, failed for the 120 s of its limit and each minute after it. Run once more at the end, the same check passed. | 97 s |

The check failed because of hydo. The import runs a Compose healthcheck of an image with a user as
`hydo-oci umami /.hydo/busybox chpst -u nextjs ...`. Since the fingerprint epoch 8, `hydo-oci`
itself runs a readiness check as the service's user (Milestone 431). So `chpst` runs as `nextjs`,
cannot change its groups, and ends with `chpst: setgroups: Operation not permitted` and status 1.
The check at the end ran as root and passed.

## What hydo lacked

- A Compose healthcheck of an image with a non-root user never passes at the fingerprint epoch 8:
  the import's `chpst -u` and `hydo-oci`'s own change of user meet (open item 277).
- The scan reads no Next.js route files. Umami's routes are `export async function POST` in
  `src/app/api/**/route.ts`, the layout of Next.js's App Router. Payload's one route for every
  path had the same cause (open item 249).
- The diagnosis named two causes: umami does not answer where the check asks, or the check itself
  fails. It showed the passing check's output. It did not show that the failing tries and the
  passing one ran as different users.

## Summary

Umami 3.5.1 (Milestone 477, tentative number): `hydo/onboard/examples/umami` (RESULTS.md). Umami
with PostgreSQL 15, as its own Compose file runs it. A Go client saves, edits and deletes websites,
sends page views, and makes a website and a link with one id at once. One candidate, not posted:

- New: a website and a link made at the same moment with one caller-chosen id are both accepted,
  without any fault (`disk=none | run`).

Every acknowledged website write and page view held under the faults of the process strategy. Open item 277 has what `hydo onboard --auto` lacked.
