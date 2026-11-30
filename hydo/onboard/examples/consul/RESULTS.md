# Consul under hydo: a datacenter of three servers

Consul (github.com/hashicorp/consul) is a service catalog and a key-value store. Its servers keep
the catalog, the key-value store and the sessions in one Raft log, and a follower forwards every
write to the leader. This example runs a datacenter of three servers from the official image in
one guest of hvx on the bare-metal machine, and looks for bugs that nobody reported.

## The short answers

- **What was found?** One candidate, not posted. **A clock effect: a server that restarts after
  its wall clock moved forward by more than 7 days never starts again.** A server writes the
  wall-clock time into `server_metadata.json` at its start and then once an hour. At every start
  it refuses to run when that time is more than `server_rejoin_age_max` (168 h) behind the wall
  clock. The check means "offline for more than 7 days", but it also fires for a server that was
  down for 2 s after a forward step of the clock. The server then exits at every restart, and its
  log advises wiping the data directory. After the same step, a power cut of the whole guest
  leaves no server that starts (`regressions/`, two schedules).
- **What held?** Every acknowledged put, check-and-set, delete, check-and-set delete and
  transaction ended as acknowledged. Every consistent read returned the last acknowledged value,
  and every server's own copy agreed after the heal. Every session with a TTL of 10 s ended, and
  every server took writes after the heal. That held under kills, pauses, partitions, one-way
  loss, one server's power loss, power cuts of the whole guest with a write cache, and clock
  steps forward of up to a day and back of up to 30 days, in 160 blind schedules. It also held
  with a Raft snapshot every few seconds and a log cut to 16 entries behind it, and with the
  BoltDB store.
- **What did hydo lack?** Nothing that stopped the work (section "What hydo lacked").

## The version

Consul 2.1.0, the newest release on 2026-11-30 (tag `v2.1.0`, commit `881572b`), from the
official image `hashicorp/consul:2.1.0` (amd64
`sha256:2106c7472cefbf434777bd508936b2786662d38e77e52ca1c5588d3d73b8f602`). The code of the
finding is the same on `main` at `239fd096b8` (2026-11-30). The runs used the released hydo
0.9.0 on hvx.

## The promises

Unconfirmed by the owner; taken from Consul's documentation:

- A write to the key-value store that a server answered `true` is committed in Raft on a majority
  of the servers.
- A check-and-set (`?cas=<index>`) applies only when the key's index is still `<index>`; `false`
  means nothing changed. A transaction applies all its operations or none (409).
- A read with `?consistent` returns the latest committed value.
- A session with a TTL that its client does not renew is invalidated within twice its TTL, and its
  locks are released (`behavior: release`).
- `server_rejoin_age_max` keeps a server that was offline for more than 7 days from rejoining.

## The project

`../docker-compose.yaml` has the shape of Consul's production deployment of a datacenter's
servers: three server agents, each a Raft voter (`-bootstrap-expect=3`), joined with
`-retry-join`, and each with a data directory of its own. `hydo compose` imported it. The changes
are listed at the top of `hydo/hydo.yaml`:

- each server's `/consul/data` is an ext4 file system of its own (`storage:`), the target of `L=`;
- the readiness check asks each server's `/v1/status/leader` with the test client;
- the servers start together, as Compose starts them;
- `CONSUL_LOCAL_CONFIG` turns off the update check, which needs the network, and names the
  Raft log's backend and its snapshot settings. Consul's defaults are the build's defaults.

The guest has 1,536 MiB. Build parameters:

| parameter | default | what it does |
|---|---|---|
| `logstore` | `default` | `raft_logstore.backend`: Consul's default is the write-ahead log (`wal`) for a new data directory; `boltdb` is the older store |
| `snap`, `trail`, `snapint` | `16384`, `10240`, `30s` | `raft_snapshot_threshold`, `raft_trailing_logs` and `raft_snapshot_interval`; `32`, `16` and `5s` make the servers take a snapshot every few seconds |

## The workload

The test client `csc` (`../client`, Go, net/http, one request per command, no retries) writes keys
of the key-value store through a server that the seed picks:

- `parallel_driver_put` (a new or an existing key), `parallel_driver_cas` (a consistent read,
  then `PUT ?cas=<ModifyIndex>`), `parallel_driver_delete`, `parallel_driver_cdel` (a consistent
  read, then `DELETE ?cas=<ModifyIndex>`), and `parallel_driver_txn` (2 or 3 new keys in one
  `PUT /v1/txn`);
- `parallel_driver_lock`: a session with a TTL of 10 s takes one of three lock keys. Half of the
  commands then release the lock and destroy the session; the others leave both, as a client
  that stopped does;
- `anytime_read`: a consistent read of a key with no write in flight.

One command at a time writes a key, and a key whose write had an unknown outcome is not written
again. An answer `true` (a transaction: 200) acknowledges a write. A check-and-set's `false`, a
transaction's 409, and `No cluster leader` fail it. Every other answer, a timeout and no answer
leave its outcome unknown, because the leader may still commit the write. Each key of a
transaction has its own send (`<cmd>#<i>`).

## The checks

- `writes` (a messages check with `acked_outcome`): the read-back waits until the three servers
  name one leader, reads every key at `?consistent`, and writes each write's final state. Every
  acknowledged write must end as acknowledged, unless a later write of the same key replaced it.
- `final_reads`: every consistent read during the run, also the read before each check-and-set,
  returned the last acknowledged value of its key.
- `eventually_converge`: within 60 s of the heal, every server's own copy (`?stale`) of every key
  equals the value at `?consistent`.
- `eventually_sessions`: within 120 s of the heal, no session of the run exists, and no lock key
  names a session that does not exist.
- `eventually_serves`: within 90 s of the heal, every server takes a write and reads it back.

## Without faults, and the regressions

`disk=none | run` passed twice with one fingerprint on the final default build
(`fp=d56d5f5c756bd5ae`), and on the first default build before the snapshot parameters were added
(`fp=10afe8f7ece86472`). 95 commands ran and 99 acknowledged writes were judged in each. It passed
once on `snap=32 trail=16 snapint=5s` (`fp=64dfa3f290470108`) and on `logstore=boltdb` with the
same snapshot settings (`fp=e1449fd4d58c3de3`).

| regression | finding | verdict | fingerprint on the final build |
|---|---|---|---|
| `server-refuses-to-start-after-a-week-long-clock-step.schedule` | 1 | ERROR `c2 restart failed` | `1fac346e4ede5283`, twice |
| `no-server-starts-after-a-clock-step-and-a-power-cut.schedule` | 1 | VIOLATION `service cannot recover (c1)` | `f37eb186c1b27c95`, twice |

The first ends with an error, not a violation, so its file expects its fingerprint.
`hydo repro --regressions` replays the second as expected.

## What was found

### 1. A clock effect: a server refuses to start for good after a forward step of more than 7 days

`disk=none | run T=10:605000 K=c2@12+2`: the clock steps forward 7 days and 200 s before step 10,
and c2 is killed before step 12 and started again 2 steps later. c2 exits at once, and at every
later start: "refusing to rejoin cluster because server has been offline for more than the
configured server_rejoin_age_max (168h0m0s) - consider wiping your data dir". The run ended
`ERROR c2 restart failed` twice with `fp=88e7d5e22edc6a81` on the first build, and twice with
`fp=1fac346e4ede5283` on the final build. With a step of 604,000 s, 800 s less than 168 h, the
same kill passed (`fp=a002492baa3d9653`), and so did a step of one day (`fp=4584e2852bff630b`).

`disk=cut | run T=10:605000 C=20`: the same step, then a power cut of the whole guest. In the
recovery boot no server starts, for the same reason. The run ended `VIOLATION service cannot
recover (committed data unrecoverable) (c1)` twice with `fp=9e9338b61c24e881` on the first build
and twice with `fp=f37eb186c1b27c95` on the final build; with a step of 604,000 s it passed
(`fp=def941c62956ddfe`).

The cause, in Consul 2.1.0 and on `main`:

- A server writes `time.Now().Unix()` into `server_metadata.json` at its start and then every
  hour, on Go's monotonic timer (`agent/agent.go:4753-4790`, `persistServerMetadata`; the reset
  of one hour at `:4764`).
- At every start, `checkServerLastSeen` (`agent/agent.go:4802-4820`, called at `:677`) refuses
  when `IsLastSeenStale` is true. That function compares the stored time with the wall clock
  (`agent/consul/server_metadata.go:26-31`). The limit is `server_rejoin_age_max`, 168 h by
  default and at least 6 h (`agent/config/default.go:61`, `agent/config/builder.go:1185`).

So the check measures how far the wall clock moved since the last write, not how long the server
was offline. A server that starts with a clock more than a week behind, and is restarted within
the hour after NTP steps the clock, never starts again, and the file is never rewritten. The
blind explorations found it 5 times, each with a step of a year: seed 25 with a power loss of
c2, seeds 57 and 103 with a power cut, and seeds 147 and 171 with a kill or a power loss. The smallest step that triggers it is just over `server_rejoin_age_max`,
which is not a step that NTP makes on a running host; it is the step after a boot with a stale
clock (a lost RTC time, a VM restored from an old snapshot). Related, open: #20722, where a
server refused after a restart of "a fraction of a second" and the cause was not found.

### Not bugs

- **Steps of the clock of up to a day, and backward steps of up to 30 days.** Consul measures its
  session TTLs, its lock delays and Raft's timeouts on Go's monotonic clock, so they held.
- **A power loss of one server, also `:strict` within the first seconds after provisioning.** A
  new server writes `node-id` without an fsync (`agent/nodeid.go:58-63`), but the servers of
  this example wrote it during provisioning, long before any fault. A server added to a running
  cluster was not tested.

## The duplicate searches

`gh search issues` and `gh search prs` in hashicorp/consul on 2026-11-30: "server_rejoin_age_max",
"refusing to rejoin cluster", "server_metadata.json", "last_seen_unix", "offline for more than
the configured", "rejoin age clock", "time jump". Related, not the same: #20722 (open: the same
refusal after a restart of "a fraction of a second", no cause found), #20110 (open: a request to
turn the check off for a single server), #19720 and PR #19935 (an empty `server_metadata.json`
after a crash, fixed), and PR #17171 (the feature). Nothing names a clock step.

## The explorations

All with `--strategy process --cluster-faults --no-shrink` on hvx; the last three also with
`--storage-faults`.

| seeds | build | failures | judged |
|---|---|---|---|
| 1-20 | the default build | 0 | |
| 21-80 | the default build | 2 | 2 finding 1 (steps of a year) |
| 101-140 | `snap=32 trail=16 snapint=5s` | 1 | 1 finding 1 |
| 141-180 | `logstore=boltdb snap=32 trail=16 snapint=5s` | 2 | 2 finding 1 |

The directed runs: a power loss of one server at steps 1 and 5, also `:strict`, and power cuts at
steps 3 and 20 passed (`disk=none | run L=c2@1+3:strict`, `disk=cut | run C=3`).

## What hydo lacked

- **A server added to a running cluster.** The servers start during provisioning, so a fault in
  a new server's first seconds (its `node-id`, its first Raft files) needs a workload that adds a
  server with an empty data directory. hydo has no operator's action that replaces a service's
  data directory during a run.

## Time

About three hours: one for the setup to a clean run, one and a half for the explorations and
directed runs, half an hour for the write-up. Each run took 7 to 12 s of engine time; an
exploration of 40 seeds took 8 to 10 minutes on one worker.

## Summary (moved from AGENTS.md)

**Consul with three servers (M408, tentative number).** Consul 2.1.0 runs as three servers from
the official image in one hvx guest of 1,536 MiB, in `hydo/onboard/examples/consul`
(RESULTS.md), imported with `hydo compose`. Each server's data directory is on a file system of
its own. A Go client writes the key-value store through any server: puts, check-and-sets,
deletes and transactions, judged by a messages check with `acked_outcome`. Other checks judge
consistent reads, every server's copy after the heal, sessions with a TTL and their locks, and
writes through every server. One candidate, not posted:

- A clock effect: a server writes its "last seen" time at its start and then every hour, and at
  its next start refuses to run when the wall clock is more than `server_rejoin_age_max` (168 h)
  past it. After a forward step of more than 7 days, a server killed 2 s later never starts again
  (`disk=none | run T=10:605000 K=c2@12+2`), and after a power cut no server starts
  (`disk=cut | run T=10:605000 C=20`). A step 800 s shorter passes.

Every acknowledged write held under kills, pauses, partitions, one server's power loss, power
cuts and clock steps up to a day forward. It held with frequent Raft snapshots, and with the
BoltDB store.
Open item 208 has what is left.
