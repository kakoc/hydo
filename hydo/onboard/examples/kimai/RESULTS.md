# Kimai under hydo

Kimai (github.com/kimai/kimai) is a time-tracking app in PHP on Symfony, with MySQL. A user
starts a timer, and Kimai records a timesheet that runs until the user stops it. The setting
`timesheet.active_entries.hard_limit` (default 1) limits how many timers of one user run at once:
a new start stops the oldest running ones. The promise under test is that limit.

## The short answers

- **What was found?** One candidate, not posted (section "Starts at the same moment"). Timer starts
  of one user at the same moment leave several timers running, past the limit of 1.
- **Where does the folder come from?** Bug campaign Y imported `compose/docker-compose.yml` with
  `hydo compose` and wrote the test client `kmc` (`hydo-client/`) by hand.

## The version

Kimai 2.77.0, the newest release (tag `2.77.0`). The images are `kimai/kimai2:2.77.0` (PHP
8.5.14) and `mysql:8.3`, pinned in `hydo-compose.lock.json`. The source was read at the same tag.
`compose/docker-compose.yml` is Kimai's documented Docker Compose setup.

## The workload and the checks

- `first_kmc_init` inserts an API token for the administrator into `kimai2_access_token` and creates one
  customer, one project, and one activity through the API.
- `parallel_driver_start` starts one timer of the administrator (`POST /api/timesheets` without an end).
  Up to four of these commands run at once.
- The check `checks/final_timer_limit` (`kmc check`) reads `GET /api/timesheets/active` and fails
  when more timers run than `activeEntriesHardLimit`. It also fails when an acknowledged start has
  no timesheet.
- `serial/hydo/` is the same setup with one command at a time, as the contrast.

Build the client with `sh build.sh` (Go 1.22 or newer) before `hydo build`. For the contrast, copy
`bin/kmc-amd64` to `serial/bin/` and build `serial/hydo/hydo.yaml`.

## How to run it

Run these commands in a clone of Kimai at the tag `2.77.0`, with hydo 0.15.0 installed:

```sh
cp -r <hydo checkout>/hydo/onboard/examples/kimai/. .
cp -r compose/. .
sh build.sh
sh hydo/fetch-images.sh
hydo build hydo/hydo.yaml
hydo run "disk=none dseed=0 | run N=sqldb-kimai@10-11:delay,20ms,reorder,18% W=ca251a75,p3,q3,r150"
```

## The explorations

All ran on GitHub's KVM runners with the published hydo 0.15.0 Linux release, installed with
`install.sh --no-module`.

| run | result |
|---|---|
| the no-fault schedules `dseed=0`, `1` and `2`, one vCPU, each twice | OK: the requests of one vCPU do not overlap inside Kimai |
| the same with `--vcpus 4`, each twice | OK: 56 starts, 1 running timer |
| `hydo explore --seeds 1-20 --vcpus 4 --turns` | 8 failed: 3 with more than 1 running timer (seeds 13, 15, 20); 4 with `disk=ioerr`; 1 with `disk=lying` |
| the contrast `serial/`, `dseed=0`, `1` and `2`, one and four vCPUs, each twice | OK: 20 starts, 1 running timer |

`--turns` draws the length of each vCPU's turn, so the requests interleave in other places.
`disk=ioerr` makes the data disk return I/O errors, and `disk=lying` drops writes that the disk
acknowledged. Neither is a Kimai bug.

## Starts at the same moment

**The runs.** Each schedule ran twice, with one vCPU, and gave the same fingerprint both times:

| schedule | result | fingerprint |
|---|---|---|
| `disk=none dseed=0 \| run N=sqldb-kimai@10-11:delay,20ms,reorder,18% W=ca251a75,p3,q3,r150` (seed 15) | 44 acknowledged starts, 3 timers running, limit 1 | `a7ae15208e428334` |
| `disk=none dseed=0 \| run K=kimai@14+4 P=sqldb@8~252:4834 T=4:-86400 W=6311ab23,p4,q2,r300` (seed 13) | 7 acknowledged starts, 2 timers running | `55baea76b239c3c9` |
| `serial/`: `disk=none dseed=0 \| run` | OK, 1 timer running | `399b1499e7b8181e` |

Seed 15 has no fault that stops a service: a delay of 20 ms between Kimai and MySQL for one step
keeps two starts' transactions open at the same time.

**Why it fails.** `TimesheetService::saveNewTimesheet` (`src/Timesheet/TimesheetService.php`,
lines 127 to 147) saves the new running timesheet and calls `stopActiveEntries` in the same
transaction. `stopActiveEntries` (lines 295 to 317) reads the user's active entries without a
lock. Under MySQL's `REPEATABLE READ`, two concurrent starts do not see each other's new row, so
each stops the old timer and keeps its own.

**Outside hydo.** `native/probe.sh` runs the Compose setup on Docker. On a GitHub runner, 8 starts
at once left 2, 1, 6, 3 and 6 timers running in five rounds. 8 starts one after the other left 1
timer each time.

**Related.** kimai/kimai#6168 is the same pattern for the rule against overlapping records.
