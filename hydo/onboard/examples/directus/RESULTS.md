# Results: Directus explored through its data studio

This page records how hydo explored Directus 12.7.0 with its own walk through the data studio,
and what it found (Milestone 404, tentative number). The design of the walk is
`docs/design/ui-exploration.md`, and `hydo guide web-apps`, section "Let hydo walk through the
pages" is the how-to. The earlier apps explored this way are Memos, Vikunja and Gitea
(`hydo/onboard/examples/memos`, `vikunja` and `gitea`, each with its RESULTS.md).

## The short answers

- **Finding 1, new.** After Redis starts again from its periodic snapshot, the data studio's
  lists and counts lack items that Directus acknowledged. A crash of Redis alone or a power cut
  of the host gives it, and Directus never purges its cache at a start. Directed runs on hvx
  reproduce it, and so does a script with Docker; the blind explorations did not reach it. The
  regressions are `power-cut-brings-back-stale-cached-lists.schedule` and
  `redis-crash-brings-back-stale-cached-lists.schedule`. Not posted.
- **What held.** Every task and project that Directus answered as created was in PostgreSQL,
  and every row had its activity and its revision. That held in 28 blind schedules of kills,
  graceful stops, pauses, network faults, clock steps, and power cuts.
- **What hydo lacked.** The section of that name: chiefly a root that does not fit hvx's 4 GiB
  beside the browser by default, and setup steps that cannot fill fields without labels.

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

## Without faults

`disk=none | run I=1` runs the seed and signs in as ana. The walk then takes 120 actions in 12
steps on the data studio's forms and lists. In them it saves about ten new tasks and projects,
most with some fields filled with edge values, and it opens the lists, the forms, the item
menus, and the batch selection. A run takes about 6 minutes of wall time and 290 s of guest
time. On the final image both runs gave `3500bdd6a59c2395`, and every invariant held. Redis
wrote its first periodic snapshot at about 00:05 of the guest's clock, 300 s after it started.

## Finding 1 (new, posted as [directus/directus#28570](https://github.com/directus/directus/issues/28570)): after Redis restarts from its snapshot, the data studio's lists lack acknowledged items

**What breaks.** Directus caches each GET answer in Redis for `CACHE_TTL` (5 minutes by
default), and with `CACHE_AUTO_PURGE` every create, update, and delete purges the whole cache
after its transaction. Redis writes its snapshot `dump.rdb` every few minutes with its default
save points, and the snapshot holds the cached answers of that moment. A purge after the snapshot
removes them from Redis's memory only. When Redis starts again from the snapshot, the old answers
come back with their remaining TTL, and Directus does not purge its cache when it starts or when
Redis reconnects. So the data studio's lists, counts and items, and every API client's reads,
show the state from before the snapshot. Items that Directus acknowledged after it are missing
until a later write purges the cache or `CACHE_TTL` passes. A user who does not see a saved item
may make it again; a website that reads Directus shows old content.

**The schedule.** `disk=none | run I=1 C=12`: the walk of 12 steps, then a power cut of the whole
guest. In the recovery boot Redis loaded 15 keys from its snapshot, and the rule failed:

```text
VIOLATION [directus.studio_shows_stored] the data studio's list /admin/content/projects counts 3
and lists 3 (the ids 1, 2, 3), and the table projects has 4: the list lacks projects/4, for 30 s
after the run (answers of the data cache in Redis)
```

Both runs on the final image gave `637c3a6921975929` (wfp `d4574c3ee6f7c710`); an earlier image
gave `900426e22a2a4fbc` with the same verdict. The regression is
`hydo/regressions/power-cut-brings-back-stale-cached-lists.schedule`.

A crash of Redis alone does it too. `disk=none | run I=1 K=cache@11+1` kills Redis with SIGKILL
before the walk's last step, after its snapshot at about 300 s, and Redis starts again at the
heal. Directus kept running. The same rule failed with the same words, twice with
`f098c06f474c5632` (wfp `7dbaf4d5a2e78e1b`).
The regression is `hydo/regressions/redis-crash-brings-back-stale-cached-lists.schedule`.

**The contrasts.**

- The same walk without the power cut passes (`3500bdd6a59c2395`, twice).
- The same schedule on an image built with `--set redis_save=`, so that Redis keeps no
  snapshot, passes (`33a9232d56d158f4`): Redis starts empty, and every read comes from
  PostgreSQL. The crash of Redis on that image passes too (`264080cc056df1fe`).

**The cause in the code** (`v12.7.0`; the same lines on `main` at `4856582eec`):

- `api/src/services/items.ts`, lines 426, 505, 719, 971, 1068 and 1195: each write purges the
  data cache after its transaction with `await this.cache.clear()`.
- `api/src/utils/should-skip-cache.ts`, lines 16 to 35: the data studio's reads skip the cache
  only when auto purge is off, so with `CACHE_AUTO_PURGE` they are served from Redis.
- `api/src/cache.ts`, line 59: an error of the cache, such as a purge that fails while Redis is
  down, is logged as a warning (`cache.on('error', ...)`), and Keyv 5.5.3 does not throw it.
  So a write while Redis is unreachable is answered 200 without its purge.
- `api/src/database/migrations/run.ts`, lines 91, 120 and 145: Directus calls `flushCaches` only
  around migrations; nothing purges the data cache at a start or at Redis's reconnect.

**The smallest realistic trigger.** A crash and restart of Redis a few minutes after its last
periodic snapshot, on an instance that took writes since: an OOM kill, a restart of its node, or
a power loss of the host. The documented Compose file keeps Redis's default persistence. A
graceful restart of Redis while Directus takes writes does it too: each write waits about 12 s
for ioredis's 20 retries, then Directus answers 200 without its purge, and Redis comes back with
the snapshot that it wrote at its stop.

**Without hydo.** `native/stale-cache.sh` gives both triggers with Docker and the
documentation's Compose file:

```text
$ sh native/stale-cache.sh crash      # BGSAVE, create a task, SIGKILL Redis, start it
studio before: "title":"Write the plan" "title":"Book the room"
POST /items/tasks made-after-the-snapshot: 200 after 0.028633 s
studio after:  "title":"Write the plan" "title":"Book the room"
PostgreSQL:    Write the plan Book the room made-after-the-snapshot

$ sh native/stale-cache.sh restart    # stop Redis, create a task, start Redis
studio before: "title":"Write the plan" "title":"Book the room"
POST /items/tasks made-while-redis-restarts: 200 after 10.615550 s
studio after:  "title":"Write the plan" "title":"Book the room"
PostgreSQL:    Write the plan Book the room made-while-redis-restarts
```

**The duplicate search.** No issue or pull request of directus/directus names this cause; the
section "The duplicate searches" lists the phrasings. #28181 ("Redis Cache no longer
invalidating after upgrading to v12", closed by its author without a cause) reports stale content
with Redis on Railway, which this cause can explain.

## The regressions

| file | finding | expect |
|---|---|---|
| `power-cut-brings-back-stale-cached-lists.schedule` | 1, a power cut after the walk | violation |
| `redis-crash-brings-back-stale-cached-lists.schedule` | 1, a crash of Redis alone | violation |

## The first failures: mistakes of the example

Every failure before the final image was the example's own:

- `ERROR service start (directus)` twice: pm2 could not write its pid file into the read-only
  root, then the imported readiness check never passed (the section "What hydo lacked").
- `ERROR invariant directus.studio_shows_stored could not be evaluated`: the first rule read the
  header of the list page in a browser, and the page had not drawn its count in 7.5 s of the
  guest's clock. The rule now sends the list page's own two reads.
- Walks that saved nothing: the title was a required field without a label, so every save but
  a lucky one failed its validation. The title is optional now.

## Redis down during the walk

`K=cache@4+1:term` and `A=walk.write_acked@9:term-cache` stop Redis gracefully until the heal.
While it is down, every request of Directus waits for ioredis's retries (about 12 s per command
of the cache), so the data studio's pages did not draw, and the walk only reloaded and waited.
It saved nothing, so these schedules passed (`bbb68466e1ef7f52` twice for the second). With
Docker, a write in such an outage is answered 200 after 10.6 s, and the stale list follows
(finding 1's second trigger). A walk that writes during the outage needs a page that is already
open; it was not built.

## The explorations

| exploration | seeds | options | result |
|---|---|---|---|
| e1 | 1 to 20 | `--strategy process --no-shrink`, one worker, 1 h 45 min | 20 passed |
| e2 | 21 to 28 | as e1, with `--link-cuts`, stopped after 2 h | 7 passed; seed 22 `ERROR directus restart failed`, the schedule's own (below) |

e1 drew kills in 14 schedules (6 of Redis), pauses in 17, clock steps in 16, network faults in
13, power cuts in 9, and reactions to the walk in 11. Finding 1 needs Redis's snapshot, at about
300 s of its uptime, and a write after it, before the crash. The blind kills of Redis came
before step 10. Seeds 1, 6, 8 and 17 cut the power after the walk and passed; their walks saved
fewer items under the other faults (4, 7, 1 and 3 judged against 10 without faults). Why each one
passed was not traced.

e2 drew link cuts and network faults in 12 places of its 8 schedules. It was stopped after 8 of
its 20 seeds, because each run with a re-run of its failure took about 15 minutes beside the
directed runs. Seed 22's `ERROR directus restart failed` came from its own schedule: the reaction
`A=walk.write_acked@2:kill-database` killed PostgreSQL in step 2 and kept it down until the heal,
and the graceful restart of Directus before step 9 (`K=directus@7+2:term`) found no database.
Directus does not start without its database, as documented.

## The guided video

`hydo/hydo-video.yaml` is `hydo.yaml` with `film: full`, `show` pages of the two lists after a
power cut, and `CACHE_TTL: 30m`. The documentation suggests a long TTL for read-heavy sites.
With the default 5 minutes, the stale answers expired before the pages opened after the restart.
The first video image showed "9 Items" there, and the rule had seen 8 a minute earlier.

```sh
hydo build hydo-video.yaml --out .hydo-video2
hydo run --image .hydo-video2/explore-ob-directus-video-disk.img "disk=none | run I=1 C=12" --out runs/video
hydo report --video runs/video --captions video-captions.yaml -o directus-stale-cache.mp4
```

The run failed with the rule's words for tasks: the list counts 8, and the table has 9. The
video (46.9 s) shows the save of task 9 at the walk's action 9.4 ("Item Created", "9 Items"),
the sign-in after the restart, and the list with "8 Items" boxed. Its runs gave
`1515bc7677977076` twice. It was drawn on this Mac with its Chrome and ffmpeg from the run folder
copied back. The file is not in git.

## The duplicate searches

`gh search issues` and `gh search prs` over directus/directus on 2026-11-30, with these phrasings:
"cache stale redis restart", "CACHE_AUTO_PURGE stale", "cache not cleared", "stale data cache",
"redis cache old data", "cache purge redis down", "outdated items cache", "cache clear failed",
"new item not showing", "not appearing until", "cache invalidation", "CACHE_STORE redis",
"stale", "redis restart", "redis down", "cache", "redis", "flush cache startup", "clear cache on
start", "cache clear error", and "purge cache error". No result names the cause. Related:

- #28181 (closed): stale content with Redis on Railway after an upgrade to v12, no cause found.
- #26278 (closed): the data studio's auto purge stopped through a `Cache-Control` header, another
  cause, fixed.
- #18110 (open): changes of collections and fields not shown after an upgrade, the schema cache.

## What held

- Every task and project that Directus answered as created was in PostgreSQL, also after power
  cuts at steps and right after acknowledged writes.
- Every row of tasks and projects had the activity of its creation and a revision: Directus
  writes both in the transaction of the change.
- No page check failed: no uncaught error, no spinner that stayed, and no failed write that the
  page did not show, under kills of PostgreSQL and Redis and graceful stops of Directus.
- A permission removed by an administrator stayed removed after a crash of Redis and a restart of
  Directus (Docker): the permission cache did not bring it back.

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

## Time

| phase | wall time |
|---|---|
| Scouting, the choice, and a first reading of the cache's code | 40 minutes |
| Setup to the first clean run: the seed, the read-only root, the readiness check, the walk's sign-in, and seven image builds of about 8 minutes | 3 hours |
| Directed runs of finding 1 and its contrasts, with Docker on this Mac beside them | 2 hours |
| The explorations e1 and e2, one worker each, beside the directed runs | 3 h 30 min of machine time |
| The video, the duplicate search and the write-up | 1 h 30 min |

A walk of 12 steps takes 6 minutes on hvx, and a run with a power cut 13 minutes, of which the
recovery boot's start of Directus and its rules take half.

## Summary

**Directus, the fourth web app of the walk (M404, tentative number).** Directus 12.7.0, a data
platform with its data studio, runs with PostgreSQL and Redis as its data cache in
`hydo/onboard/examples/directus` (RESULTS.md), as its documentation's Compose file deploys it,
imported with `hydo compose`. A one-shot job makes the data model and two members through the
REST API, and the walk saves tasks and projects in the data studio for 12 steps. Rules judge the
saved items, their revisions, and the data studio's own reads of each list. One new candidate,
posted as directus/directus#28570: after Redis starts again from its periodic snapshot (a crash of Redis alone, or a
power cut), the data studio's lists lack items that Directus acknowledged. Directus purges its
cache after each write but not at a start or at Redis's reconnect
(`api/src/services/items.ts`, `api/src/cache.ts`). Without Redis's snapshot the same schedules
pass. Every acknowledged item and its revision survived 28 blind schedules. Open item 207 has
what is left.
