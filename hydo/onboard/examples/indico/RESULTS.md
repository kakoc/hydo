# Registration limits under hydo

Indico (github.com/indico/indico) is an event management system in Python (Flask) with PostgreSQL,
Redis, and Celery. A registration form can have a maximum number of registrations. This example
runs the web server, Celery, Redis, and PostgreSQL in one guest. The promise under test: a
registration form takes no more registrations than its limit.

## The short answers

- **What was found?** Registrations that arrive at the same moment pass the limit. The first run
  without faults stores 4 or 5 registrations in each of 20 forms limited to 3. On Docker without
  hydo, 30 registrations at once give 11 and 12 registrations for a limit of 10.
- **Is it a bug?** Yes. One registration after another stops at the limit. Indico refuses the
  others with the message `You cannot register for this event`.
- **Where does the folder come from?** Bug campaign AB wrote it by hand: `hydo compose` imports
  `compose/docker-compose.yml`, and `mkhydo.py` adds the client and the checks of `hydo/tail.yaml`.

## The version

Indico v3.3.15, the published image `getindico/indico:3.3.15` (uWSGI with 4 processes), with
`redis:7` and `postgres:15-bookworm`. The Compose file is `indico-prod/docker-compose.yml` of the
repository `indico/indico-containers`. It leaves out nginx and Celery beat. Flask serves the static files
on port 59999. The services have names without dashes, because `hydo compose` renames
`api-worker` to `api_worker`.

`compose/indico.conf` sets `DEBUG = True`. With it, Indico accepts `@example.com` addresses
without a DNS lookup (`indico/util/string.py`, `validate_email_verbose`). The guest has no DNS.

## The workload and the checks

- `first_inc_setup` runs `native/setup.py` with Indico's Python in the web container. It creates
  a meeting with 20 registration forms. Each form takes at most 3 registrations, and guests need
  no CAPTCHA (`require_captcha=False`).
- `parallel_driver_register` lets 6 guests open one form and then send it at once
  (`POST /event/<event>/registrations/<form>/` with the session's CSRF token).
- `checks/final_limits` counts the registrations of each form in PostgreSQL. `inc check` fails when
  a form holds or acknowledged more than 3.
- `serial/hydo/` is the same setup with the guests one after the other, as the contrast.

## How to run it

Run these commands in a clone of Indico at the tag `v3.3.15`, with hydo 0.16.0 and Docker:

```sh
cp -r <hydo checkout>/hydo/onboard/examples/indico/. .
cp -r compose/. .
sh build.sh
sh hydo/fetch-images.sh
hydo build hydo/hydo.yaml
hydo run "disk=none dseed=1 | run"
```

For the contrast, run `cp -r serial/hydo/. hydo/` before `hydo build`.

## The runs

All ran on GitHub's KVM runners with the published hydo 0.16.0 Linux release, installed with
`install.sh --no-module`.

| schedule | verdict | fingerprint |
|---|---|---|
| `disk=none dseed=1 \| run` | VIOLATION: all 20 forms over the limit of 3 | `4d220b4f5c43387e` (three times) |
| `disk=none dseed=2 \| run` | VIOLATION: forms over the limit of 3 | `97a5fb272f7e0967` (twice) |
| `disk=none dseed=1 \| run` with `--vcpus 4` | VIOLATION: forms over the limit of 3 | `41c437c46006bf72` (twice) |
| `serial/`: `disk=none dseed=1 \| run` | OK | `f080ad12194075fb` (three times) |
| `serial/`: `disk=none dseed=2 \| run` | OK | `75401c30c4b1e1e2` (twice) |

An exploration of seeds 1 to 40 used an earlier client. It found the same violation in every seed
without a disk fault and in every power cut on an honest disk. In seeds 1, 8, 9, 19, 29, and 34
the disk returned I/O errors, and in seeds 7, 24, 31, and 32 it lost synced writes. These disks
stopped PostgreSQL or emptied the check's counts, which is expected under such faults.

## The cause

1. `_can_register` (`indico/modules/events/registration/controllers/display.py`, lines 406 to 415)
   returns False when `self.regform.limit_reached`.
2. `limit_reached` (`indico/modules/events/registration/models/forms.py`, lines 509 to 510)
   compares `active_registration_count` with `registration_limit`.
3. `_process_POST` (`display.py`, lines 417 to 423) then calls `create_registration`
   (`indico/modules/events/registration/util.py`, line 441). The registration is flushed at line
   484 and committed at the end of the request.
4. No lock covers steps 1 to 3, so requests in different uWSGI processes all pass step 1.

## Without hydo

`native/probe.sh` starts the Compose setup on Docker, runs `native/setup.py` for one form with a
limit of 10, and registers guests. On a GitHub `ubuntu-24.04` runner:

```text
14 registrations one after another:  10 x 200, then 418 "You cannot register for this event"; 10 stored
30 at once (round 1):                11 stored
30 at once (round 2):                12 stored
```
