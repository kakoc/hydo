# Weaviate under hydo: a cluster of three nodes with replication

Weaviate (github.com/weaviate/weaviate) is a vector database. A cluster keeps its schema in Raft
on every node, and each collection's objects in shards that are replicated with a tunable
consistency level (ONE, QUORUM, ALL). Asynchronous replication compares the replicas in the
background and repairs them. This example runs a cluster of three nodes from the official image
in one guest of hvx on the bare-metal machine, and looks for bugs that nobody reported.

## The short answers

- **What was found?** Three candidates. The first is posted as
  [weaviate/weaviate#14107](https://github.com/weaviate/weaviate/issues/14107), the third as
  [weaviate/weaviate#14110](https://github.com/weaviate/weaviate/issues/14110).
  1. **New: a power loss soon after a shard is created leaves the shard unloadable for good.** A
     new shard writes its file `proplengths` with a temporary file and a rename, without an
     fsync. A power loss of a node in the next seconds leaves the file with length 0, and at
     every later start that node refuses to load the shard ("failed sanity check, empty prop len
     tracker file /var/lib/weaviate/.../proplengths has length 0"). The node reports `HEALTHY`, and writes at ALL into that
     collection fail. A power cut of the whole cluster makes the shard unusable on every node.
     A new collection, or a new per-customer shard of a collection with multi-tenancy, is
     enough, also when an object is imported into it at once
     (`regressions/new-shard-unloadable-after-a-power-loss.schedule`).
  2. **A clock effect: after a clock step back, asynchronous replication sends no object written
     before the step, for the length of the step.** It sends only objects whose update time is
     more than 30 s before the node's wall clock. A replica that missed writes stays behind, and
     the objects stay on fewer replicas than the collection asks for, until the clock passes
     their times again.
  3. **A clock effect: an acknowledged re-insert of a deleted object is removed later when its
     time is earlier than the delete's.** The deletion strategy `TimeBasedResolution` (the
     default) orders writes by the coordinating node's wall clock. A re-insert at QUORUM while a
     replica is down, after a clock step back of 60 s, is answered 200 and then deleted by
     asynchronous replication on every replica. The same re-insert stays when every replica
     received it. Without any clock step, two nodes' clocks 20 ms apart lose a re-insert sent 9
     ms after its delete through the other node, with one link cut
     (`skew/regressions/reinsert-removed-with-clocks-20ms-apart.schedule`).
- **What held?** Without clock steps and without power losses within seconds of a new shard,
  every acknowledged write ended as acknowledged. That covers inserts, batch inserts, replaces,
  merges, deletes and re-inserts at QUORUM or ALL. The three replicas of every object agreed
  after the heal, and every node served writes at ALL. That held under kills, pauses, partitions and one-way
  loss, one node's power loss, replica moves between nodes, and faults of the cluster's groups,
  in 80 blind schedules.
- **Known and not tested again.** A power cut of the whole guest loses acknowledged writes,
  because the LSM write-ahead log is not synced before the answer
  ([weaviate#13563](https://github.com/weaviate/weaviate/issues/13563), open). `cut` is left
  out of `faults:` for that reason. QUORUM and ALL count only the replicas that memberlist still
  knows ([weaviate#13302](https://github.com/weaviate/weaviate/issues/13302), open).
- **What did hydo lack?** A restarted node's readiness check holds the run while a partition
  that the schedule ends later is still in place (section "What hydo lacked").

## The version

Weaviate 1.41.0, the newest release on 2026-11-30 (tag `v1.41.0`, commit `4026ba9`), from the
official image `semitechnologies/weaviate:1.41.0` (amd64
`sha256:ceb907c09802ec30e94af7b64eaa59965e4900a97936ea5b0b795acb28d858c0`). The code of each
finding is the same on `main` at `7ae744ebb5` (2026-11-30). The runs used the released hydo
0.9.0 on hvx.

## The promises

Unconfirmed by the owner; taken from Weaviate's documentation:

- "Each write operation is immediately persisted and also tolerant to application and system
  crashes" (the storage concepts page).
- A write at QUORUM or ALL is acknowledged when that many replicas have it; a read at ALL
  repairs replicas that differ (the consistency page, "Repair-on-read").
- Asynchronous replication repairs replicas that differ in the background.
- With `TimeBasedResolution`, "the most recent operation" wins a deletion conflict.

## The project

`../docker-compose.yaml` has the shape of Weaviate's multi-node Docker setup: three nodes, each
a Raft voter of the schema (`RAFT_JOIN=w1,w2,w3`, `RAFT_BOOTSTRAP_EXPECT=3`), the nodes joined by
gossip through `w1`, and each node's data in a volume of its own. `hydo compose` imported it.
The changes are listed at the top of `hydo/hydo.yaml`:

- each node's `/var/lib/weaviate` is an ext4 file system of its own (`storage:`), the target of
  `L=`;
- the readiness check takes the API's `/v1/.well-known/live` or the gossip port (see "What hydo
  lacked");
- the nodes start together, as Compose starts them;
- `DISABLE_TELEMETRY`, because the guest has no network to the telemetry endpoint.

The guest has 3,072 MiB. Build parameters:

| parameter | default | what it does |
|---|---|---|
| `creates` | `yes` | `serial_driver_collection` and `serial_driver_customer` create collections and per-customer shards during the run (`no` for explorations past finding 1) |
| `fill` | `no` | `yes`: one object into each new per-customer shard at once |
| `factor` | `3` | the replication factor of the collection Item |
| `move`, `movement` | `no`, `false` | replica moves as an operator's action (with `factor=2`); `movement` is `REPLICA_MOVEMENT_ENABLED` |
| `seq` | `no` | `parallel_driver_seq`: the fixed delete and re-insert of finding 3 |
| `scale` | `no` | replication factor changes through the scale plan (see "Not bugs") |
| `async`, `deletion` | `yes`, empty | the collection's `asyncEnabled` and `deletionStrategy` |

## The workload

The test client `wvc` (`../client`, Go, net/http, one request per command, no retries) writes
objects of the collection Item (replication factor 3, asynchronous replication on, the default
deletion strategy). Each command sends its write through a node that the seed picks, at QUORUM
or, one in four, at ALL:

- `parallel_driver_insert`, `parallel_driver_batch` (2 or 3 new objects in one batch),
  `parallel_driver_update` (PUT), `parallel_driver_merge` (PATCH), `parallel_driver_delete`, and
  `parallel_driver_reinsert` (a deleted object's UUID inserted again);
- `serial_driver_collection` and `serial_driver_customer`: an operator creates a collection, or
  adds a per-customer shard to the collection MT (multi-tenancy on);
- `serial_driver_move` (with `move=yes`): an operator moves one replica of a shard to the node
  that has none, through `POST /v1/replication/replicate`;
- `anytime_read`: every node's own copy of one object, for the timeline.

A 2xx answer acknowledges a write, and a 422 fails it. Every other answer, a timeout and no
answer leave its outcome unknown: a write that did not reach its level may still be on a
replica. Each object of a batch has its own send (`<cmd>#<i>`).

## The checks

- `writes` (a messages check with `acked_outcome`): the read-back first compares every object's
  three replicas, read on each node with `node_name`. Asynchronous replication runs every 30 s,
  so the comparison waits up to 240 s for them to agree. Then it reads every object at ALL and writes each
  write's final state. Every acknowledged write must end as acknowledged, unless a later write of
  the same object replaced it.
- `final_converge`: the replicas of every object agreed in that comparison.
- `eventually_serves`: within 120 s of the heal, a write at ALL through each node into every
  collection and every per-customer shard of the schema is acknowledged.

## Without faults, and the regressions

`disk=none | run` passed twice with one fingerprint on the final default build
(`fp=c66e0003147cce9d`) and on `factor=2 move=yes movement=true` (`fp=2f755bd258c04d48`), and
once on `creates=no` and on `seq=yes`. About 90 commands ran and 85 to 98 acknowledged writes
were judged in each.

| regression | finding | verdict | fingerprint |
|---|---|---|---|
| `new-shard-unloadable-after-a-power-loss.schedule` | 1 | VIOLATION `[serves]` | `b608adcfbf018b11`, twice |
| `replicas-differ-after-a-clock-step-back.schedule` (`creates=no`) | 2 | VIOLATION `[converge]` | `d71f3ff3bfb27941`, twice |
| `reinsert-removed-after-a-clock-step-back.schedule` (`seq=yes creates=no`) | 3 | VIOLATION `[writes.acked-outcome]` | `97812724feabf6d5`, twice |

The fingerprints are those of `hydo run`. `hydo repro --regressions` on the default build replayed
the first as expected (`fp=4d33cd56b0e766aa`, its own path) and left the other two out, because
they name other build parameters.

## What was found

### 1. New: a power loss soon after a shard is created leaves the shard unloadable for good

Each shard keeps its property-length statistics in `<shard>/proplengths`. A new tracker (a new
shard) writes the file at once, and every write rewrites it. Each time it writes
`proplengths.tmp` with `os.WriteFile` and renames it onto `proplengths`, without an fsync of the
file or of the folder (`adapters/repos/db/inverted/new_prop_length_tracker.go:100-108` and `:343-359`
`lockFreeFlush`, `:392-399` `writeTemp`; the durable `lockFreeFlushDurably` at `:363-389` runs
only at `Close`). On ext4 the rename of a new file can reach the journal before its data. A
power loss of the node before Linux writes the data back (about 30 s) leaves `proplengths` with
length 0. At the next start the shard does not load (`:112-114`, through
`adapters/repos/db/shard_init_lsm.go:215-224`):

```
Unable to load shard u13: init shard "mt_u13": ... init prop length tracker: failed sanity check,
empty prop len tracker file /var/lib/weaviate/mt/u13/proplengths has length 0.  Delete file and
set environment variable RECOUNT_PROPERTIES_AT_STARTUP to true
```

Every later start fails the same way, until an operator deletes the file and starts the node with
`RECOUNT_PROPERTIES_AT_STARTUP=true`. Meanwhile the node reports `HEALTHY` in `/v1/nodes`. It logs
the error at every request to the shard, 164 times in a run. A write at ALL into the collection
waits for the missing replica and times out through every node.

| schedule | build | result |
|---|---|---|
| `disk=none \| run A=wv.customer_added+10:powerloss-w2` | default | VIOLATION `[serves]`, the shard u13 on w2; twice `fp=b608adcfbf018b11` |
| `disk=none \| run A=wv.customer_filled+10:powerloss-w2` | `fill=yes` | the same, with an object imported into the new shard at QUORUM 10 ms before the power loss: `fp=7c89732482e5ce08` |
| `disk=cut \| run A=wv.customer_filled+10:cut` | `fill=yes` | all three nodes refuse the shard u89 (and two of them a new collection's shard); twice `fp=9a790b22b5a671e1` |
| `disk=none dseed=0 \| run L=w2@1+1` | the first build | the collection Probe, created at the setup, on w2; twice `fp=e55c5d2e83e69527` |
| `disk=none dseed=0 \| run L=w2@38+1` | the first build | passed: the kernel had written the file back |

hydo found it blind in seeds 1, 4 and 16 of the first exploration and in 7 of the 9 failures of
the second. The cause is plain in the code, so no native run was made.

### 2. A clock effect: asynchronous replication sends nothing written before a clock step back

Asynchronous replication sends a replica only the objects whose update time is more than the
propagation delay (30 s) before the node's wall clock (`adapters/repos/db/shard_async_replication.go:2353-2366`,
`getHashBeatMaxUpdateTime`, `time.Now().Add(-config.propagationDelay)`). After a step back of S
seconds, the objects written in the S seconds before the step have update times ahead of the
clock. No node sends them until the clock passes them again, S seconds later. A replica that
missed those writes (paused, partitioned, or after a power loss of its unsynced log) stays behind
for that long. Meanwhile the objects are on fewer replicas than the collection asks for.

| schedule (`creates=no`) | result |
|---|---|
| `disk=none \| run P=w3@5+5 T=12:-300` | `VIOLATION [converge]`: `k21: w1=w21 w2=w21 w3=-` 240 s after the heal; twice `fp=d71f3ff3bfb27941` |
| `disk=none \| run P=w3@5+5` | passed: the replicas agreed (`fp=a387fff06108a185`) |

In the first exploration seed 14 (`T=30:-300`, and w3's power loss) failed the same way, and its
schedule without `T=` passed. The acknowledged writes were not lost: the read at ALL found
them on the replicas that held them.

The harm ends when the clock catches up. The window is the step's length: a step of a few
seconds delays the repair by a few seconds. A report would need a lasting harm, such as a second
failure inside the window; none was tried.

### 3. A clock effect: an acknowledged re-insert of a deleted object is removed later

The deletion strategy `TimeBasedResolution` (the default) resolves a deletion conflict by the
times of the writes, and the times are the coordinating node's wall clock
(`usecases/objects/add.go:128-130`, `usecases/objects/delete.go:74`, and
`usecases/objects/manager.go:219-221`, `time.Now()`). A replica that holds a
delete's tombstone answers a propagated object with a conflict when its deletion is later
(`adapters/repos/db/replication.go:857-890`), and the propagating node then deletes its own copy
(`adapters/repos/db/shard_async_replication.go:2082-2090`). The direct write path does not
compare with the tombstone, so the re-insert is answered 200 first.

With `seq=yes`, k9000 is inserted, deleted at ALL at uptime 26 s, and inserted again at QUORUM
at uptime 61 s while w3 is paused. A clock step back of 60 s between the two gives the re-insert
an earlier time than the delete:

| schedule (`seq=yes creates=no`) | result |
|---|---|
| `disk=none \| run T=14:-60 P=w3@16+4` | `VIOLATION [writes.acked-outcome] ... r.k9000.3.w45 was acknowledged and ended succeeded, but its effect is not there`; twice `fp=97812724feabf6d5` |
| `disk=none \| run P=w3@16+4` | passed, the re-insert stays (`fp=f94a3290a004a2b9`) |
| `disk=none \| run T=14:-60` | passed: every replica got the re-insert, and it stays although its time is earlier than the delete's (`fp=9d8d0bdb6bea412c`) |
| `disk=none \| run T=14:-30 P=w3@16+4` | passed: the step is shorter than the 35 s between the two writes (`fp=2d51d4cddd56a781`) |

hydo found it blind first, with replica moves: seed 79 shrank to `disk=none dseed=0 | run
P=weaviate.minority.3@2+3 T=17:-75 W=1c502e48,p3,q2,r2000` (build `factor=2 move=yes
movement=true creates=no`, `fp=1f2272e8bfb3db58`).

The documentation states the rule: "If an object is deleted at timestamp 100 and then recreated
at timestamp 90, the deletion wins." It does not say that the timestamps are each node's wall
clock, nor that a write acknowledged at QUORUM is removed later. Take a client that deletes an
object and inserts it again through two nodes. When the second node's clock is behind the first
by more than the gap between the two requests, it meets this. For such a client the gap is
milliseconds, and so is the skew it needs. The harm lasts:
the acknowledged object is gone on every replica.

#### Two nodes' clocks a few milliseconds apart

The first runs of finding 3 step the clock of the whole guest by 60 s. A follow-up of Milestone
403 ran the same promise with the clocks of two nodes a few milliseconds apart, and with a delete
and a re-insert 9 ms apart. The manifest is `skew/hydo.yaml`: `hydo/hydo.yaml` with `clock: own` on the
three nodes and the name `weaviate-skew`, so that `hydo/hydo.yaml`'s image stays. Each node then
has a wall clock of its own (`docs/design/service-clocks.md`). The token `T=w2@1:<change>` moves
w2's clock alone before step 1. w1, w3, the client and the checks keep the guest's clock.

The build parameter `seq=replace` makes `parallel_driver_seq` a client that replaces an object
by deleting it and inserting it again with the same UUID, through two nodes:

1. It inserts k9001 at ALL through w1 in a round before 10.
2. In its first round from 12 on, it deletes k9001 at ALL through w2.
3. As soon as w2 answers, it inserts k9001 again at QUORUM through w1.

The schedule cuts the link between w1 and w3 from step 11 to step 20
(`N=w1-w3@11-20:loss,100%`). w2 reaches both nodes, so w3 gets the delete through w2 but not
the new insert through w1. Weaviate answered 204 to the delete and 200 to the insert in every
run. The delete took 8 to 11 ms and the insert 8 to 9 ms. The new object's `lastUpdateTimeUnix`
(w1's clock) was 12 to 13 ms after the client sent the delete. So the re-insert is lost when
w2's clock is more than about 12 ms ahead of w1's:

| w2's clock ahead of w1's (`T=w2@1:...`) | result | fingerprint |
|---|---|---|
| none (the contrast) | passed, the re-insert stays | `e7c86f7a2ca34557`, four times |
| 1 ms | passed | `a4d3ae0bc944f9ce` |
| 10 ms | passed | `22356057b38c5e54`, twice |
| 20 ms | VIOLATION `[writes.acked-outcome]`: `r.k9001.3.w35 was acknowledged and ended succeeded, but its effect is not there` | `084c637c7e80359f`, three times |
| 30 ms | VIOLATION, the same | `46c4ec5f547c9ab3` |
| 50 ms | VIOLATION, the same | `9f7c0d0276ec558e`, twice |
| 200 ms | VIOLATION, the same | `2fc045c6b4ac5c0d` |
| 1 s | VIOLATION, the same | `d4b7bffea682ca42` |

The runs used hvx on the bare-metal machine, the released hydo 0.9.0, the build `seq=replace
creates=no`, and hydo-clock built from this tree (`de24fd93…`, Milestone 372's bytes). The saved
schedule is `skew/regressions/reinsert-removed-with-clocks-20ms-apart.schedule`. The final image
(`42468c9d…`) gave the same fingerprints as the first: 20 ms twice, the contrast twice, and 10 ms
once.

The skew that loses the re-insert is the time between the two requests, here the delete's round
trip. Clocks that NTP keeps in sync differ by tens of milliseconds in many virtual machines and
across sites. The cut link stands for any replica that gets the delete and misses the new
insert, which an answer at QUORUM allows.

### Not bugs

- **The test client's records, twice.** A batch's objects first shared one send, so the first
  object's completion closed the others' (seeds 67 and 68 of the fourth exploration). Each
  object has its own send now. The check of the replicas read with `consistency_level` and
  `node_name` together, which Weaviate refuses ("mutually exclusive"); it reads with `node_name`
  alone.
- **A restart inside a partition (seed 32 of the second exploration).** A node that lost its
  power while a partition isolated it waits to join the cluster before it serves the API, up to
  `RAFT_BOOTSTRAP_TIMEOUT` (600 s), and hydo waited for its readiness before the step at which
  the partition ends. hydo's gap (below); the readiness check now takes the gossip port.
- **The scale plan of replication factor 3 to 2.** Weaviate proposes a plan
  (`GET /v1/replication/scale?collection=Item&replicationFactor=2`) and then refuses to apply it:
  "unable to delete replica from shard, minimum replication factor 3"
  (`usecases/sharding/state.go:199-201` checks the collection's factor before the plan lowers
  it). Not judged further; no exploration uses `scale=yes`.
- **A whole-guest power cut** loses acknowledged writes (#13563, above).

## The duplicate searches

`gh search issues` and `gh search prs` in weaviate/weaviate on 2026-11-30:

- Finding 1: "proplengths", "prop len tracker", "empty prop len tracker file",
  "RECOUNT_PROPERTIES_AT_STARTUP", "prop length tracker", "failed sanity check",
  "JsonShardMetaData", "lockFreeFlush", "proplengths.tmp", "length 0". Related, not the same:
  #5268 (open, v1.19: a panic in `NewJsonPropertyLengthTracker` after an abnormal shutdown, no
  reproduction on a newer version), #13563 (the WAL; its strace lists `proplengths.tmp` writes,
  and there the shard loads), PR #13376 (makes the manual recount work), PR #10462 (a missing
  file).
- Finding 2: "async replication clock", "propagation delay", "UpperTimeBound", "hashbeat time",
  "future timestamp": nothing.
- Finding 3: "TimeBasedResolution clock", "clock skew", "deleted object comes back",
  "resurrect", "NTP", "recreated object deleted", "reinsert after delete", "async replication
  deletes object": nothing. Related: #6068, #6872 (read repair after deletions), #11692 (clock
  skew in the runtime reindex). For the follow-up also "clock", "wall clock", "time skew",
  "tombstone", "recreate", "reinsert", "deletion wins", and the pull requests
  "TimeBasedResolution", "skipIfLocalNewer": nothing names clocks that differ between nodes.
  Related, not the same: PR #12028 (merged, a repair that deletes a write newer than its
  snapshot) and PR #12361 (open, read repair in which an older tombstone deletes a newer object,
  by the order of the replies). Both compare the times as given; neither asks whose clock made
  them.

## The explorations

All with `--strategy process --cluster-faults --storage-faults --no-shrink`, 2 workers, on hvx.

| seeds | build | failures | judged |
|---|---|---|---|
| 1-20 | the first build | 5 | 3 finding 1 (the collection Probe), 2 finding 2 |
| 21-40 | collections and per-customer shards created during the run | 9 | 7 finding 1, 1 finding 2, 1 hydo's restart inside a partition |
| 41-60 | `creates=no` | 2 | 2 finding 2 |
| 61-80 | `factor=2 move=yes movement=true creates=no` | 3 | 2 the client's batch records, 1 finding 3 |

## What hydo lacked

- **A restarted node's readiness inside a partition.** hydo restarts a node after `K=` or `L=`
  and waits for its readiness check before the next step. A partition (`N=`) that the schedule
  ends at a later step stays in place during that wait. So a node that cannot serve before it
  reaches a peer never becomes ready, and the run ends `ERROR w2 restart failed (after its power
  loss)`. In a real cluster the partition ends on its own clock.
- **The guide's composer facts.** A serial driver runs only in 1 of 4 compositions, so an
  operator's action written as a serial driver is missing from most runs; finding 3's sequence
  had to be a parallel driver.

## Time

About six hours: one for the setup to a clean run, four for the explorations and directed runs,
one for the write-up. Each run took 7 to 30 s of engine time; an exploration of 20 seeds took 4
to 8 minutes on two workers.

## Summary (moved from AGENTS.md)

**Weaviate with replication (M403, tentative number).** Weaviate 1.41.0 runs as three nodes from
the official image in one hvx guest of 3,072 MiB, in `hydo/onboard/examples/weaviate`
(RESULTS.md), imported with `hydo compose`. Each node's data is on a file system of its own. A Go
client writes objects of a collection with replication factor 3 and asynchronous replication at
QUORUM or ALL through any node. As an operator does, it also creates collections and
per-customer shards and moves replicas. A messages check with `acked_outcome` judges the writes.
Two more checks compare every object's replicas and write at ALL into every collection after
the heal. Three candidates; the first is posted as weaviate/weaviate#14107 and the third as
weaviate/weaviate#14110:

- New: a power loss of a node within about 30 s after a shard is created leaves its
  `proplengths` file empty, and the node never loads the shard again while it reports
  `HEALTHY` (`disk=none | run A=wv.customer_added+10:powerloss-w2`). A whole-cluster power cut
  makes the shard unusable on every node.
- A clock effect: after a step back, asynchronous replication holds back the objects written
  before the step, for the step's length (`disk=none | run P=w3@5+5 T=12:-300`).
- A clock effect: an acknowledged re-insert of a deleted object at QUORUM, with a replica down,
  is deleted later when its time is earlier than the delete's (`disk=none | run T=14:-60
  P=w3@16+4`). With the nodes' own clocks (`skew/hydo.yaml`), w2's clock 20 ms ahead of w1's is
  enough for a delete through w2 and a re-insert through w1 9 ms apart (`disk=none | run
  T=w2@1:20ms N=w1-w3@11-20:loss,100%`).

Every acknowledged write held under kills, pauses, partitions, one node's power loss and replica
moves without clock steps. Open item 206 has what is left.
