# Mealie under hydo: the recipe manager with SQLite

Mealie (github.com/mealie-recipes/mealie) keeps recipes, meal plans and shopping lists for a
household. Its API is written in Python with FastAPI and stores everything in SQLite or
PostgreSQL. This example runs Mealie with SQLite as the Compose file of its SQLite installation
guide deploys it, in one guest of the Mac engine, and looks for bugs that nobody reported.

## The short answers

- **What was found?** Nothing. No candidate.
- **What held?** Every acknowledged recipe save, edit and delete, and every acknowledged addition
  to a shopping list, under kills, graceful stops, pauses, network faults, power cuts and clock
  steps, and under two additions of the same item at the same moment (section "The
  explorations").
- **How far did `hydo onboard --auto` get?** Step 4 of 5, in two runs and 9 minutes. The first
  stopped because the root did not fit in the guest's RAM. After a person raised
  `guest.ram_mib`, its plan wrote to a route without the prefixes that serve it (section "How far
  `hydo onboard --auto` got").
- **What did hydo lack?** The prefixes of FastAPI's routers, and a client that signs in with a
  form (section "What hydo lacked").

## The version

Mealie 3.33.0, the newest release, from the image `ghcr.io/mealie-recipes/mealie:v3.33.0`
(linux/arm64 `sha256:0432db0198fe6515570758c7bd91bcccd65f66d7c2e4edab081c162944e2c0f7`). The
source was read at the tag `v3.33.0` (`4392281`) and on `mealie-next` at `72f18bc` (2026-12-17).
Mealie keeps SQLite's default journal unless `SQLITE_MIGRATE_JOURNAL_WAL` is set
(`mealie/db/db_setup.py`), so its commits are synced.

## The promises

- A recipe that the API acknowledged is there with its last acknowledged description, and an
  acknowledged delete stays.
- An item added to a shopping list that already holds it (the same food, or the same note without
  a food) merges into that row, and the row's quantity counts every addition
  (`mealie/services/household_services/shopping_lists.py`, `bulk_create_items`).

## The workload

The test client `mlc` (`client/`, Go, standard library only) signs in as Mealie's default admin
(`/api/auth/token`, a form) and makes the shopping list `hydo`.

- `parallel_driver_recipe`: one recipe, saved, its description edited once or twice, and in one
  command of four deleted.
- `parallel_driver_shop`: one to three additions of one unit of one of three items that all
  commands share, one at a time.
- `parallel_driver_pair`: two additions of one unit of one shared item at the same moment, as two
  members of a household add the same thing from two phones. The explorations below ran before
  this command was added.

## The checks

- `writes` (a messages check with `acked_outcome`): `mlc readback` reads each recipe by its slug
  and judges each write.
- `final_quantities`: each item is one row, and its quantity is at least the number of
  acknowledged additions and at most that plus the additions of unknown outcome.
- `eventually_serves`: within 300 s of the heal, a new recipe is saved and read back.

## Without faults

`disk=none | run` passed: 46 commands, every recipe write read back, the 3 items agree with
their additions (`fp=24e511250ff4edf3`). With `parallel_driver_pair` it passed twice with 38
paired additions (`fp=458532bdce568a0e`).

## What was found

Nothing. Two leads did not hold:

- Campaign K's cause, SQLite in WAL mode with `synchronous = NORMAL`, is not Mealie's default. 7
  power cuts lost no acknowledged write.
- `bulk_create_items` reads the list's items and then writes the merged quantity in a later
  statement. Two additions at once could lose one. 76 paired additions in two runs all counted.

## The explorations

`hydo explore --seeds 1-20 --strategy process --no-shrink` took 891 s with one worker. All 20
schedules passed. They held 14 kills (5 of them graceful stops), 17 pauses, 9 network faults, 4
one-way faults, 7 power cuts and 16 clock steps.

## How far `hydo onboard --auto` got

`hydo onboard --auto` ran in a copy of the tag `v3.33.0` with the Compose file of the SQLite
installation guide as `compose.yaml` (the repository's `docker/docker-compose.yml` builds the
image from source):

| run | step | what happened | time |
|---|---|---|---|
| 1 | 1, the client | The route scan chose `POST /api-tokens` (`mealie/routes/users/api_tokens.py:22`), with a guessed body. | under 1 s |
| 1 | 2, the images | The image was fetched by digest. | 20 s |
| 1 | 3, the build | The build warned that the root needs `guest.ram_mib: 3072` or more, and kept 1280. | 114 s |
| 1 | 4, the run without faults | `ERROR the root does not fit in guest RAM`. | 122 s |
| 2, with `ram_mib: 3072` | 3 and 4 | The trial write got `405`: the route is served at `/api/users/api-tokens`, and the web app's catch-all route answered the path without the prefixes. `ERROR provision failed`. | 117 s and 173 s |

The two runs took 259 s and 290 s. With the prefixes, the route makes an API token for the
signed-in user: it writes no recipe.

## What hydo lacked

- `--auto` does not apply the build's own advice for `guest.ram_mib` on the Mac.
- The route scan reads FastAPI routes without the prefix of their `APIRouter` (`/users`) and of
  the router that includes it (`/api`, `mealie/routes/__init__.py:20`).
- The scan chose a route of the account's settings; the routes that write recipes and shopping
  lists need a signed-in user.
- `hydo-drive`'s plan cannot sign in with a form (`application/x-www-form-urlencoded`).

## Summary

Mealie 3.33.0 (Milestone 442, tentative number): `hydo/onboard/examples/mealie` (RESULTS.md).
One container with SQLite, as the SQLite installation guide's Compose file runs it, on the Mac
engine. A Go client saves, edits and deletes recipes and adds shared items to a shopping list,
one at a time and two at once; the checks read every recipe back and count each item's
quantity. No candidate: 20 schedules of the process strategy, with 7 power cuts, and 76 paired
additions held. Open item 244 has what `hydo onboard --auto` lacked.
