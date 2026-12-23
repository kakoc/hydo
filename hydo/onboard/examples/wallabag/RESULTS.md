# The wallabag server with SQLite under hydo

wallabag (github.com/wallabag/wallabag) is a self-hosted server that saves web pages to read
later. It is written in PHP and uses Symfony and Doctrine. Its REST API saves a page with
`POST /api/entries` and stars an entry with `PATCH /api/entries/{id}`. This example runs wallabag
with its SQLite database and Redis in one guest, and looks for bugs that nobody reported.

## The short answers

- **What was found?** One candidate, not posted. A power cut rolls back the last write that the
  API answered `200` for (section "The power cut").
- **Where does the folder come from?** Milestone 509's skill route wrote it on the Mac engine.
  Bug campaign T explored it on KVM with the published hydo 0.14.0.

## The version

wallabag 2.6.19, the newest release, built from the tag `2.6.19` (`c9c8bac`). The source was read
at the same tag.

## The image

The Compose file of the repository runs wallabag from a mounted source tree and fetches its
dependencies when it starts. `hydo/app-image/Dockerfile` builds one image instead:

- PHP 8.1 on Debian bookworm, with the extensions of `docker/php`.
- The parameters of `docker/php/config/parameters.yml`, which default to `pdo_sqlite` and
  `data/db/wallabag.sqlite`.
- `wallabag:install` at build time, with the user `wallabag` and one API client.

The build argument `SQLITE_SYNC` runs `PRAGMA synchronous = <value>` on every SQLite connection
that Doctrine opens. It is empty by default.

## The workload and the checks

- `parallel_driver_save` saves a page with a unique URL through `POST /api/entries`.
- `parallel_driver_star` saves a page and stars it with `PATCH /api/entries/{id}`.
- `final_acked_entries` reads every acknowledged page and star back through the API.
- `final_database_integrity` runs SQLite's `integrity_check`.
- `eventually_accepts_writes` saves a page after the faults end.

## How to run it

Run these commands in a clone of wallabag at the tag `2.6.19`, with hydo 0.14.0 installed:

```sh
cp -r <hydo checkout>/hydo/onboard/examples/wallabag/hydo hydo
docker build -f hydo/app-image/Dockerfile -t hydo/wallabag:2.6.19 .
HYDO_ACCEPT_REBUILD=1 sh hydo/fetch-images.sh
hydo build hydo/hydo.yaml
hydo run "disk=cut | run C=12"
```

`fetch-images.sh` saves the image from the local Docker. `HYDO_ACCEPT_REBUILD=1` accepts an image
whose bytes differ from the pin in `hydo-compose.lock.json`.

## The explorations

Both ran on GitHub's KVM runners with hydo 0.14.0.

| exploration | failed | the failures |
|---|---|---|
| `--seeds 1-40` | 21 | 9 power cuts, each with one write lost; 6 with `disk=ioerr`; 6 with `disk=lying` |
| `--seeds 41-80 --new-faults` | 19 | 10 power cuts, each with one write lost; 4 with `disk=ioerr`; 5 with `disk=lying` |

`disk=ioerr` makes the data disk return I/O errors, and `disk=lying` drops writes that the disk
acknowledged. Both break SQLite, and neither is a wallabag bug.

## The power cut

**The exploration.** Each of the 19 schedules with a power cut on an honest disk lost one write,
the last one acknowledged before the cut. Pauses, clock steps, kills and network faults without a
power cut lost nothing. Seed 22 (`disk=cut dseed=0 | run C=11`) lost the star
`s14` of 15 acknowledged writes. Each replay gave the same fingerprint twice.

**The cause.** wallabag sets no SQLite pragma: a search of the tag for `synchronous` and
`journal_mode` finds none. SQLite then runs in its rollback-journal mode (`DELETE`) with
`synchronous = FULL`. A commit in this mode ends when SQLite deletes `wallabag.sqlite-journal`.
SQLite syncs the folder after that delete only with `synchronous = EXTRA`. A power cut before
ext4 writes the delete brings the journal back. SQLite then rolls the committed transaction back
when wallabag opens the database.

**The setting that matters.** The same schedules ran with the database in WAL mode, and with
`SQLITE_SYNC=EXTRA`:

| image | schedules that lost a write |
|---|---|
| the default | 19 of 19 in the explorations |
| the database in WAL mode (`synchronous = FULL`) | 0 of 3 |
| `SQLITE_SYNC=EXTRA` | 0 of 5 |

**A plain power cut.** `disk=cut | run C=<n>` cuts the power before step `<n>`, with no other
fault. The steps of "How to run it" ran on a KVM runner with an Intel CPU, each schedule twice:

| schedule | the default image | `SQLITE_SYNC=EXTRA` |
|---|---|---|
| `C=6` | `e10` lost of 11, `fp=a37a85dad695f04e` | 0 lost of 11, `fp=e370d582b63036ab` |
| `C=8` | `s13` lost of 14, `fp=abafb2441eda8e57` | 0 lost of 14, `fp=19269499ebae6cd2` |
| `C=10` | `s15` lost of 16, `fp=ebdfa10a69e3a190` | 0 lost of 16, `fp=1490e81ddc7ac322` |
| `C=12` | `s19` lost of 20, `fp=3102fa80ef3f4136` | 0 lost of 20, `fp=e161aa7961ec7777` |
| `C=14` | `e22` lost of 23, `fp=c067f917fdf4a034` | 0 lost of 23, `fp=5e37650b032bfdbe` |
| `C=16` | `s26` lost of 27, `fp=4f8b261249f39c88` | 0 lost of 27, `fp=62ac18c23a45b7f8` |
| `C=18` | `e29` lost of 30, `fp=d8411a4cda154bc2` | 0 lost of 30, `fp=fe2d0551f6919dc8` |

A lost `e<n>` is a saved page that `GET /api/entries/exists.json` no longer finds. A lost `s<n>`
is a star that is gone from the starred list. The fingerprints depend on the image that
`docker build` makes.

`hydo/regressions/power-cut-rolls-back-last-write.schedule` saves the schedule
`disk=cut | run C=12`.

## Summary

wallabag 2.6.19 (bug campaign T): `hydo/onboard/examples/wallabag` (RESULTS.md). One image with
SQLite, built from the tag, and Redis. A shell client saves and stars pages through the REST API,
and the checks read every write back. One candidate, not posted:

- New: a power cut rolls back the last acknowledged write. SQLite's rollback journal with
  `synchronous = FULL` does not sync the delete of the journal that ends a commit (`C=12`;
  `synchronous = EXTRA` passes).
