# Pretix under hydo

Pretix (github.com/pretix/pretix) is a ticket shop in Python on Django. It stores its data in PostgreSQL and uses Redis.
Its REST API creates orders, and an order of a ticket counts against the ticket's quota. The API
supports the header `X-Idempotency-Key`: the documentation says that a client can retry a request
with the same key safely, and that answers 409 are meant to be retried. The promises under test
are the quota, the key, and every acknowledged order.

## The short answers

- **What was found?** One candidate, not posted (section "A key that stays locked"). When the
  worker that handles a request with a key dies before the request ends, the key stays locked for
  24 to 36 hours, and every retry answers 409.
- **Where does the folder come from?** Bug campaign Z imported `compose/docker-compose.yml` with
  `hydo compose` and wrote the test client `pxc` (`hydo-client/`) by hand.

## The version

Pretix 2026.10.2, the newest release (tag `v2026.10.2`). The images are
`pretix/standalone:2026.10.2` (its `all` mode: nginx, gunicorn and a Celery worker),
`postgres:16` and `redis:7-alpine`, pinned in `hydo-compose.lock.json`. The source was read at the
same tag. `compose/docker-compose.yml` is the documented small Docker setup, with the settings of
`pretix.cfg` as `PRETIX_<SECTION>_<KEY>` variables.

## The workload and the checks

- `first_pxc_init` inserts the organizer `hydo`, its `web` sales channel, a team with every
  permission and the team's API token into the database. Then it creates the event `e1`, one free
  item and a quota of 20 tickets through the API.
- `parallel_driver_order` creates one order of one ticket with its own key `k<id>`. It retries with
  the same key on no answer, 409, 429 and 5xx for up to 50 s, as the documentation says. Up to
  four of these commands run at once.
- The check `checks/final_orders` (`pxc check`) fails when the quota is oversold, when an
  acknowledged order is missing, or when one key made two orders. It also fails when a key that
  never got an answer still answers 409 after the faults: it asks `GET /api/v1/idempotency_query`
  for 75 s.
- `native/probe.sh` and `native/repro.sh` run the same Compose setup on Docker, without hydo.

Build the client with `sh build.sh` (Go 1.22 or newer) before `hydo build`. The service `pretix`
has `writable: overlay`: nginx in the image creates `/var/lib/nginx/body` at its start.

## How to run it

Run these commands in a clone of Pretix at the tag `v2026.10.2`, with hydo 0.15.1 installed:

```sh
cp -r <hydo checkout>/hydo/onboard/examples/pretix/. .
cp -r compose/. .
sh build.sh
sh hydo/fetch-images.sh
hydo build hydo/hydo.yaml
hydo run "disk=none dseed=0 | run N=pretix-*@17-20:loss,57% W=5764a73c,p1,q2,r300"
```

## The explorations

All ran on GitHub's KVM runners with the published hydo 0.15.1 Linux release, installed with
`install.sh --no-module`.

| run | result |
|---|---|
| the run without faults | OK |
| `hydo explore --seeds 1-40` | 10 failed: 1 without a disk fault ended with 2 locked keys (seed 2); 6 with `disk=ioerr`; 3 with `disk=lying` |
| `hydo explore --seeds 41-80 --new-faults` | 13 failed. 4 runs without a disk fault ended with 2 to 8 locked keys (seeds 47, 57, 61 and 74). 2 power cuts ended with locked keys. 3 had `disk=ioerr` and 4 `disk=lying` |
| the minimal schedule of seed 2, twice | `VIOLATION`, 1 locked key, `de2a1aafb09360cb` both times |
| the same workload without the packet loss, twice | OK, `cd10b2d9ecc6d757` both times |

The quota was never oversold. Every failure with `disk=ioerr` or `disk=lying` is a disk that
returns errors or loses synced writes, which PostgreSQL does not promise to survive.

## A key that stays locked

The explorer shrank seed 2 to one fault: `N=pretix-*@17-20:loss,57%`, 57% packet loss between
pretix and the other services during 4 steps. One order request then takes longer than gunicorn's
30 s timeout. The log has `WORKER TIMEOUT` and `Worker ... was sent SIGKILL! Perhaps out of
memory?`. The key `k30` has no order and answers `409 {"detail": "Concurrent request with
idempotency key."}` until the end of the run.

1. `IdempotencyMiddleware` (`src/pretix/api/middleware.py`, lines 62 to 75) commits the `ApiCall`
   row with `locked=now()`.
2. A second transaction after the view (lines 78 to 100) stores the answer and clears `locked`.
3. A worker that dies between the two leaves `locked` set, and later requests with the key answer
   409 (lines 101 to 111).
4. `cleanup_api_logs` (`src/pretix/api/signals.py`, lines 76 to 80) deletes rows older than
   24 hours, at most every 12 hours.
5. `deployment/docker/pretix.bash` (lines 35 to 41) starts gunicorn without `--timeout`, so the
   default of 30 s applies.

`native/repro.sh` shows it with curl on Docker. A lock on `pretixbase_order` makes one order
request wait 45 s. Gunicorn kills the worker after 30 s, and nginx answers 502. The retries 0, 60
and 120 s later answer 409, and the event has no order.

`native/probe.sh` kills the container three times while four clients create orders, and then
pauses PostgreSQL for 45 s. One try left 7 locked keys (3 after the kills, 4 after the pause), and
another left 11. Some of these keys have an order, and some have none.

Duplicates: none found. Pretix issue 6922 is a different idempotency problem on the Stripe
payment path.
