# Each service's resources at its exit and at the verdict (Milestone 406)

Status: built on hvx (Milestone 406, tentative number) and on the Mac engine (Milestone 418,
tentative number). The code reads the KVM engine's kernels too, but no KVM run was made.
[Left for later](#left-for-later) lists the rest.

Four onboardings spent one to three `hydo inspect` sessions to learn what a service used
when it failed. CockroachDB's first node stopped with exit status 6 because its own
file system was full. Garnet's replica gathered 90 threads while its peers kept 16 to 20.
Prometheus's first clean run stopped every compaction with `no space left on device`, and the
only sign was 8 lines of its error log. ClickHouse's Keeper spun two threads. Each answer was a count that the guest kernel
had all along.

A resource account is the list of these counts at one stop of a run. For each service of the
manifest it holds:

- the processes that write the service's log, their threads, their resident memory, and their
  open files;
- the use of the data disk's file system and of each service's own file system
  (`storage: {dir:, size_mib:}`), as `df` shows it.

`hydo run` prints the account at the verdict, keeps every account in `result.json`
(`resources`), and names a full file system among the run's warnings. The diagnosis names a full
file system first, and a service with far more threads than the services that run the
same program.

## Decisions

1. **The host reads the counts from the stop's state.** At a stop the engine writes every vCPU's
   registers and the guest's RAM to a file (`DUMP`, Milestone 383,
   [inspect-stacks.md](inspect-stacks.md)). The command only reads the guest. The host then
   reads the file with `hydo_contracts::stacks::resources`, and deletes it. No command reaches
   the guest, and the control transcript does not change, so no fingerprint moves. The other
   way was a probe in the guest, such as `HYDO_COST`'s script
   ([cost-tracking.md](cost-tracking.md)). A probe is guest work, and it moves the run's clock
   and its fingerprints.

   Since Milestone 511 (tentative number) the Mac engine reads the account itself
   (`RESOURCES <file>`). It runs the same reading over the guest RAM in its own memory, with the
   `System.map` and `.btf` beside its kernel, and writes only the account to the file as JSON.
   On the Mac the dump's writes and the host's delete of the file took about 100 ms of each
   run's end. The KVM engine reads it the same way since Milestone 534 (tentative number), over
   its RAM on both sides of the PCI hole. Since Milestone 537 (tentative number) hvx reads the
   account itself too. It parses the kernel's `System.map` once per engine. It keeps the BTF of
   the kernel's image after the first account. On the bare-metal machine a dump of a guest of
   1 GiB and the host's read of it took about 0.65 s. The account in the engine takes about
   0.06 s. Since Milestone 539 (tentative number) hvx reads guest RAM of more than 3 GiB in place
   too: the low block and the block past the MMIO hole lie one after the other in the RAM it
   maps, as the two ranges lie in the dump's file. An engine that refuses `RESOURCES`, such as an
   older engine program, gets a `DUMP`.
2. **The account comes at each service's exit and at the verdict.** The host link
   (`hydo_control::lockstep_link`) reads an account before the controller acts at a stop where
   the agent reports a service's `exit`, and at the stop where the verdict ends the
   conversation. An exploration's runs read it too (`events.jsonl`). A service that ends with the same status again in the same conversation is not
   read again, so a service that stops at every start costs one reading. A run reads at most 8
   stops; the verdict's stop is always one of them.
3. **A process belongs to the service whose log it writes.** The agent starts each service with
   its output in `<run dir>/<service>.log`, so the process's file descriptor 1 names the service.
   A child with its output elsewhere belongs to the service that its `HYDO_SVC` names. The
   environment alone is not enough: the workload's processes inherit `HYDO_SVC` of the last
   service started. `hydo run --memory` (Milestone 239) uses the output's file too.
4. **The counts are the kernel's own.** For each thread group of the task list
   (`init_task.tasks`):
   - the threads are the members of `signal->thread_head`;
   - the resident memory is `mm->rss_stat` (file, anonymous, and shared memory pages), each a
     per-CPU counter summed over the CPUs, as `get_mm_rss` sums them;
   - the open files are the bits set in `files->fdt->open_fds`.
5. **A file system's use is what `statfs` gives.** Hydo reads each ext4 `super_block` of the
   kernel's list `super_blocks`:
   - the size is the on-disk superblock's block count less the overhead;
   - the free blocks are `s_freeclusters_counter` less the delayed allocations;
   - the space a process without privileges can still write leaves out the reserved blocks.

   These are the numbers `df` prints. A file system counts as full at 95 % of its size, where ext4's default reserve
   starts, or with no free inode. The device's name maps to the manifest: the data disk is
   `vda2`, and the own file systems are `vda5`, `vda6`, and on, in the manifest's order
   ([storage-faults.md](storage-faults.md)).
6. **ext4's layouts come from the kernel's BTF, also when ext4 is a module.** hvx's guest kernel
   loads ext4 as a module, so `struct ext4_sb_info` is not in the kernel's own BTF. The kernel
   keeps each module's BTF in memory (the list `btf_modules`, each `struct btf` with its
   `data`). That BTF is split BTF: its type numbers and its strings continue the kernel's. Hydo
   reads it on top of the kernel's (`Btf::parse_split`). The KVM kernels have ext4 built in, and
   their `<kernel>.btf` holds every layout, and so do the Mac kernels' (ext4 built in, no
   modules).
7. **The account needs the kernel's symbols beside the kernel.** As for `hydo inspect stacks`,
   the reading needs `<kernel>.System.map` (and on KVM and the Mac `<kernel>.btf`). Without the map, no
   account is read and the run's files do not change. `HYDO_RESOURCES=0` turns the account off.

## What a run shows

The Garnet example's finding A (`hydo/onboard/examples/garnet`, regression
`replica-hangs-after-a-kill-during-a-checkpoint.schedule`), on the image `fs`:

```text
RESULT one fp=e12c7c93adf9d46c ... verdict=HYDO-ORACLE: VIOLATION [converge] not satisfied 124.37s after heal, ...
hydo: resources at the verdict (run:6315084):
hydo:   g1             107 MiB resident, 19 threads, 174 open files (3 processes)
hydo:   g2             171 MiB resident, 16 threads, 171 open files (1 process)
hydo:   g3             207 MiB resident, 16 threads, 173 open files (1 process)
hydo:   g4             127 MiB resident, 90 threads, 243 open files (1 process)
hydo:   g5             156 MiB resident, 18 threads, 172 open files (1 process)
hydo:   g6             177 MiB resident, 20 threads, 180 open files (2 processes)
hydo: resources: also read at 1 service exit (result.json "resources")
hydo: likely: g4 had 90 threads at the verdict (run:6315084), far more than the 16 to 20 of the other services that run GarnetServer: ...
```

## The proof

On the bare-metal machine with hvx, with the 0.9.0 release's guest files and the kernel's
`System.map` beside its `bzImage` (`docs/HISTORY.md` Milestone 406 has the runs):

| Case | What the account gave | Fingerprint |
|---|---|---|
| CockroachDB's regression `the-first-node-fills-its-store-with-unflushed-wal-files` | roach1's own file system at 601 of 613 MiB, 0 KiB free, when roach1 exited with status 10, and at each later exit; roach2 and roach3 at 147 MiB | `ed76febb5d3a4af9`, the same without the account |
| Garnet's finding A | g4 with 90 threads, the other nodes 16 to 20 | `e12c7c93adf9d46c`, the value recorded with hydo 0.7.0 |
| Prometheus's first clean run without `--storage.tsdb.max-block-chunk-segment-size` | not full: 2 of 487 MiB used. The warning links 8 lines of `preallocate: no space left on device` with the 450 MiB free | `7b70b7111bdd88b3`, twice |
| The pinned reproducer on `rel080`'s two images | the verdict's and one exit's accounts | `db33d71069816103` and `c421af1ccb714225` with the account, and the same without it |

The Prometheus server asks for 512 MB at once, and ext4 refuses that whole on 488 MiB. So its
file system never fills, and the account cannot name a full one. The warning names the cause.

On the Mac (Milestone 418), `Image-explore-io.System.map` and `Image-explore-io.btf` lay beside
the kernel. The release's Redis example and Ledger example (with a spin) gave each of their 9
recorded fingerprints with the account and with `HYDO_RESOURCES=0`. A small example whose
service fills its own file system of 64 MiB showed it full:

```text
RESULT one fp=91380984110a8c58 ... verdict=HYDO-ORACLE: OK invariants=1 held (writer.room: )
hydo: warning: writer's own file system (/data/part) was full when writer exited with status 1 (run:268): 42 MiB of 43 MiB used, 0 KiB free; ...
hydo: resources at the verdict (run:406):
hydo:   writer         1 MiB resident, 2 threads, 6 open files (2 processes)
hydo:   idle           892 KiB resident, 2 threads, 6 open files (2 processes)
hydo:   the data disk's file system (/data, vda2): 24 KiB of 43 MiB used, 39 MiB free
hydo:   writer's own file system (/data/part, vda5): 42 MiB of 43 MiB used, 0 KiB free, FULL
```

The run gave `91380984110a8c58` with the account and without it. ext4's journal and its
metadata take 21 of the 64 MiB.

## Left for later

- No KVM run was made. The KVM kernels' layouts (`<kernel>.btf`) hold every member the reading
  needs, with and without SMP, but no KVM host was reachable for this milestone.
- Since Milestone 419 the releases ship the hvx kernel's `System.map` and both files of the KVM
  and Mac kernels of the fingerprint epoch 7, so an installed hydo reads the account. An image
  whose KVM or Mac kernel is of the epoch 6 or before gets no account (open item 220).
- Every engine reads the account without a dump since Milestone 539 (tentative number). The
  Mac engine does since Milestone 511, KVM since Milestone 534, and hvx since Milestone 537. hvx
  reads guest RAM of more than 3 GiB so since Milestone 539. Before, on KVM, the dumps took 1.06 s of 57
  Redis runs (Milestone 500). An older engine program that refuses `RESOURCES` still gets a
  `DUMP`, which leaves out the pages of zeros.
- The account comes at the exits and at the verdict only. Counts at chosen stops, to show a
  growth within one run, are the next step (Milestone 2b of the evidence).
- Only ext4 file systems are read. A tmpfs, the root's read-only file system, and an ext2 data
  disk of an old image are left out.
