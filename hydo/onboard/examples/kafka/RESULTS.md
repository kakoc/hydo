# Apache Kafka under hydo: three KRaft nodes

Apache Kafka (github.com/apache/kafka) is a distributed log. Producers append records to the
partitions of topics, and consumers read them, alone or as members of a consumer group that
commits its offsets. Since Kafka 4.0 a cluster keeps its metadata in its own Raft quorum (KRaft)
instead of ZooKeeper. This example runs three nodes from the official image, each a broker and a
controller, in one guest of hvx on the bare-metal machine, and looks for bugs that nobody
reported.

## The short answers

- **What was found?** No new bug to post. One result to hold: after a power cut of all three
  nodes and a damaged index file on one node, a transaction stayed open for good, so
  `read_committed` consumers of that partition read nothing past it. With a flush after every
  record the same schedule passed.
- **What held?** Every record that a producer with `acks=all` and idempotence had acknowledged
  was read back once, in order, with one offset. No record of an aborted transaction was read with
  `read_committed`, and every committed transaction was read whole. No acknowledged offset commit
  of the consumer group went back, and no transaction stayed open after the heal. This held under
  kills of any node, of the leader and of all three nodes, pauses, partitions, one-way loss, one
  node's power loss, graceful stops, damaged files, and clock steps from 30 days back to a year
  forward.
- **What lost data, as documented?** A power cut of the whole guest with a write cache lost
  acknowledged records and committed offsets. Kafka does not call `fsync` by default and relies
  on replication; with all three nodes cut at once there is no replica left. The same schedules
  with `log.flush.interval.messages=1` lost nothing.
- **What did hydo lack?** A group's default restart brings killed members back one by one, so a
  KRaft cluster whose three nodes were killed never came back until the group had `restart:
  together`; the guide does not mention that key. Two explorations ended with exit status 141
  after a worker's harness error.

## The version

Apache Kafka 4.4.0, the newest release on 2026-12-01 (tag `4.4.0`, commit `1156b27`), from the
official image `apache/kafka:4.4.0` (amd64
`sha256:76af3d0116abbb33b4cd964af410d4921c33d1f663e7a95d5453a9c35a84869b`). The code read is the
same on `trunk` at `23d53d2` (2026-11-30). The runs used hydo built from `main` at `4dc8e268` on
hvx. A new cluster of 4.4.0 runs with the transaction version 2 and the eligible leader replicas
(`TransactionVersion.LATEST_PRODUCTION = TV_2`, `EligibleLeaderReplicasVersion.LATEST_PRODUCTION
= ELRV_1`).

## The promises

Unconfirmed by the owner; taken from Kafka's documentation:

- A record that a producer with `acks=all` sent is "committed" when every in-sync replica has
  it, and it is not lost "as long as at least one in sync replica remains alive"
  (`docs/design/design.md`, "Replication"). With `min.insync.replicas=2` a write needs two
  replicas.
- The idempotent producer stores each record once, and a transaction's records are all visible
  to a `read_committed` consumer, or none.
- An offset commit of a consumer group that the broker acknowledged holds.
- Kafka does not call `fsync` by default: "We recommend using the default flush settings which
  disable application fsync entirely" (`docs/operations/hardware-and-os.md:66`), and it "does not
  require that crashed nodes recover with all their data intact" (`docs/design/design.md:335`).

The example's check `k` is a `type: messages` check with the same claims as the Redpanda
example's: `no-loss`, `no-phantom`, `duplicates: forbidden`, `order: {kind: log, scope: key}`,
`fan_out: every-group` and `after_ack: no-redelivery`. The invariant `tx.no_hanging` says that
every partition's last stable offset reaches its high watermark within 90 s of the heal.

## The project

`../docker-compose.yaml` and `hydo/hydo.yaml` run three nodes with `process.roles=broker,
controller` and a static quorum (`controller.quorum.voters`). `../conf/server.properties` has the
settings, and `../conf/start.sh` adds the node's id, formats its log directory on the first start
and starts Kafka. Each node's log directory is an ext4 file system of its own (`storage:`), the
target of `L=` and `G=`. The guest has 4,096 MiB, and each node a Java heap of 384 MiB.

The durability settings are production's: three replicas, `min.insync.replicas=2`, the same for
the offsets and the transaction topics, and no unclean leader election. The folder differs from
production in these places:

- The offsets topic and the transaction topic have 5 partitions each instead of 50, so that a
  node starts in seconds.
- A new consumer group starts at once (`group.initial.rebalance.delay.ms=0`).
- The build parameter `extra` adds properties; `extra=log.flush.interval.messages=1` makes every
  node flush each record, the build of the second round.

## The workload

The test client `kclient` (`../client`) is the Redpanda example's Kafka client (Go, franz-go
1.22.2) with two more commands, `ready <node>` and `leader`:

- `parallel_driver_produce`: one record with the idempotent producer and `acks=all`;
- `parallel_driver_txn`: two records to two partitions in one transaction, which commits (3 in 4)
  or aborts, with a transactional id from a pool of 4;
- `serial_driver_consume`: one member of the group `g` (`read_committed`) polls and commits the
  offsets of what it read;
- the drain, the check's `final:`: every partition from the start, then the group `g` from its
  committed offsets.

The topic `t` (3 partitions, 3 replicas) is created during provisioning. The group `nodes` names
the three nodes; `K=nodes.primary` kills the leader of partition 0, and `restart: together` starts
the members that one fault killed together.

## Without faults

The first build passed `disk=none | run` twice with `fp=7cb0f7d62de7065e` (163 commands, 330
records judged). The final build, with `restart: together` and with `term` and `corrupt` in
`faults:`, passed it twice with `fp=0346f73c6728d479`.

## What was found

### Not a bug: a power cut of the whole guest loses acknowledged records and offsets

With `disk=cut` (a disk with a volatile write cache) a power cut of the whole guest (`C=`) lost
acknowledged records (`k.no-loss`) and acknowledged offset commits of the group (`k.after-ack`):
seeds 1 and 5, 6 and 12 of the first round. Kafka writes to the page cache and does not call
`fsync`; all three replicas lost power at once, which the documentation's durability promise
excludes. The contrast flushes every record:

| schedule | build | result | fingerprint |
|---|---|---|---|
| `disk=cut dseed=0 \| run C=120 W=a27c6885,p3,q2,r1000` | the default | `k.after-ack` and `k.no-loss` (m141) | `05f9c199c85e8057` |
| the same | `extra=log.flush.interval.messages=1` | OK | `2257549dcc7e51b1` |
| seed 8's `disk=cut dseed=0 \| run N=nodes.isolate.6@13-20:delay,500ms C=120 P=n2@117+3 T=29:300 W=340bcd65,p1,q1,r1000` | the same | OK | `25b39f2bf3152407` |

Without the power cut, seed 6's other faults (all three nodes killed, a partition, a pause, a
clock step back of 30 s and one node's power loss) passed: `fp=5d101b6f46b79839`.

### Held: a transaction left open after a power cut and a damaged index

Seed 17 of the first round's continuation:

    disk=cut dseed=0 | run K=nodes.all@19+1 N=n2@93-112:loss,84% C=120 P=n1@22+31 W=219dc827,p2,q1,r1000 G=n3@71+3:flip,n=32,seed=632ef4a2

ended `VIOLATION [tx.no_hanging] ... p2 has an open transaction: last stable offset 70, high
watermark 71` in the recovery boot, in the exploration and in a replay, both with
`fp=5cf87bfdde128085`. `G=` flipped 32 bits of n3's `t-2/00000000000000000000.index`, the offset
index of partition 2. The same schedule passes without `C=` (`fp=c6fa64d81b1aec26`), and with
`log.flush.interval.messages=1` (`fp=e7be1a5fc73a4fb8`). Without `G=` it loses acknowledged
records after the power cut, as documented, but leaves no transaction open
(`fp=e27a01c2aeb13319`). Both faults are outside Kafka's documented guarantee, so it is held. The
outcome is worse than a lost record: the partition stays blocked for `read_committed` consumers
until an operator aborts the transaction. Related: KAFKA-20716 "LSO stuck after unclean leader
election" (patch available) and KAFKA-13272 "KStream offset stuck after brokers outage" (open).
The schedule, not shrunk, is saved as
`hydo/regressions/transaction-open-after-power-cut-and-damaged-index.schedule`.

### Not a bug: a damaged checkpoint file of one partition keeps the node from starting

`G=` damages one file of a node's log directory and starts the node again. A damaged file that
Kafka can parse no more stopped that node at every start, and the run ended `ERROR <node> restart
failed (its files were corrupted)`:

| seed | file | damage |
|---|---|---|
| 23 (round 2) | `recovery-point-offset-checkpoint` | the whole file of 258 bytes zeroed |
| 28 (round 2) | `__consumer_offsets-0/partition.metadata` | 4 bits flipped |
| 36 (round 2) | `__cluster_metadata-0/00000000000000000000-0000000000.checkpoint` (the quorum's first snapshot) | 4 bits flipped |
| 16 (round 3) | `__transaction_state-2/leader-epoch-checkpoint` | cut to 4 bytes |

Kafka reads each such file at the start and treats a malformed one as a failure of the log
directory (`server-common/.../CheckpointFile.java:189`, "Malformed line in checkpoint file";
`storage/.../PartitionMetadataReadBuffer.java:79`). With one log directory the node stops. The
other nodes kept serving, and no acknowledged record was lost. Kafka writes these files to a
temporary file, syncs it and renames it, so a crash does not leave them damaged; the crash case
that did was fixed in KAFKA-16541 ("Potential leader epoch checkpoint file corruption on OS
crash", resolved in 2024). The damage here stands for a failing disk, which Kafka detects and
reports. Damage that Kafka repairs passed: the metadata log's first segment zeroed over 4,174
bytes or cut to 5,908 bytes, a partition's segment zeroed over 512 bytes, and damaged index and
time-index files.


## The duplicate searches

No candidate needed one. For the damaged checkpoint files, the Kafka issue tracker
(issues.apache.org/jira, project KAFKA) was searched for `leader-epoch-checkpoint` with
`corrupt`, `recovery-point-offset-checkpoint` with `Malformed`, and `partition.metadata` with
`corrupt`: KAFKA-16541 is the closest, a crash that damaged the file, resolved.

## The explorations

Every exploration ran `--strategy process --cluster-faults --storage-faults --no-shrink` with 2
workers.

| round | build | seeds | failures |
|---|---|---|---|
| 1 | the default | 1-14 | 5, each a power cut of the whole guest with a write cache (above) |
| 1, continued | the final (`term` and `corrupt` in `faults:`) | 15-21 | 2 power cuts, 1 damaged file, 1 transaction left open (held) |
| 2 | `log.flush.interval.messages=1`, with `corrupt` | 21-40 | 3 damaged files |

Seeds 5 and 6 of the first round first ended `ERROR n1 restart failed`, before the group had
`restart: together` (section "What hydo lacked"); their reruns are counted above. The clock steps
went from 30 days back to a year forward. Directed runs added graceful stops of the leader of
partition 0 (`K=nodes.primary@20+3:term`, `fp=dd53267a4fb3c1df`), a graceful stop with one
node's power loss (`K=nodes.primary@20+10:term L=n2@24+4`, `fp=dc145cde078633be`), and a graceful
stop with a pause and a clock step of 5 s (`K=n1@20+6:term P=n2@22+3 T=40:5`,
`fp=b688cf53baf4fcf9`); each passed.

## What hydo lacked

- **The restart of a group's members together, by default or by a hint.** `K=nodes.all@63+2`
  killed the three nodes, and hydo started `n1` again and waited for its readiness before it
  started `n2` and `n3`. A KRaft node is not ready without a quorum, so `n1` gave up after 60 s
  ("Shutting down because we were unable to register with the controller quorum") and the run
  ended `ERROR n1 restart failed` (seeds 5 and 6 of the first round). The key `restart: together`
  of a group (MANIFEST.md, Milestone 374) fixes it, but no `hydo guide` topic names it, and `hydo
  build --check` gives no hint for a group whose readiness needs a quorum.
- **An exploration that survives a worker's harness error.** Two explorations of 2 workers
  ended with exit status 141 (a broken pipe) after 3 and 7 schedules, each soon after a run that
  ended `ERROR harness recovery vm`. The bare-metal machine had 2 to 5 GiB of free memory then.
- **The output of a command that succeeded.** Only the failed commands' output is in the run's
  `logs/`.

## Time

About six hours of the bare-metal machine, shared with other sessions: an hour for the setup to a
clean run, four for the explorations and directed runs, and the write-up. A run took 1 to 6
minutes of wall time on the loaded machine; an exploration of 20 seeds took 1.5 to 2 hours with 2
workers.

## Summary (moved from AGENTS.md)

**Apache Kafka with three KRaft nodes (M414, tentative number).** Kafka 4.4.0 runs as three
combined broker and controller nodes from the official image in one hvx guest of 4,096 MiB, in
`hydo/onboard/examples/kafka` (RESULTS.md). Each node's log directory is on a file system of its
own, and the group `nodes` has `restart: together`. The Redpanda example's Kafka client produces
with idempotence and `acks=all`, runs transactions that commit or abort, and consumes as a group
that commits offsets. A messages check and a hanging-transaction invariant judge them. No
candidate to post:

- Every promise held under kills, pauses, partitions, one node's power loss, graceful stops,
  damaged files and clock steps, in 41 blind schedules and directed runs.
- A power cut of all three nodes with a write cache loses acknowledged records and offset
  commits, as the default flush settings say; with `log.flush.interval.messages=1` it does not.
- Held: after such a power cut and a damaged offset index, a transaction stayed open for good
  (`fp=5cf87bfdde128085`).
- A damaged checkpoint file stops its node at every start; Kafka detects the damage.

Open item 215 has what is left.
