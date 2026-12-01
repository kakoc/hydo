# ScyllaDB under hydo: a cluster of three nodes with lightweight transactions

ScyllaDB (github.com/scylladb/scylladb) is a wide-column database that speaks CQL. A keyspace's
data is replicated over the nodes with a replication factor, and each statement asks for a
consistency level (ONE, QUORUM, ALL). Lightweight transactions (`IF` conditions) run Paxos among
the replicas and read at SERIAL. This example runs a cluster of three nodes from the official
image in one guest of hvx on the bare-metal machine, and looks for bugs that nobody reported.

## The short answers

- **What was found?** TODO
- **What held?** TODO
- **What did hydo lack?** TODO

## The version

ScyllaDB 2026.4.0, the newest release on 2026-12-01 (tag `scylla-2026.4.0`, image of
2026-11-26), from the official image `scylladb/scylla:2026.4.0` (amd64
`sha256:3f3f6f8d5a7609bdcf9c9bd6a4e0162aa6173d6715bc392547d9ae655bf6e2b8`). The runs used hydo
built from the campaign's tree (0.9.0 and the milestones after it) on hvx.

## The promises

Unconfirmed by the owner; taken from ScyllaDB's documentation:

- A write acknowledged at QUORUM or ALL is on that many replicas; with `commitlog_sync: batch` it
  is synced to each one's commit log before the answer.
- A logged batch takes effect for all its statements or for none.
- Lightweight transactions are linearizable: each conditional update of a partition sees the
  result of every one before it, and a read at SERIAL sees every one that completed.
- A deleted row does not come back.

## The project

`hydo/hydo.yaml` is written by hand. Each node runs the `scylla` program with the arguments that
the image's entrypoint gives it for `--smp 1 --memory 768M --overprovisioned 1 --developer-mode
1`, and keeps `/var/lib/scylla` on a file system of its own. The keyspace `ks` has replication
factor 3 and the image's default tablets. The changes are listed at the top of `hydo/hydo.yaml`:

- `commitlog_sync` is the build parameter `sync`, `batch` by default, so that an acknowledged
  write is synced. ScyllaDB's default, `periodic`, syncs every 10 s, so a power cut of every
  replica loses up to 10 s of acknowledged writes by design.
- The schema commit log's segments are 32 MiB, to fit the small disks.
- The REST API listens on each node's address, for the client's readiness check, repair, and
  compaction.
- `guest.cpu: v3`, and the `scylla` program without its start-up check of the CPU's PCLMULQDQ
  flag (`hydo/patch-scylla.sh`, "What hydo lacked").
- `hydo/scylla-start.sh` starts `scylla` again when it ends by a signal within 30 s of its start
  ("Not judged").
- `fs.aio-max-nr` is raised to 1,048,576 in each node's `setup:`: seastar asks for 66,563 AIO
  events per node, and three nodes need more than the kernel's default of 65,536.

The guest has 4,096 MiB.

## The workload

The test client `scy` (`../client`, Go, ScyllaDB's fork of gocql, one statement per command, no
retries, one node as the coordinator) writes the table `kv(k text, v text)` and the counters of
the table `cas(k text, v int, log list<text>)`:

- `parallel_driver_insert`, `parallel_driver_update`, `parallel_driver_delete`,
  `parallel_driver_reinsert`, at QUORUM or, one in four, at ALL. Each write of a key carries a
  client timestamp larger than every earlier one of that key, so that the order of the writes is
  the client's order whatever the clocks do;
- `parallel_driver_batch`: a logged batch of 2 or 3 new keys;
- `parallel_driver_cas`: a read of a counter at SERIAL, then `UPDATE cas SET v = n+1, log = log
  + [id] WHERE k = ? IF v = n`;
- `anytime_read`: a read of a counter at SERIAL, with its start and end;
- `serial_driver_repair` and `serial_driver_compact`: an operator repairs the keyspace, or
  flushes it and runs a major compaction on one node.

An answer without an error acknowledges; a lightweight transaction only with `[applied]` true.
`Unavailable`, a refused connection, and `[applied]` false fail. A timeout, a write failure and
no answer leave the outcome unknown.

## The checks

- `writes` (a messages check with `acked_outcome`): the read-back reads every key at ALL and
  every counter at SERIAL, and writes each write's final state.
- `final_lwt`: each counter's `v` equals the length of its `log`, no id is in `log` twice, each
  acknowledged transaction's id is at the place of the value it read, no transaction answered
  `[applied]` false is in `log`, and no read at SERIAL saw a value older than a transaction that
  ended before the read started.
- `final_batch`: a batch whose answer was lost took effect for all its rows or for none.
- `eventually_serves`: within 120 s of the heal, a write at ALL through each node is
  acknowledged.

## Without faults, and the regressions

TODO

## What was found

TODO

## Not judged

TODO

## The duplicate searches

TODO

## The explorations

TODO

## What hydo lacked

TODO

## Summary (moved from AGENTS.md)

TODO
