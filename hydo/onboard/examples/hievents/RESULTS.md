# An event and ticketing server with PostgreSQL under hydo

Hi Events (`github.com/HiEventsDev/Hi.Events`) is a self-hosted event and ticketing platform. Its
backend is written in PHP on Laravel and keeps its data in PostgreSQL, with Redis for its queues.
This example runs the repository's `docker/all-in-one/docker-compose.yml` in one guest and looks
for bugs that nobody reported.

## The short answers

- **What was found?** No bug. Every failure came from a disk that returns I/O errors or drops
  writes that it acknowledged.
- **Where does the folder come from?** `hydo onboard --auto` imported the Compose file in
  Milestone 540's run of 36 apps. Its plan wrote only to Redis. Bug campaign V replaced that plan
  with events through the API of the app, and fixed two values of the import (section "Two fixes
  of the import").

## The version

Hi Events 2.2.0, the newest release (tag `v2.2.0`, `6ec8a79`). `fetch-images.sh` builds the image
`all-in-one-all-in-one` from the tag's `Dockerfile.all-in-one`. The other images are
`postgres:17-alpine` and `redis:7-alpine`.

## The workload and the checks

- `hydo-drive init` registers the first account with `POST /api/auth/register`, signs in with
  `POST /api/auth/login` (the header `X-Auth-Token`), and makes one organizer.
- Each write creates an event with `POST /api/events`.
- The check `writes` reads every acknowledged event back from `/api/events/<id>`.
- `checks/eventually_drive_serves` creates and reads one event after the faults end.

## Two fixes of the import

- **A writable root.** The image's `startup.sh` runs `chown -R www-data:www-data /app/backend`,
  and Laravel writes to `storage/`. On hydo's read-only root nginx never answered on port 80.
  `writable: overlay` gives the service a writable layer, as Docker does.
- **The form of `APP_KEY`.** `docker/all-in-one/README.md` makes the key with
  `echo base64:$(openssl rand -base64 32)`. The import gave a base64 value without `base64:`, and
  Laravel answered every request with `500` (`Unsupported cipher or incorrect key length`).

The run without faults of `--auto` passed in Milestone 540 although the web service never
answered, because its readiness probe is `php-fpm-healthcheck` and its only resource was Redis.

## How to run it

Run these commands in a clone of the repository at the tag `v2.2.0`, with hydo 0.14.0 installed:

```sh
cp -r <hydo checkout>/hydo/onboard/examples/hievents/hydo hydo
HYDO_ACCEPT_REBUILD=1 sh hydo/fetch-images.sh
hydo build hydo/hydo.yaml
hydo explore --seeds 1-40
```

## The explorations

All ran on GitHub's KVM runners with the programs of `main` at `0a292bd9b` over the published
hydo 0.14.0. The run without faults acknowledged 33 events and read each one back.

| exploration | failed | the failures |
|---|---|---|
| `--seeds 1-40` | 8 | 6 with `disk=ioerr`; 2 with `disk=lying` |
| `--seeds 41-80 --new-faults` | 7 | 3 with `disk=ioerr`; 4 with `disk=lying` |

`disk=ioerr` makes the data disk return I/O errors: PostgreSQL stops on them and cannot start
again. `disk=lying` drops writes that the disk acknowledged. Neither is a Hi Events bug. Power
cuts on an honest disk, kills, network faults, pauses, and clock steps lost nothing.

## Summary

Hi Events 2.2.0 (bug campaign V): `hydo/onboard/examples/hievents` (RESULTS.md). The all-in-one
image built from the tag, PostgreSQL, and Redis. hydo-drive creates events through the API
and reads each one back. 80 schedules: no bug; every failure had a failing or lying disk.
