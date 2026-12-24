# Grist under hydo

Grist (github.com/gristlabs/grist-core) is a spreadsheet and database app in TypeScript and Python.
It keeps each document in its own SQLite file under `/persist/docs`. This example runs its Docker
image in one guest with the README's single-user settings and looks for bugs that nobody reported.

## The short answers

- **What was found?** One candidate, not posted (section "The power cut"). With the default
  `GRIST_SQLITE_MODE`, a power cut loses the records that the REST API answered `200` for in the
  seconds before it. With `GRIST_SQLITE_MODE=sync` nothing is lost.
- **Where does the folder come from?** `hydo onboard --auto` imported `compose/docker-compose.yml`
  in bug campaign X. Its plan guessed `POST /api/log`, which the app refused, so the campaign wrote
  the plan of `hydo/workload/helper_drive.conf` by hand.

## The version

Grist 1.7.23, the newest release (tag `v1.7.23`). The image is `gristlabs/grist:1.7.23`, pinned in
`hydo-compose.lock.json`. The source was read at the same tag. `compose/docker-compose.yml` is the
repository's simplest Compose example (`docker-compose-examples/grist-local-testing`) with two
settings from the README: `GRIST_IN_SERVICE=true` skips Quick setup, and `GRIST_DEFAULT_EMAIL`
names the one user.

`sync/` is the same setup with `GRIST_SQLITE_MODE: sync` in both files.

## The workload and the checks

- `hydo-drive init` signs in through `GET /login`, which sets the session of the default user, and
  makes one document with a table `Items`.
- Each write adds one record with `POST /api/docs/{doc}/tables/Items/records`.
- The check `writes` reads every acknowledged record back through the document's SQL endpoint.
- `checks/eventually_drive_serves` adds and reads one record after the faults end.

## How to run it

Run these commands in a clone of Grist at the tag `v1.7.23`, with hydo 0.15.0 installed:

```sh
cp -r <hydo checkout>/hydo/onboard/examples/grist/compose/. .
cp -r <hydo checkout>/hydo/onboard/examples/grist/hydo hydo
sh hydo/fetch-images.sh
hydo build hydo/hydo.yaml
hydo run "disk=cut | run C=10"
```

For the contrast, copy `sync/compose/.` and `sync/hydo` instead.

## The explorations

All ran on GitHub's KVM runners with the published hydo 0.15.0 Linux release, installed with
`install.sh --no-module`.

| exploration | failed | the failures |
|---|---|---|
| `--seeds 1-40` | 19 | 7 power cuts with acknowledged records lost; 6 with `disk=ioerr`; 6 with `disk=lying` |
| `--seeds 41-80 --new-faults` | 17 | 8 power cuts with acknowledged records lost; 3 with `disk=ioerr`; 6 with `disk=lying` |

`disk=ioerr` makes the data disk return I/O errors, and `disk=lying` drops writes that the disk
acknowledged. Neither is a Grist bug. Of the 19 power cuts on an honest disk, 15 lost records, most
of them every record of the run. Two of the other 4 came before any acknowledged record, and two
(seeds 55 and 76) kept their 10 and 13 records. Kills, pauses, clock steps, and network faults
without a power cut lost nothing.

## The power cut

**The runs.** Each schedule ran twice and gave the same fingerprint both times:

| folder | schedule | result | fingerprint |
|---|---|---|---|
| `hydo` | `disk=cut \| run C=10` | 16 of 16 judged records lost | `6c1fc30e758a2f6a` |
| `hydo` | `disk=cut \| run C=15` | 25 of 25 judged records lost | `ca9e2b4991150e14` |
| `hydo` | `disk=none \| run K=grist@10+1` (a kill at the same step) | OK | `ad16c3436c83999f` |
| `sync/hydo` | `disk=cut \| run C=10` | OK, 15 of 15 kept | `fb4b1799524947d5` |
| `sync/hydo` | `disk=cut \| run C=15` | OK, 25 of 25 kept | `adaad228311d138a` |

**What is on the disk.** After the power cut, `hydo inspect` read the document with Python's
`sqlite3` inside the service. `pragma integrity_check` says `ok`, the journal mode is `delete`, and
the table `Items` has only its rows from before the run. After the kill it has all 33 rows.

**The cause.** `getSqliteMode()` (`app/server/lib/DocStorage.ts`, lines 76 to 83) defaults
`GRIST_SQLITE_MODE` to `nosync`, and the document's settings then run `PRAGMA synchronous = OFF;`
(line 752). SQLite then never calls `fsync`. A change that the API answered is only in the page
cache until the kernel writes it out, and a power cut before that loses it. The README lists the
default, but not that it can lose saved data.

**Without hydo.** `native/power-cut-copy.sh` ran on a GitHub `ubuntu-24.04` runner. It ran the
image with `/persist` on an ext4 loop device, made a document with a table, and ran `sync`. Then
it added 5 records, each answered `200`. In a copy of the device's file made at once, `Items` had
no rows. A copy made after `sync` had all 5. With `power-cut-copy.sh sync` the copy made at once
had all 5 too.

**Duplicates.** A search of Grist's issues for `synchronous`, `nosync`, `fsync`, `power loss`,
`power outage`, `data loss`, `corrupt` and `SQLITE_MODE` on 2026-12-24 found no report of this.
Issue 2846 is about a stale journal next to a document fetched from S3. The draft of the report is
`~/.claude/voice/drafts/20261224-grist-power-cut-loses-records.md` on the lead's machine.

## Gaps of hydo that this example showed

- The plan of `hydo onboard --auto` guessed `POST /api/log` (`app/server/lib/FlexServer.ts`, line
  1149), an endpoint for the browser's log lines. Grist's REST API for records is documented in its
  help center, not in the repository, so the scan did not find it.
- The minimal login sets the session only through `GET /login`. Without it every API call is
  anonymous, and `GET /api/orgs` answers an empty list.
