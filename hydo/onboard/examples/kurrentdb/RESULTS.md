# The KurrentDB cluster under hydo

KurrentDB (github.com/kurrent-io/KurrentDB, formerly EventStoreDB) is an event store in C#. A
cluster of three nodes elects a leader, and an append is acknowledged once a majority wrote it. An
append can name the revision that the stream must have. An append with an expected revision and a
fixed event ID is idempotent: sent again, it is answered as written. The promises under test
are that every acknowledged append stays, once, at its revision, and that every node holds the same
stream.

## The short answers

- **What was found?** Nothing.
- **Where does the folder come from?** Bug campaign Z imported `compose/docker-compose.yml` with
  `hydo compose` and wrote the test client `kdc` (`hydo-client/`, KurrentDB's Go client) by hand.

## The version

KurrentDB 24.10.17 of the 24.10 LTS line (tag `v24.10.17`), the image
`eventstore/eventstore:24.10.17`, pinned in `hydo-compose.lock.json`. The newest release, 26.2.3,
stops a cluster of several nodes without a license. Its log says "A license is required to use the
Multi-Node Cluster feature." So the free cluster runs on the 24.10 line. `compose/docker-compose.yml` is the
documented three-node cluster in insecure mode.

## The workload and the checks

- `first_kdc_init` waits until the cluster has a leader that takes an append.
- `parallel_driver_shared` appends the event `e-<id>` to the stream `acct` with the revision that it
  read last. On a conflict it reads again. After an append without an answer, it looks for its
  event before the next try.
- `parallel_driver_own` appends the event `o-<id>` to its own stream `s-<id>` with the expected
  state `NoStream`, and retries with the same event ID.
- The check `checks/final_events` (`kdc check`) reads `acct` from the leader and from every node on
  its own. It fails when an acknowledged event is missing, has another revision, or is there twice.
  It also fails when a node holds another stream or never answers.
- The group `nodes` with `primary: /bin/kdc leader` lets a schedule aim at the leader.
- `native/probe.sh` runs the same Compose setup on Docker, without hydo.

Three settings come from this campaign's runs:

- The data disk has 4096 MiB. Each node preallocates chunk files of 256 MiB, and with the import's
  768 MiB a recovering node stopped with the error "because the disk was full."
- The client files hold the client twice, because hydo sizes the client partition from the files.
- The client connects again after every failed try: a Go client whose discovery failed stays
  closed.

## How to run it

Run these commands in a clone of KurrentDB at the tag `v24.10.17`, with hydo 0.15.1 installed:

```sh
cp -r <hydo checkout>/hydo/onboard/examples/kurrentdb/. .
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
| `hydo explore --seeds 1-40` (an earlier client) | 20 failed. No run without a disk fault failed. The 8 power cuts on an honest disk failed only because of the client and the disk size of the preceding section. 6 had `disk=ioerr` and 6 `disk=lying` |
| the 8 power cuts again with the final client and disk, each twice | OK |
| the run without faults | OK |
| `native/probe.sh`: kills and a pause of the leader, 4 clients | OK: 704 acknowledged appends, none lost, none twice, the nodes equal |
