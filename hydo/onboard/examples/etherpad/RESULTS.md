# Etherpad with PostgreSQL under hydo

Etherpad (github.com/ether/etherpad) is a self-hosted editor for documents that people write
together. It is written in TypeScript on Node.js and keeps its pads in a database through
ueberDB. This example runs the repository's `docker-compose.yml` (Etherpad and PostgreSQL 15) in
one guest and looks for bugs that nobody reported.

## The short answers

- **What was found?** No bug. Every failure came from a disk that returns I/O errors or drops
  writes that it acknowledged.
- **Where does the folder come from?** `hydo onboard --auto` imported `compose/docker-compose.yml`
  in bug campaign W. Its plan guessed a route that is no write of the app and drove PostgreSQL
  with hydo-sql. The campaign replaced the plan with pads written through Etherpad's HTTP API.

## The version

Etherpad 3.3.30, the newest release (tag `v3.3.30`). The images are `etherpad/etherpad:3.3.30` and
`postgres:15-alpine`, pinned in `hydo-compose.lock.json`. `compose/docker-compose.yml` is the
repository's file at the tag with these changes:

- the image pinned to `3.3.30` instead of `latest`;
- test values for the variables that the file requires;
- `AUTHENTICATION_METHOD: apikey` and the API key in `compose/APIKEY.txt`, the HTTP API's
  documented key authentication.

## The workload and the checks

- Each write creates one pad with its text (`POST /api/1/createPad`).
- The check `writes` reads every acknowledged pad's text back with `GET /api/1/getText`.
- `checks/eventually_drive_serves` creates and reads one pad after the faults end.

## How to run it

Run these commands in a clone of Etherpad at the tag `v3.3.30`, with hydo 0.15.0 installed:

```sh
cp -r <hydo checkout>/hydo/onboard/examples/etherpad/compose/. .
cp -r <hydo checkout>/hydo/onboard/examples/etherpad/hydo hydo
sh hydo/fetch-images.sh
hydo build hydo/hydo.yaml
hydo explore --seeds 1-40
```

## The explorations

All ran on GitHub's KVM runners with the published hydo 0.15.0 Linux release, installed with
`install.sh --no-module`.

| exploration | failed | the failures |
|---|---|---|
| `--seeds 1-40` | 8 | 6 with `disk=ioerr`; 2 with `disk=lying` |
| `--seeds 41-80 --new-faults` | 3 | 3 with `disk=ioerr` |

`disk=ioerr` makes the data disk return I/O errors, and PostgreSQL stops on them as it is
designed to. `disk=lying` drops writes that the disk acknowledged. Neither is an Etherpad bug.
Every power cut on an honest disk, every kill, pause, clock step, and network fault passed.
In ueberdb2 6.1.21, `set` waits for its buffered write to reach the database before the API answers.

## Gaps of hydo that this example showed

- `hydo onboard --auto` does not know the HTTP API's key authentication (`APIKEY.txt` and
  `AUTHENTICATION_METHOD`). Its plan guessed `POST /jserror` (`src/node/hooks/express/apicalls.ts`,
  line 53), a route that logs errors of the browser.
