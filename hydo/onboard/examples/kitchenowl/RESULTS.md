# The KitchenOwl server with SQLite under hydo

KitchenOwl (github.com/TomBursch/kitchenowl) is a self-hosted grocery list and recipe manager. Its
backend is written in Python on Flask and keeps its data in SQLite by default. This example runs
the repository's `docker-compose.yml` (the web front and the backend) in one guest and looks for
bugs that nobody reported.

## The short answers

- **What was found?** No bug. Most failures came from a disk that returns I/O errors or drops
  writes that it acknowledged. Two came from a backward clock step whose effect ends when the
  clock catches up (section "The clock step").
- **Where does the folder come from?** `hydo onboard --auto` wrote it in Milestone 540's run of 36
  apps, with its plan for KitchenOwl's own API. Bug campaign V explored it unchanged.

## The version

KitchenOwl 0.9.1, the newest release (tag `v0.9.1`, `fce44b6`). The images are
`tombursch/kitchenowl-web:latest` and `tombursch/kitchenowl-backend:latest`, pinned in
`hydo-compose.lock.json`. The backend opens SQLite in WAL mode with `synchronous = FULL`
(`backend/app/config.py`, lines 326 to 343).

## The workload and the checks

`hydo/workload/helper_drive.conf` is the plan that `--auto` wrote:

- `hydo-drive init` makes the first user with `POST /api/onboarding`, signs in with
  `POST /api/auth`, and makes one household.
- Each write adds an item to the household with `POST /api/household/<id>/item`.
- The check `writes` reads every acknowledged item back from `/api/item/<id>`.
- `checks/eventually_drive_serves` adds and reads one item after the faults end.

## How to run it

Run these commands in a clone of KitchenOwl at the tag `v0.9.1`, with hydo 0.14.0 installed:

```sh
cp -r <hydo checkout>/hydo/onboard/examples/kitchenowl/hydo hydo
sh hydo/fetch-images.sh
hydo build hydo/hydo.yaml
hydo explore --seeds 1-40
```

## The explorations

All ran on GitHub's KVM runners with the programs of `main` at `0a292bd9b` over the published
hydo 0.14.0. The run without faults acknowledged 33 items and read each one back.

| exploration | failed | the failures |
|---|---|---|
| `--seeds 1-40` | 10 | 6 with `disk=ioerr`; 4 with `disk=lying` |
| `--seeds 41-80 --new-faults` | 10 | 3 with `disk=ioerr`; 5 with `disk=lying`; 2 with a clock step back by 300 s |

`disk=ioerr` makes the data disk return I/O errors (`sqlite3.OperationalError: disk I/O error`,
`database disk image is malformed`). `disk=lying` drops writes that the disk acknowledged. Neither
is a KitchenOwl bug. Power cuts on an honest disk, kills, network faults, and pauses lost nothing.

## The clock step

Seeds 64 (`T=5:-300`) and 65 (`T=19:-300`) step the guest's clock back by 300 s. After the step,
every request with a token made before it answers `422 {"msg":"The token is not yet valid
(iat)"}`: the token's issue time is now in the future. hydo-drive signs in again only after a
`401`, so it keeps the old token, and the check `drive_serves` fails 180 s after the faults end.
Each replay gave the same fingerprint twice (`f8c28a7551f49323`, `330513af0da11b82`).

At the fingerprint epoch 11 (Milestone 553, tentative number), with the re-pinned hydo-drive
(`d2172da5…`) and the programs of the epoch 11's pass over the published 0.15.1 Linux release, a
KVM runner with an AMD EPYC 9V45 explored the seeds 64 and 65 again. Both drew the same
schedules and failed the same way, `422 {"msg":"The token is not yet valid (iat)"}`, and each
replay gave the same fingerprint twice (`82c93d0dcaba276e`, `e0ffdfa1bcfd969d`).

At the fingerprint epoch 12 (Milestone 578, tentative number), with the re-pinned hydo-drive
(`f72e324a…`) and the programs of the epoch 12's pass over the published 0.16.0 Linux release, a
KVM runner with an AMD EPYC 9V74 explored the seeds 64 and 65 again. From the epoch 12 every
fourth seed of the strategy `random` looks for races between requests instead of drawing faults
(`hydo guide races`), so seed 64 drew no clock step and passed (`d799def8139e8c3c`). Seed 65 drew
its schedule of the epoch 11 and failed the same way, and its replay gave the same fingerprint
twice (`b373cdc4e8f3337a`). `--races-every 0` leaves the seeds of races out.

No data is lost, and the effect ends when the clock passes the token's issue time, so this is not
reported.

## Summary

KitchenOwl 0.9.1 (bug campaign V): `hydo/onboard/examples/kitchenowl` (RESULTS.md). The
repository's `docker-compose.yml`, with SQLite in WAL mode. hydo-drive adds items through the
household API and reads each one back. 80 schedules: no bug. A backward clock step makes the
tokens made before it answer `422` until the clock catches up.
