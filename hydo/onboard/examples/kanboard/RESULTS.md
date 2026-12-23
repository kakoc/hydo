# Kanboard with PostgreSQL under hydo

Kanboard (github.com/kanboard/kanboard) is a self-hosted Kanban board. It is written in PHP and
keeps its data in SQLite, MySQL, or PostgreSQL. This example runs the repository's
`docker-compose.postgres.yml` in one guest and looks for bugs that nobody reported.

## The short answers

- **What was found?** No bug. Every failure came from a disk that returns I/O errors or drops
  writes that it acknowledged.
- **Where does the folder come from?** `hydo onboard --auto` imported the Compose file in
  Milestone 540's run of 36 apps. Its plan wrote only to PostgreSQL through hydo-sql. Bug campaign
  V replaced that plan with tasks through Kanboard's own API.

## The version

Kanboard 1.2.60, the newest release (tag `v1.2.60`, `07779a0`). The images are
`kanboard/kanboard:latest` and `postgres:latest` (PostgreSQL 18), pinned in
`hydo-compose.lock.json`. The app runs with `writable: overlay`, because its start writes to its
root.

## The workload and the checks

- `hydo-drive init` makes one project with the JSON-RPC method `createProject`, signed in as the
  default administrator (`admin`, HTTP Basic).
- Each write creates a task in it with `createTask`.
- The check `writes` reads every acknowledged task back with `getTask`.
- `checks/eventually_drive_serves` creates and reads one task after the faults end.

## How to run it

Run these commands in a clone of Kanboard at the tag `v1.2.60`, with hydo 0.14.0 installed:

```sh
cp -r <hydo checkout>/hydo/onboard/examples/kanboard/hydo hydo
sh hydo/fetch-images.sh
hydo build hydo/hydo.yaml
hydo explore --seeds 1-40
```

## The explorations

All ran on GitHub's KVM runners with the programs of `main` at `0a292bd9b` over the published
hydo 0.14.0. The run without faults acknowledged 33 tasks and read each one back.

| exploration | failed | the failures |
|---|---|---|
| `--seeds 1-40` | 6 | 6 with `disk=ioerr` |
| `--seeds 41-80 --new-faults` | 5 | 3 with `disk=ioerr`; 2 with `disk=lying` |

`disk=ioerr` makes the data disk return I/O errors: PostgreSQL stops with `PANIC: could not
fsync file`, as it is designed to, and cannot start again. `disk=lying` drops writes that the
disk acknowledged. Neither is a Kanboard bug. Power cuts, kills, network faults, pauses, and
clock steps lost nothing.

## Summary

Kanboard 1.2.60 (bug campaign V): `hydo/onboard/examples/kanboard` (RESULTS.md). The repository's
`docker-compose.postgres.yml`. hydo-drive creates tasks through the JSON-RPC API and reads each
one back. 80 schedules: no bug; every failure had a failing or lying disk.
