# Results: Directus explored through its data studio

This page records how hydo explored Directus 12.7.0 with its own walk through the data studio,
and what it found (Milestone NNN, tentative number). The design of the walk is
`docs/design/ui-exploration.md`, and `hydo guide web-apps`, section "Let hydo walk through the
pages" is the how-to. The earlier apps explored this way are Memos, Vikunja and Gitea
(`hydo/onboard/examples/memos`, `vikunja` and `gitea`, each with its RESULTS.md).

## The short answers

SHORT

## The system

Directus (https://github.com/directus/directus, about 38,800 stars and 300 open issues on
2026-11-30) is a data platform: it puts a REST and GraphQL API and a web app, the data studio,
over a SQL database. Teams use it as a headless CMS and as an admin panel. The example runs the
deployment of Directus's own documentation (directus/docs, `content/self-hosting/3.deploying.md`):
PostgreSQL, Redis as the data cache with `CACHE_AUTO_PURGE`, and Directus. Two images are
smaller ones, for hvx's disk of 4 GiB that also holds the browser: `postgres:17-alpine` for the
documentation's `postgis/postgis:17-3.5`, and `redis:7-alpine` for `redis:7`. The example has no
geometry fields, and both Redis images have the same default save points.

The version is Directus 12.7.0 (tag `v12.7.0`, commit `3e3bddd`, released 2026-11-18). The image
is `directus/directus:12.7.0`, index digest `sha256:f197911d…`, linux/amd64 `sha256:5e78f2c0…`
(the lock file `hydo/hydo-compose.lock.json` has the full digests). The browser is Microsoft's
Playwright image 1.65.1 that `hydo build` fetches.

Directus was chosen over the other four candidates of the round:

- It has an official Compose file in its documentation and an x86_64 image, and it takes bug
  reports as GitHub issues.
- Its local accounts sign in with a password, so the walk needs no outside provider.
- It promises state that a fault can break: items, their revision history, and a data cache
  that its documentation says keeps the API real-time (`CACHE_AUTO_PURGE`).
- Its open issues name lost changes, duplicated items, and stale data (#25870, #26000, #28181).

The other candidates were left for these reasons:

- Mattermost's image is about 1.2 GB unpacked, and with the browser it does not fit hvx's 4 GiB.
- n8n in queue mode needs a main process, workers, Redis and PostgreSQL, and its image is about
  1 GB unpacked; its editor is a canvas that the walk cannot use.
- Outline needs an outside sign-in provider (Slack, Google, OIDC or mail).
- Plane runs about ten services.

Directus 12 keeps a permission rule over rows (such as "only the rows that I made") for its
licensed editions: the free edition answers `403 custom_permission_rules_enabled is a restricted
resource`. So the example's two members share every row, and the walk's checks of one account's
objects against the other's do not apply.

## How the example is set up

- `seed`, a one-shot job from Directus's image, makes the data model through the REST API as an
  administrator makes it in the data studio (`hydo/seed/seed.mjs`). It makes the collections
  `projects` and `tasks`, a task's project, the fields of who made and changed a row and when,
  the role Member with full access to both collections, and the members ana@example.com and
  ben@example.com. As ana it makes the project Launch with two tasks.
- The walk signs in as ana and starts on the form of a new task. It stays in the content module
  (`within: /admin/content`). The list's own settings (sorting, columns, layout, panels, search)
  are in `avoid:`, because they change no item.
- Directus's root is read-only in the guest. pm2, which runs Directus, writes its pid file into
  `/home/node/.pm2`, so that folder is a tmpfs. `writable: true` would put a layer of 1,152 MiB
  on the data disk.

## The rules

Besides the page checks of `browser:`, four invariants run at the end of each run and, after a
power cut, in the recovery boot (`hydo/hydo.yaml`, `hydo/page-rules/directus.mjs`). Each reads
PostgreSQL with `psql` in the database's image.

| invariant | what it says |
|---|---|
| `directus.saved_items_survive` | every task and project that Directus answered as created (the walk's words `POST:/items/<kind>=<id>`) is in its table, unless an acknowledged DELETE removed it |
| `directus.revisions_kept` | every row of tasks and projects has the activity row of its creation and a revision; Directus writes both in the transaction of the change (`api/src/services/items.ts`, `createOne` and `updateMany`) |
| `directus.studio_shows_stored` | the data studio's reads of each list, as ana, show the database's rows: the count of the list's header (`GET /items/<kind>?aggregate[countDistinct]=id`) and the ids of its first page, with the list page's `Referer`. It asks for 30 s |
| `directus.cache_snapshot` | a note that always holds: when Redis last wrote its snapshot `dump.rdb`, and how many changes came since |

The third rule reads what the list page reads. Directus keys its data cache by the user and the
exact query, and with `CACHE_AUTO_PURGE` it serves the data studio's reads from the cache too
(`api/src/utils/should-skip-cache.ts`, lines 16 to 35 at `v12.7.0`: the studio skips the cache only when auto purge is off). Its documentation says that
`CACHE_AUTO_PURGE` "allows you to keep the Directus API real-time"
(directus/docs, `content/configuration/cache.md`).

## How the runs were made

- hvx on the bare-metal machine, the main module (srcversion `91D86B693F4D4035C368F9B`), at most
  two VMs of this onboarding at a time beside other sessions' VMs.
- hydo: `hydo`, `hydo-hvx`, `hydo-build` and `hydo-fetch-image` built from `main` at `d73bd819`
  (Milestone 401), over the 0.9.0 Linux release's guest files, at the fingerprint epoch 7.
- The image's root partition is set by hand to 3,904 MiB, with a data disk of 191 MiB. The
  default of 1.3 times the content is 4,672 MiB, past hvx's 4,096 MiB of root and data disk.

## What hydo lacked

- **The root does not fit by default.** The image services' trees are 3,753 MiB: the browser
  2,486 MiB (Firefox and WebKit, which the walk never starts, are 595 MiB of it), Directus 841,
  PostgreSQL 293 and Redis 41. `hydo build` makes the root partition 1.3 times its content, past
  hvx's 4,096 MiB with any data disk. `root.size_mib: 3904` and a data disk of 191 MiB fit, 1
  MiB of the disk's own table included. `hydo build --check` still warns with the 1.3 rule, and
  its advice names `data.size_mib` but not `root.size_mib`.
- **A writable root costs a whole layer.** `writable: true` for Directus put a layer of 1,152
  MiB on the data disk. pm2's pid file needed only a tmpfs at `/home/node`.
- **The imported readiness check did not pass.** `hydo compose` turned the Compose healthcheck
  into `hydo-oci directus ... wget --spider -q http://localhost:8055/server/ping`. Directus
  served at 70 s, and the check failed for 180 s with `Connection refused`. A check at the
  service's address (`wget -q -O /dev/null http://10.89.0.13:8055/server/ping`) passes. Why the
  loopback address refused was not traced; the database's `pg_isready --host=localhost` passed.
- **The setup cannot fill Directus's fields.** A field of Directus's forms has no label element
  and no placeholder: its label is a button (`Title star arrow_drop_down`). The setup steps find
  a field by its label or placeholder only, so the setup cannot make an object. The one-shot
  job `seed` makes the data model and the first objects through the REST API instead.
- **The walk cannot open an item of a list.** Directus's list rows are table rows with a click
  handler, not links, so the walk edits no saved item; it makes new ones and changes them before
  their first save. The rows' checkboxes and the batch actions are in reach.
- **A step back to the sign-in page.** The walk's first action `go back` returns to
  `/admin/login`, the setup's page, where Directus asks a signed-in browser to press Continue.
  `sign_in` therefore starts at `/admin/logout`.
- **Redis's snapshot needs time.** Redis writes its first periodic snapshot after 300 s of its
  own uptime. A walk of 5 steps took 210 s of guest time and never reached it, so the walk has 12
  steps (about 290 s of walk, and Redis's snapshot at about 00:05 of the guest's clock).
