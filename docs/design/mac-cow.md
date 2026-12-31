# Copy-on-write guest RAM on the Mac engine (design)

Status: built in Milestone 335 (tentative number), on by default. `HVM_RAM_SHARE=0` turns it off.
The code is `hydo/crates/hydo-hvm/src/mem.rs` (the RAM base), `serve.rs` (`xsnap_take` and
`xsnap_restore`), `vmm.rs` (`fresh_vm_from` and `rebase`), `hydo_engine::hvm::worker_memory` (what
the explorer counts) and the boot gate of `hydo-explore`'s pool. This page explains the problem,
the choices, and what is left.

## The problem

An explorer worker on the Mac is one `hydo-hvm` process with one VM. Before Milestone 335 a
worker held three copies of its guest's RAM:

- the guest RAM, an anonymous mapping that the engine locked with `mlock`, so all of it was the
  worker's own from the start;
- the snapshot S0, the RAM's bytes in an unlinked file of its own;
- the snapshot S1, in a second such file.

A restore compared every 16 KiB page of the snapshot with the RAM and copied the pages that
differed. The explorer counted twice the guest RAM and 256 MiB per worker. On this M2 Pro with
32 GB, a Meilisearch worker of 2,048 MiB had a footprint of 2,173 MB and mapped 2,220 MB of
snapshot files. A user with a 5 GB guest on a 32 GB Mac got one worker, and 60 seeds took about
an hour.

The workers of one exploration boot the same image to the same bytes, and a run writes a part of
the RAM. Most of each worker's memory held bytes that every other worker held too.

## The base of a snapshot

A RAM base is a snapshot's guest RAM in a file that nothing writes after it is made. The file
holds only the RAM's pages that are not zero, in extents (runs of pages); the others are holes.
The engine maps guest RAM from the whole file with `mmap(MAP_PRIVATE | MAP_FIXED)`. A page then
reads the base until something writes it: the guest through Hypervisor.framework, or the engine's
devices. The macOS kernel copies a page at its first write, so only the written pages are the
process's own memory.

The engine reads every page of the RAM for a fingerprint. A read of a hole makes a page of zeros in
the file's page cache, once for every process that maps the file. These pages are clean, and the
kernel can drop them and make them again without a disk read. A version that mapped only the
extents from the file and left the holes anonymous was measured and dropped. macOS gives each
process its own page for an anonymous page that is read, so a worker of a 4,096 MiB Redis guest
held 3,957 MB in the median instead of 53 MB.

- **The name.** A base is the file `ram-v1-<length>-<hash>` in `HVM_SNAP_DIR` (default
  `/tmp/hvm-snap`). The hash is the RAM tree hash of Milestone 294 over the base's bytes.
- **Finding another worker's base.** Before it writes a base, the engine opens the file of that
  name and reads its extents with `lseek(SEEK_DATA)` and `lseek(SEEK_HOLE)`. It uses the file only
  when each extent's bytes equal its RAM's and its RAM is zero between them. Otherwise it writes a
  file of its own. A base is written to a temporary file and then linked to
  its name, so a file found by its name is complete.
- **Who removes a base.** Each process holds a shared `flock` on every base it uses. When a base
  is dropped, the engine removes the name if it can take an exclusive lock without waiting. An
  engine that starts removes the bases that nobody holds, such as the bases of a worker that was
  killed.

The bytes of a base never change, and a guest RAM mapped from it is a private copy. So the bytes
the guest sees are the bytes of the snapshot, as with a copy, whatever other processes do.

## A snapshot and a restore

- **A snapshot** (`SNAP`) makes a base of the RAM. Then the engine maps guest RAM from that base at
  once. It removes the RAM from the VM (`hv_vm_unmap`), maps it from the base, and gives it to the
  VM again (`hv_vm_map`). It makes the instruction cache coherent over the base's extents, the only
  bytes the host placed. The vCPU and every device keep their state. The guest sees the same bytes
  at the same addresses, and the pages the boot wrote stop being the worker's own. The rewind mode of the spin observer keeps per-page copies and
  stage-2 protections, so a snapshot in that mode skips this step.
- **A restore** destroys the VM, maps guest RAM from the snapshot's base again, and creates the
  VM and the vCPU. Mapping again drops every page the run wrote at once. A restore no longer reads
  every page of the RAM and of the snapshot to compare them.

Every restore goes through this. Examples are the explorer's restore of S1 before a schedule, the
power cut's recovery boot from S0, and a `RESUME` of an inspection or of the state search. A snapshot
that replaces another of the same name makes its new base before it drops the old one, so equal
bytes keep one file.

## The fingerprint

The RAM's part of a fingerprint still hashes every page from its bytes. Reading a page that the run
did not write maps the base's page from the page cache, or the kernel's zero page, and copies
nothing.

The KVM engine takes the hashes of the pages that the guest did not write since its base from the
base (Milestone 294). Linux's page map says exactly which pages are private. macOS gives
`mach_vm_page_range_query`, which marks a private copy of a file's page as copied. A probe showed
the marks for resident pages. It did not show what the query says for a private page that the
kernel compressed or swapped out. A wrong answer there would change a fingerprint, so the engine
does not use the query.

## What a worker costs

The numbers come from `footprint <pid>`, sampled every 3 s for every engine of an exploration.
Its `phys_footprint` is the process's own resident and compressed memory. It leaves out the clean
file pages that the process maps, such as a shared base. The bases' size is their allocated size
on disk (`du -k`), which is the page cache they take once. "Before" is the engine without
Milestone 335, and "after" a worker once it has booted. Milestone 335 in `docs/HISTORY.md` has
the runs.

| Example | Guest RAM | Before: a worker | After: a worker, median and largest | After: data of each of S0 and S1, shared |
|---|---|---|---|---|
| Redis (the quickstart) | 1,024 MiB | 1,133 MB, and 1.1 to 2.0 GB of snapshot files | 36 to 113 MB, 137 MB | 60 MB |
| Redis | 2,048 MiB | 2,119 MB | 119 MB, 129 MB | 78 MB |
| Redis | 4,096 MiB | 4,118 MB | 68 MB, 87 MB | not measured |
| Meilisearch (an image service) | 2,048 MiB | 2,155 MB, and 2,220 MB of snapshot files | 171 MB, 1,153 MB | 535 MB |

The page cache of a base also holds the zero pages of its holes once the fingerprint has read
them: 4,096 of 4,096 MiB for a base of the 4,096 MiB guest. They are shared by all workers, and the
kernel can drop them without a disk read.

The Meilisearch row's median comes from 60 seeds without shrinks. An exploration of 16 seeds with
its shrinks gave a median of 1,058 MB and at most 1,172 MB. Those runs wrote about half of the RAM,
and the cause was not traced. A worker still writes all of its guest's RAM while it boots,
before S0, because the guest kernel touches every page. Without `mlock` that took about 2 s for
1 GiB, and the snapshot S0 then gives the pages back.

The explorer counts, for the Mac engine with RAM bases (`hydo_engine::hvm::worker_memory`):

- for the bases of S0 and S1, half of the guest RAM once;
- for each worker, half of the guest RAM and 256 MiB: the pages a run writes, and the engine's own
  memory;
- for each worker that boots, until its S0: the guest RAM and 256 MiB.

So only as many workers boot at once as fit beside the others' need. The pool line says so when
that is fewer than the workers, for example `pool: 4 workers, snapshots in files, 1 booting at
once`. With 9.4 GB available on this Mac the count gives these pools:

| Guest RAM | Workers before (twice the RAM and 256 MiB each) | Workers after |
|---|---|---|
| 1,024 MiB | 4 | 11, so the hardware threads decide |
| 2,048 MiB | 2 | 6 |
| 4,096 MiB | 1 | 3 |

A project whose runs write more than half of the RAM gets more workers than fit. The guest RAM is
not locked, so macOS then compresses and swaps the workers' pages, and the runs slow down.

## Why guest RAM is no longer locked

`mlock` of a writable private mapping makes the kernel copy every page. A probe locked a private
mapping of a 256 MiB file, and the footprint grew by 256 MiB. So a locked RAM would be the
worker's own again. The lock never decided a run. Hypervisor.framework resolves the guest's
stage-2 faults in the kernel, and the engine counts only the exits that return to it. With RAM
bases the engine does not lock guest RAM. With `HVM_RAM_SHARE=0` it locks it as before, unless
`HVMX_NO_MLOCK` is set.

## The switch

`HVM_RAM_SHARE=0` gives the engine of before Milestone 335. Each snapshot is then an unlinked file
of its own, and a restore copies the pages that differ. The explorer counts twice the RAM and 256
MiB per worker.

## What is left

- The hvx engine keeps S0 and S1 in its kernel module or in files of its own, and its guest RAM
  is the module's memory. A shared read-only root and copy-on-write VMs there are a module change
  (open item 36).
- The KVM engine shares bases and pages within one worker (Milestone 161), not between workers.
  The same named files would let its workers share S0 and S1 too.
- A worker's boot still writes the whole RAM. A worker that started from another worker's S1
  would not boot at all, but the host controller's state at S1 would have to move with it.
- The estimate of half the RAM per worker comes from two examples. A run that writes more makes
  the pool too large for the memory, and macOS then compresses and swaps.

## macOS 27

On macOS 27.2.1 the kernel panicked twice in `hydo-hvm` with `[SPTM] VIOLATION_ILLEGAL_DOWNGRADE`
while guest RAM was a private mapping of a RAM base. So the sharing is off by default on macOS 27
and later (Milestone 395); `HVM_RAM_SHARE=1` turns it on there.


Without the bases, guest RAM is locked again, and each snapshot keeps its RAM in an unlinked file
that starts as one hole. Until Milestone 487 (tentative number) a snapshot compared every page of
the RAM with the file, and a restore compared every page of the file with the RAM. Each read of a
hole made a page of zeros in the file's page cache. A restore also made the instruction cache
coherent over the whole RAM. So every snapshot and restore cost time in proportion to the guest's
RAM. What the guest used did not matter. On a Redis guest of 3,072 MiB a snapshot took 1.1 s to 1.4 s. A restore
took 0.7 s to 2.7 s, of which about 1.0 s were page compares and 0.56 s cache maintenance.

Since Milestone 487 the engine keeps one flag per page of each snapshot's file: whether it ever
wrote the page. A snapshot writes only the pages of RAM that are not zero or that the file holds.
A restore reads only the pages the file holds, and it clears a page of RAM that is not zero where
the file has a hole. It makes the instruction cache coherent only over the pages it wrote, because
every other page holds the bytes it held before. The RAM's bytes after each step are the same as
before, so no fingerprint moves. On the same guest a snapshot takes 0.1 s, and the largest
resident set of a run fell from 9.9 GB to 3.7 GB.

Since Milestone 572 (tentative number) the engine copies a snapshot's own file on several
threads, each on its own run of pages (`HVM_COPY_THREADS`, half of the cores by default). The
bytes and the list of the pages written are the same as on one thread, so no fingerprint moves.
In an exploration of the Mac quickstart's Redis example (1,024 MiB) the copy of a restore took
11 ms instead of 31 ms. In the voting app's exploration (3,072 MiB) a whole restore took
336 ms instead of 345 ms, and its copy took 295 ms. The threads did not make that copy faster
(open item 291).

## The pages a run wrote

Status: built in Milestone 576 (tentative number), on by default where snapshots are no RAM
bases. `HYDO_HVM_WRITTEN_PAGES=0` turns it off. The code is
`hydo/crates/hydo-hvm/src/written.rs`, `snap_load_pages` in `serve.rs`, and
`hydo_hvx::ramtree::hash_cached`.

After Milestone 487 a restore still compared every page of RAM with the snapshot, and a fingerprint
still hashed every page of RAM. Both read all of guest RAM, although a run writes a small part of
it. An exploration of the voting app at the epoch 12 made 74 restores of its 3,072 MiB. A restore
found 11,631 pages of 16 KiB on average that differed from the snapshot: 182 MiB, 6 % of the RAM.

**The list.** A sync point is a moment when RAM holds exactly a snapshot's bytes: right after
the snapshot is taken or restored. From a sync point the engine keeps the list of the 16 KiB pages
that changed:

- At the sync point all of guest RAM becomes read-only at stage 2 (`hv_vm_protect`, read and
  execute). The guest's first write to a page then stops the vCPU with a fault at an address
  of RAM. Hypervisor.framework reports it as a translation fault (`ESR 0x92000047`).
- The engine puts the page and the three pages beside it (an aligned group of 64 KiB) on the
  list, makes them writable, and runs the vCPU on at once. The guest does the write again. The
  stop is no exit of the guest: the engine counts no exit, decides no interrupt, and sets the same
  pending interrupt again. So the guest's state is the same as without the stop.
- The devices write guest RAM through one function, which names each page it writes
  (`virtio::Ram::dirty`). The clock page's writes name their page too.
- The spin observer makes all of RAM read-only while it looks at a loop. When it stops looking,
  the listed pages become writable again.

**A restore.** A restore of a snapshot whose root the list knows rewrites only the listed pages,
each as the full restore does it. A page the snapshot holds is copied where it differs. A page it
does not hold is cleared where it is not zero. Every other page holds the snapshot's bytes
already, so the bytes after the restore are the full restore's.

- **Roots.** The host's snapshots S0 and S1 are roots: the list starts again from each. A run's
  own snapshot (a `SNAP` during a run, Milestone 340) keeps the list's root and a copy of the list
  at that moment. The list goes on, so a restore of S1 after such a snapshot still knows every
  page written since S1. A restore of the run's own snapshot rewrites the listed pages and the
  snapshot's copy.
- **S0 and S1.** When S1 is taken, the list since S0 names the pages where S1 differs from S0.
  The engine keeps that pair. A power cut's recovery restores S0 in a run from S1, and the next
  run restores S1. Both rewrite the listed pages and the pair's pages.
- **Where the list does not see every change**, the engine does the full work, as before. The
  function contracts write their breakpoints into RAM. The rewind mode of the spin observer
  copies pages back. RAM bases are mapped again at a restore.

**A fingerprint.** The RAM's part of a fingerprint is the tree hash of Milestone 294. It has a
hash of each 4 KiB page, a hash of each 2 MiB chunk over its pages' hashes, and the root.
The engine keeps the page hashes of the roots it synced to last, filled as it meets them. A page
that is not on the list holds the root's bytes, so its hash comes from the cache. A chunk without
a listed page takes its hash from the cache too. The listed pages are hashed from their bytes. The
value is a function of the RAM's bytes alone, so every fingerprint is the same.

**The check.** `HYDO_HVM_WRITTEN_CHECK=1` also does the full work after each restore and each
fingerprint and stops the engine when the two differ. One exploration of each example at each of
the epochs 11 and 12 ran with it, and none stopped.

**What it costs and gives.** `HYDO_HVM_PHASES=1` on one exploration of each example
(`hydo explore --workers 1`, the runs' lines summed), with the list off and then on:

| example, epoch | pages that differed at a restore | first writes that stopped the vCPU | restore, off then on | fingerprint, off then on |
|---|---|---|---|---|
| Redis (1,024 MiB), 11 | 702 of 65,536 | 26,986 (2 µs each) | 13.8 ms and 3.3 ms | 11.3 ms and 0.9 ms |
| Redis (1,024 MiB), 12 | 705 of 65,536 | 39,027 (1.5 µs each) | 13.6 ms and 3.2 ms | 11.2 ms and 0.8 ms |
| redis-bridge (1,024 MiB), 12 | 937 of 65,536 | 15,779 (1.7 µs each) | 14.6 ms and 4.4 ms | 11.5 ms and 1.2 ms |
| voting app (3,072 MiB), 12 | 11,631 of 196,608 | 223,273 (2.7 µs each) | 85.4 ms and 50.1 ms | 38.9 ms and 17.0 ms |

Most of a restore that is left is the instruction cache made coherent with the pages rewritten:
37 ms of the voting app's 50 ms. The time of a first write is the engine's work at the stop, without the
return to the guest.
