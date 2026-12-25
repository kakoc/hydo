# Zero bytes at the end of an appended file after a power cut

This example tests whether hydo's power cut leaves a file in a state that a real disk and a real
ext4 cannot leave. Bug campaign Y found that Redis could not start after every power cut of
`disk=cut` in two examples (Svix and BullMQ with Redis, 17 of 17 cuts). Redis's append-only file
ended in zero bytes inside its size, and Redis stopped with `Bad file format reading the append
only file`. The answer of Milestone 554 (tentative number) is that real ext4 leaves the same
zeros, and hydo's cut keeps only states that a real disk can keep.

`src/main.rs` is appendsync. It appends 64-byte records with `write()` and calls `fdatasync()`
once a second, as Redis does with `appendfsync everysec`. After each sync it stores the number of
records that the sync covered, synced too. At its next start it reports the log's size, its whole
records, the synced count, and the zero bytes inside the size. The four manifests run it in three
modes and on two mounts:

- `hydo.yaml`: the threaded mode, Redis's way. A second thread calls `fdatasync()` while the main
  thread appends a record every 2 ms.
- `hydo-serial.yaml`: the serial mode. One thread appends, and once a second it syncs.
- `hydo-other.yaml`: the serial mode beside a second program that appends to another file and
  calls `fsync()` every 100 ms, as a database on the same disk does.
- `hydo-journal.yaml`: the threaded mode on a data disk mounted with `data=journal`.

The check `aof.synced_kept` fails when a synced record is missing. The check `aof.no_zero_tail`
fails when the log has a zero byte inside its size.

## The runs under hydo

All runs used the published hydo 0.15.1 Linux tarball, installed with `install.sh --no-module`.
Its disk code is the same as `main` at `9f4aa8127`. The hvx runs were on the bare-metal machine
on 2026-12-25 (the tarball's sha256 `cab737e3…`). The KVM runs were on a GitHub runner (workflow
run 51729366314). Each manifest ran 18 schedules on hvx and 16 on KVM. A schedule that ran twice
gave the same fingerprint both times on each engine.

| manifest | hvx: cuts with zeros | KVM: cuts with zeros |
|---|---|---|
| `hydo.yaml` (threaded) | 2 of 12: `C=3` 64 bytes (`a0f580ff…`), `C=7` 128 bytes (`62974644…`) | 1 of 9: `C=7` 64 bytes (`d57b5a22…`) |
| `hydo-serial.yaml` | 0 of 12 | 0 of 9 |
| `hydo-other.yaml` | 4 of 12: `C=3` 3968 bytes (`4d2af3e0…`), `C=5` 4032 (`a0bbb171…`), `cf=20` 1920 (`74fa1815…`), `cf=40` 3968 (`48af2353…`) | 9 of 9, 192 to 2816 bytes (`C=9` `fb4c9627…`) |
| `hydo-journal.yaml` | 0 of 12 | 0 of 9 |

The cuts were `disk=cut dseed=0 | run C=<k>` for k = 3, 5, …, 19, and on hvx also
`disk=cut dseed=0 cf=<k> | run` for k = 20, 40, and 60. The run without faults passed for every
manifest. These facts hold for every run:

- No synced record was lost. `aof.synced_kept` held in all 136 runs.
- The zeros start where the synced records end and run to the end of the log. The log's size is
  a multiple of 4096 in the mode `other`, so the zeros fill the rest of the log's last block.
- With `disk=none`, a disk without a write cache, the cuts at `C=4`, `C=8`, `C=12` and `C=16`
  also left zeros in all 4 KVM runs of `hydo-other.yaml` (`b62ea21d…` at `C=4`). The zeros do
  not come from the write cache.

## The same appends on a real kernel, without hydo

`native/logwrites.sh` runs the same program, and Redis 7.4.1, on the runner's own kernel (Linux
7.0) and ext4. The ext4 file system has the features of hydo's data disk and sits on the device
mapper's log-writes target. That target logs each write that the disk completed when a flush
comes after it. So the log up to a flush is what a disk with a volatile write cache keeps when
the power goes right after that flush, the same state that `disk=cut` keeps. The script replays
the log up to each flush and each FUA write (a write that the disk stores before it answers),
mounts a copy, and reads the log. Workflow runs 51728870795 and 51729545454 gave these numbers,
for 30 seconds of appends each:

| what ran | mount | points checked | points with zeros |
|---|---|---|---|
| appendsync, threaded | `rw` | 89, and 89 in the second run | 2, and 2 |
| appendsync, serial | `rw` | 89 | 0 |
| appendsync, other | `rw` | 342 | 263 |
| appendsync, threaded | `rw,data=journal` | 195 | 0 |
| Redis, one `INCR` every 2 ms | `rw` | 68 | 0 |
| Redis, one `INCR` every 2 ms, beside appendsync in the mode other | `rw` | 378 | 324 |
| the same | `rw,data=journal` | 373 | 0 |
| Redis under `redis-benchmark` | `rw` | 16 | 0 |

In all 1663 points no synced record was lost. Each of the 591 zero runs lay in the file's last
4 KiB block and ran to its end; the longest had 4052 bytes. Redis's own file
`appendonly.aof.1.incr.aof` ended in zeros at 324 points, so Redis would stop at its next start
there.

## Why ext4 leaves the zeros

In Linux 6.6.35, the guest's kernel, `ext4_da_do_write_end` (`fs/ext4/inode.c`) handles a write
that extends a file. Take a write that ends inside a block that the file already has on the
disk. The function sets the inode's on-disk size at once and adds the inode to the running
journal transaction. It does not put the block's data on the transaction's list of data to write first.
That list holds only newly allocated blocks (`ext4_map_blocks`). So any journal commit can store
the new size before the appended bytes reach the disk:

- the commit that another file's `fsync()` causes, in the mode other and next to a database;
- the commit of an `fdatasync()` that ran while another thread appended, in the threaded mode;
- the commit that the journal makes every 5 seconds.

A power loss after such a commit and before the next writeback leaves the size with the old
bytes of the block, which ext4 wrote as zeros. ext4 without delayed allocation (`nodelalloc`)
sets the size the same way in `ext4_write_end`. With `data=journal` the data and the size go
through the journal in one transaction, and no run left zeros. Redis's loader (`src/aof.c`,
line 1481 in 7.4.1) stops at a byte that is not `*`, and `aof-load-truncated yes` covers only a
file that ends early. Users report the same zero-filled files after real power outages in
redis/redis#5177 (open since 2018) and valkey-io/valkey#1148.

## Try it

```sh
./build.sh x86_64                        # the static program in bin/appendsync
hydo build hydo-other.yaml
hydo run "disk=cut dseed=0 | run C=9"    # VIOLATION [aof.no_zero_tail] on KVM
sudo native/logwrites.sh other 30 rw /mnt/lw   # needs dm-log-writes; prints a SUMMARY line
```
