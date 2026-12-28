# Synapse under hydo

Synapse (github.com/element-hq/synapse) is the reference Matrix homeserver, in Python, with
PostgreSQL. A client sends a message with `PUT /rooms/<room>/send/<type>/<txnId>`. The Matrix
specification makes the transaction ID an idempotency key: a retry with the same ID returns the
first event and makes no second one. A read receipt marks where a user read up to, and Synapse
ignores a receipt for an older event. The promises under test are these two, and that every
acknowledged message stays in the room.

## The short answers

- **What was found?** Nothing. Every failure needs a disk that returns errors or loses synced
  writes.
- **Where does the folder come from?** Bug campaign Z imported `compose/docker-compose.yml` with
  `hydo compose` and wrote the test client `mxc` (`hydo-client/`) by hand.

## The version

Synapse 1.167.1, the newest release (tag `v1.167.1`). The images are
`matrixdotorg/synapse:v1.167.1` and `postgres:15-alpine`, pinned in `hydo-compose.lock.json`.
`compose/docker-compose.yml` follows Synapse's `contrib/docker/docker-compose.yml`, with the
configuration of `compose/synapse-config/` (no TLS, no federation, registration only with the
shared secret) and a fixed signing key for the test.

## The workload and the checks

- `first_mxc_init` registers the users `alice` and `bob` with the shared secret; `alice` creates the
  room and `bob` joins it.
- `parallel_driver_send` sends the message `m<id>` as `alice` with the transaction ID `t<id>`, and
  retries with the same ID on no answer or 5xx for up to 40 s.
- `parallel_driver_receipt` sends `bob`'s read receipt for the newest message.
- The check `checks/final_room` (`mxc check`) fails when an acknowledged message is missing or has
  another event ID, or when one transaction ID made two events. It also fails when `bob`'s receipt
  is older than his newest acknowledged receipt.
- `native/probe.sh` runs the same Compose setup on Docker, without hydo.

## How to run it

Run these commands in a clone of Synapse at the tag `v1.167.1`, with hydo 0.15.1 installed:

```sh
cp -r <hydo checkout>/hydo/onboard/examples/synapse/. .
cp -r compose/. .
sh build.sh
sh hydo/fetch-images.sh
hydo build hydo/hydo.yaml
hydo explore --seeds 1-40
```

## The explorations

All ran on GitHub's KVM runners with the published hydo 0.15.1 Linux release, installed with
`install.sh --no-module`.

| run | result |
|---|---|
| the run without faults | OK |
| `hydo explore --seeds 1-40` | 10 failed: 6 with `disk=ioerr`; 4 with `disk=lying` (in 2 of them acknowledged messages have another event ID after the disk lost synced writes) |
| `native/probe.sh`: 3 kills of Synapse, a PostgreSQL restart and a 20 s pause, 4 clients | OK: 1,016 acknowledged messages, none lost, none twice, the read receipt never older |

Every power cut on an honest disk passed, and so did every run with kills, pauses, network faults,
and clock steps.
