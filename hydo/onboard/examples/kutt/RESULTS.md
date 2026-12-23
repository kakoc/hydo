# Kutt with SQLite under hydo

Kutt (github.com/thedevs-network/kutt) is a self-hosted URL shortener. It is written in
JavaScript on Express and keeps its data in SQLite by default (`better-sqlite3` through Knex).
This example runs Kutt's own `docker-compose.yml`, whose image Docker builds from the tag, in one
guest, and looks for bugs that nobody reported.

## The short answers

- **What was found?** No bug. Every failure came from a disk that returns I/O errors or drops
  writes that it acknowledged.
- **Where does the folder come from?** `hydo onboard --auto` imported the Compose file in
  Milestone 540's run of 36 apps, and its guessed write route failed. Bug campaign V wrote the
  plan by hand.

## The version

Kutt 3.2.7, the newest release (tag `v3.2.7`). `fetch-images.sh` builds the image from the
tag's `Dockerfile` (`after-app-server`, the name that the import gave). The source was read at
the same tag.

## The workload and the checks

- Each write shortens one URL with `POST /api/v2/links` (`{"target": "https://example.com/<v>"}`)
  as an anonymous user. `hydo.yaml` sets `DISALLOW_ANONYMOUS_LINKS: "false"` for this: the API
  reads its session only from a cookie, which the JSON sign-in does not set.
- The check `writes` reads every acknowledged link back from `/<address>+`, which answers
  `{"target": ...}`.
- `checks/eventually_drive_serves` shortens and reads one URL after the faults end.

Kutt sets no SQLite pragma, so SQLite runs in its rollback-journal mode with
`synchronous = FULL`. In 9 schedules with a power cut on an honest disk, no acknowledged link was
lost.

## How to run it

Run these commands in a clone of Kutt at the tag `v3.2.7`, with hydo 0.14.0 installed:

```sh
cp -r <hydo checkout>/hydo/onboard/examples/kutt/hydo hydo
HYDO_ACCEPT_REBUILD=1 sh hydo/fetch-images.sh
hydo build hydo/hydo.yaml
hydo explore --seeds 1-40
```

## The explorations

All ran on GitHub's KVM runners with the programs of `main` at `0a292bd9b` over the published
hydo 0.14.0. The run without faults acknowledged 33 links and read each one back.

| exploration | failed | the failures |
|---|---|---|
| `--seeds 1-40` | 7 | 6 with `disk=ioerr`; 1 with `disk=lying` |
| `--seeds 41-80 --new-faults` | 6 | 3 with `disk=ioerr`; 3 with `disk=lying` |

`disk=ioerr` makes the data disk return I/O errors, and then Kutt cannot open its database
(`SqliteError: unable to open database file`). `disk=lying` drops writes that the disk
acknowledged. Neither is a Kutt bug. Power cuts, kills, network faults, pauses, and clock steps
(back by up to 30 days) lost nothing.

## Summary

Kutt 3.2.7 (bug campaign V): `hydo/onboard/examples/kutt` (RESULTS.md). The image built from the
tag, with SQLite. hydo-drive shortens URLs through `POST /api/v2/links` and reads each one back.
80 schedules: no bug; every failure had a failing or lying disk.
