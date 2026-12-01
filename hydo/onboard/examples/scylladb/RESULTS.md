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

### 1. Held back: an applied lightweight transaction is missing on two replicas after a power cut

Seed 1 of the first exploration failed `final_lwt`: `c1: v=4 but log holds 3 ids`, `the
acknowledged c.c1.0.x32 is not in log`, and the three later transactions of c1 one place too
early in `log`. The first applied transaction of c1 (`x32`, `v` from 0 to 1) is gone from the
result, although the later ones read `v = 1` from it.

The schedule is `disk=cut dseed=0 | run K=n2@1+8 N=n2-*@34-39:loss,72% C=40 P=n1@12+1 T=20:30
W=3e71cf9e,p1,q3,r2000 L=n1@11+3`. n2 is killed before step 1 and starts again before step 9, n1
loses its power at step 11, n2's links lose 72% of their packets in steps 34 to 39, and the whole
guest loses its power before step 40 with a volatile disk cache.

- It gave `fp=f1e24aa2cd8a58a0` in the exploration and in a `hydo run` of the same image.
- Without the clock step it fails the same way (`fp=b83d6acbca953bf2`).
- Without the power cut (`fp=363f31ba4cd20125`), without n2's kill (`fp=7af03fad5f98d28d`), or
  without n2's packet loss (`fp=f544a65025338678`) it passes.

`SELECT * FROM MUTATION_FRAGMENTS(ks.cas)` on each node at the end of the run shows x32's list
cell only on n3, in an SSTable written before the cut. n1 and n2 hold x48, x57 and x69 in the
SSTable that the commit log's replay flushed at the recovery boot, and the initial row in an
older SSTable, but not x32. So a read at QUORUM through n1 returns `[x48, x57, x69]` and through
n2 `[x32, x48, x57, x69]`: the result depends on the coordinator. The operator's tablet repair of
`ks.cas` started at 00:01:33, just before the cut, while n2's links were lossy.

The cause is not found. Two replicas lost a write that their commit logs had held: either the
segment that held it was released after a memtable flush whose SSTable did not survive the cut,
or the write never reached the second replica's commit log. It is held back until the cause is
known. The schedule is not saved as a regression: the client fix of the read-back moved the
timing, and the same schedule passes on the final image (see "Without faults, and the
regressions").

## Not judged

- **A segmentation fault at the start.** In two of the first runs `scylla` ended with a
  segmentation fault right after its start on two of the three nodes ("si_addr:
  0000000000001a90, ip: 0000000003288095", a reactor's thread-local pointer that is null), and
  started cleanly the next time. The program has no symbols, so the place was not named.
  `hydo/scylla-start.sh` starts it again; no node log read after `fs.aio-max-nr` was raised shows
  the crash again.
- **Five false failures of the first exploration.** Seeds 4, 5, 7, 9 and 10 failed `final_lwt`
  with "not read at SERIAL": the read-back read only the counters with a transaction in the run.
  It reads every counter now. Four of the five schedules had clock steps back of 1 or 30 days.

## The duplicate searches

`gh search issues` in scylladb/scylladb on 2026-12-01: "lwt list append", "lwt list", "paxos
list", "serial read timeout", "lwt clock", "paxos clock skew", "lwt power", "cas list element".
Nothing about an applied lightweight transaction lost after a power loss. Related, not the same:
#6181 (open, rows that timed-out LWT inserts missed are not repaired), #6846 (closed, list
appends reordered across coordinators), #16261 (open, LWT timeouts under contention).

## The explorations

TODO

## What hydo lacked

- **PCLMULQDQ in the guest's CPU.** `scylla` 2026.4.0 is built for x86-64-v3 and stops at once
  with SIGILL on the default guest CPU. With `guest.cpu: v3` it stops with "Scylla requires a
  processor with SSE 4.2 and PCLMUL support" (`main.cc:492-497`): hvx's v3 CPUID lists AVX2 but
  not PCLMULQDQ, although the host's processor runs the instruction. The example runs the image's
  program with that one check skipped (`hydo/patch-scylla.sh`, six NOPs at one jump). The first
  diagnosis, "killed by SIGILL", did not name `guest.cpu: v3`.
- **Memory on a shared host.** Several runs ended `ERROR harness boot vm` with `HVX_SET_DISK: Out
  of memory (os error 12)` in `engine.log` while other sessions' guests ran, and one exploration
  ended with status 141 after its workers stopped making progress. The diagnosis does not say
  that the host lacked memory. The campaign ran each run behind a gate on `MemAvailable`.
- **The image of a finding after a client change.** A client fix moved every fingerprint, and the
  exploration's first failure passed on the new image. Rebuilding the old client from its commit
  gave the exploration's image again (`fp=f1e24aa2cd8a58a0` as in the exploration), but only after
  a copy of the folder of 4 GB: `hydo build` keeps one image per folder and name.
- **Builds on a busy disk.** A full build of the 960 MiB root and three file systems of 640 MiB
  took 12 to 25 minutes on the shared machine. The client partition made a client change take
  seconds.

## Summary (moved from AGENTS.md)

TODO
