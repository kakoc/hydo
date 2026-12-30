# A race between threads of one process: results

This example is the proof of the race finder's thread part (Milestone 565, tentative number;
`docs/design/race-finder.md`, the section "Races between threads of one process"). `seats`
(`src/main.rs`, Rust) sells the 20 seats of one show over HTTP. Each connection is served by a
thread of its own, and the threads share the count of free seats in memory. A sale reads the
count, stamps the sale with the time, writes a log line, and stores the count less one, without a
lock. The workload starts up to 4 sales at once, and the check `final_seats` fails when a seat is
sold twice. The build parameter `lock=--lock` makes the fixed version, which holds the sale under a
mutex.

## How to run it

```sh
./build.sh                                   # bin/seats: Rust 1.90.0 with the musl target
cd hydo && hydo build hydo.yaml
hydo explore --strategy races --preempt --seeds 1-40                 # hvx, one vCPU
hydo explore --strategy races --vcpus 4 --turns --seeds 1-40         # KVM, four vCPUs
```

## The explorations

Each exploration ran seeds 1 to 40 with this branch's hydo over the 0.16.0 release. The hvx runs
were on the bare-metal machine (the image `5412bf2a…`). The KVM runs were on GitHub's runners (the
workflow run `52693148052`). The cells are the runs that sold a seat twice.

| engine and options | the race | the version with the lock |
|---|---|---|
| hvx, one vCPU, `--preempt` | 0 | |
| hvx, one vCPU, `--strategy races --preempt` | 3 (seeds 4, 12, 29) | 0 |
| KVM, one vCPU, default, with and without `--preempt` | 0, 0 | |
| KVM, one vCPU, `--strategy races` | 2 (seeds 1, 22) | |
| KVM, one vCPU, `--strategy races --preempt` | 2 (the same seeds) | 0 |
| KVM, 4 vCPUs, `--turns` | 0 | |
| KVM, 4 vCPUs, `--strategy races` | 0 | |
| KVM, 4 vCPUs, `--strategy races --turns` | 4 (seeds 1, 10, 14, 26) | 0 |

On hvx, the default strategy and `--strategy races` without `--preempt` sold no seat twice in
seeds 1 to 20 of an earlier build.

## The replays

On hvx each failing schedule ran twice more with `hydo run`. Each gave one fingerprint:

| schedule | verdict | fingerprint |
|---|---|---|
| seed 4: `pp=65536 \| run N=seats@0-20:slot,40ms W=f3c4af12,p4,q4,r300` | 21 tickets, seat 1 twice | `f1ee81547bb3b56a` |
| seed 12: `pp=16384 \| run N=seats@0-20:slot,20ms W=0e98a171,p4,q4,r300` | 23 tickets, seats 7, 8, and 10 twice | `e28f6e58e9844a7f` |
| seed 29: `pp=16384 \| run N=seats@0-20:slot,40ms W=6bda577a,p4,q4,r300` | 21 tickets, seat 4 twice | `36aa4dd16b3cb401` |
| the minimal schedule of seed 4 | 12 tickets, seat 12 twice | `7fee168d5396e7e3` |
| the minimal schedule of seed 12 | 18 tickets, seats 7, 8, and 10 twice | `445f15cffa0f6d79` |

The minimal schedule of seed 4 is `disk=none dseed=0 pp=65536 | run N=seats@0-5:slot,40ms` with
12 sales in rounds of 3 or 4. Without its slots or without `pp=` the run passed. On KVM with 4
vCPUs, the minimal schedule of seed 1 is `disk=none dseed=0 q=26 | run N=seats@0-10:slot,5ms` with
its composition, and its two confirmations gave `83413b1079ec7ded`.

## Summary

seats (Milestone 565, tentative number): `hydo/onboard/examples/seats` (RESULTS.md). A ticket
office in Rust whose request threads share the free count in memory without a lock. It is the
proof that `--strategy races` with thread timing finds a race between threads of one process:
3 of 40 seeds with `--preempt` on hvx, 4 of 40 with `--vcpus 4 --turns` on KVM. The default
strategy and the version with a lock never failed, and every failure replayed.
