# A message broker cluster under hydo

LavinMQ (github.com/cloudamqp/lavinmq) is a message broker that speaks AMQP 0-9-1. This example
runs its cluster as `docs/clustering.md` sets it up: three nodes with leader-based replication and
a three-member etcd cluster that elects the leader. Followers proxy clients to the leader. The
promises under test: every message that LavinMQ confirmed reaches a consumer, and the messages of
a committed AMQP transaction arrive all together or not at all.

## The short answers

- **What was found?** No bug in 100 schedules (1 to 40, 41 to 80 with `--new-faults`, and 1 to 20
  with 4 vCPUs). Every failure was a disk fault that hits all three nodes, because they share the
  guest's data disk.
- **Where does the folder come from?** Bug campaign AA wrote it by hand: `hydo compose` imports
  `compose/docker-compose.yml`, and `mkhydo.py` adds the client, the readiness checks, and the
  groups of `hydo/tail.yaml`.

## The version

LavinMQ 2.12.1, the newest release (`cloudamqp/lavinmq:2.12.1`), and etcd 3.5.21
(`quay.io/coreos/etcd:v3.5.21`).

## The workload and the checks

- `first_lmc_init` declares the durable queue `q`.
- `parallel_driver_pub` publishes 5 persistent messages with publisher confirms through one node.
- `parallel_driver_txpub` publishes 3 persistent messages in one transaction (`tx.select`,
  `tx.commit`) through one node.
- Two consumers (`c1`, `c2`, the client in its consumer mode) read `q` through the nodes in turn.
  Each records a delivery in a synced file before it acknowledges it.
- `checks/final_messages` (`lmc check`) waits up to 300 s. It fails when a confirmed or committed
  message never reached a consumer, or when a transaction arrived in part.
- The group `nodes` has `primary: /bin/lmc leader`, which reads etcd's election
  `lavinmq/leader`.

## How to run it

Run these commands in a clone of LavinMQ at the tag `v2.12.1`, with hydo 0.15.1 installed:

```sh
cp -r <hydo checkout>/hydo/onboard/examples/lavinmq/. .
cp -r compose/. .
sh build.sh
sh hydo/fetch-images.sh
hydo build hydo/hydo.yaml
hydo explore --seeds 1-20
```

## The explorations

All ran on GitHub's KVM runners with the published hydo 0.15.1 Linux release, installed with
`install.sh --no-module`.

| seeds | failures | class |
|---|---|---|
| 1 to 40 | ioerr 1, 8, 9, 19, 29, 34; lying 24, 32 | expected disk faults |
| 41 to 80, `--new-faults` | ioerr 46, 54, 70; lying 41, 51, 53, 60, 63, 75 | expected disk faults |
| 1 to 20, `--vcpus 4 --turns` | ioerr 1, 8, 9, 19; lying 7, 12 | expected disk faults |

Seeds 1 to 40 ran with the first client, which published with confirms only. The other two ranges
ran with the transactions too.

Leader kills, graceful stops, pauses, partitions of the leader, honest power cuts of the whole
cluster and clock steps lost no confirmed message.

## Without hydo

`native/probe.sh` runs the Compose setup on Docker. It kills the leader twice, pauses it for 20 s,
cuts it off for 20 s, and kills all three nodes. On a GitHub `ubuntu-24.04` runner: 449 committed
transactions with none in part, and 3567 confirmed messages with none missing.
