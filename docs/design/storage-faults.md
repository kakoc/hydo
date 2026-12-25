# Storage faults of one service (design)

Status: built (user decision 2026-11-07). The authority on the token text is `hydo-schedule`
(`src/storage.rs`, the tests `storage_faults` and `corruption_plans` in `tests/language.rs`); on
the manifest key, the project format's schema (`services[].storage`); on what the controller does,
`hydo-control/src/schedule/storage.rs`. This note explains the options and the choices.

## The problem

hydo's disk faults act on one data disk shared by every service, and its power cut (`C=`, `cf=`,
`disk=cut`) takes the power of the whole guest: every service loses what was not flushed, at
once. Onboardings needed faults that hit one service's storage:

- NATS JetStream (`hydo/onboard/examples/nats-jetstream/RESULTS.md`, open item 38 (b)): Jepsen's
  findings 3.2 and 3.3 on 2.12.1 need bit flips or truncation of one node's `.blk` and snapshot
  files; 3.5 needs a power loss of one node while the others run on.
- TigerBeetle (`hydo/onboard/examples/tigerbeetle/RESULTS.md`, M176): its published findings need
  corruption or loss of one replica's data file.

Two faults are wanted: **corruption of one service's files**, and **a power loss of one service**
(what it had not made durable is lost, the others keep running). Both must be pure functions of
the schedule, like every other fault, and must not change any existing image, schedule or
recorded value.

## Corruption of one service's files: `G=`

### Options

1. **From the host controller through the agent.** At a defined stop of the run the controller
   lists the service's storage directory (`run` with the image's busybox), decides from the token
   and the listing which file and which bytes, reads the bytes it flips (`read`), and writes the
   changes with busybox `dd`. Every command is in the control transcript.
2. **A block-level fault in the engines.** The engines already corrupt disk requests for the
   whole disk (`disk=` faults). A per-service variant would need the engine to know which disk
   blocks belong to which service's files: the file system's block map, read on the host, or a
   partition per service (below). It changes the engines (and, for hvx, the kernel module), and it
   corrupts blocks, not files, so a target like "the `.blk` files" cannot be said.
3. **A new agent command** (`corrupt path offset ...`). Shorter transcripts, but a new agent pin
   moves every image's bytes and every recorded fingerprint (AGENTS.md: a new pin is a
   re-baseline), and it buys nothing that option 1 cannot do with existing commands.

### Choice: option 1

It needs no engine change, no module change and no new agent; it works the same on hvx, hvm and
KVM; it names files, so a schedule can aim at a kind of file (`file=.blk`); and it is
deterministic for the same reason every controller action is: the guest is deterministic up to
the stop where the controller acts, so the listing it reads is, and the decision is a pure
function of the token and the listing (`hydo_schedule::Corruption::plan`, splitmix64 of the seed).
The listing is sorted on the host, so the order `find` prints does not matter.

### The token

`G=<svc>@<at>[+<down>]:<kind>[,n=<count>][,len=<bytes>][,file=<text>][,seed=<hex>]`

- before step `at`; with `+<down>` the service is killed first and started again before step
  `at+down` (its files change while it is down, as a disk's would between two boots); without it
  the files change under the running service (a corruption the service meets while it runs);
- `flip`: `n` single-bit flips (default 1, at most 64) at seeded offsets of one file;
- `zero`: `len` bytes (default 4096, at most 1 MiB) set to zero at a seeded offset;
- `trunc`: the file shortened by `len` bytes, or without `len` by a seeded number of bytes (at
  least one);
- `file=`: only files whose path relative to the storage directory contains the text;
- `seed=`: chooses the file and the places (default 0).

Since Milestone 245 the service may also be a list (`G=n1,n3@...`) or a group's selector
(`G=nodes.majority@...`), as for `K=` (`docs/design/jepsen-gaps.md`). Jepsen's finding 3.2 on
NATS 2.12.1 needed corrupted files on two nodes in one run, and a schedule holds one `G=`. The
controller resolves the target before the step, as it does for `K=`, and logs a selector's
choice (`G: nodes.majority = n1,n2`). With `+<down>` it kills every service of the target
first, then corrupts each service's files, then starts each again before step `at+down`. The
k-th service of the target, counted from 0, gets the seed plus k. So two nodes with the same
files get different places, and one service gets exactly the token's corruption. A plain service
takes the path it took before, with no command more, so no recorded transcript moves.

The keys come in this order, each at most once, so that a token prints back byte for byte (the
guest logs the guest part as written). The letter is `G`: of the letters no manifest knob and no
recorded schedule uses, the identity corpus has an unknown knob `Z=1`, which a reserved `Z` would
turn into a refusal and so change a recorded transcript.

The changes go through the page cache (busybox `dd`, `conv=notrunc`), so they are subject to the
same durability as any write: a later whole-guest power cut may take them away, a reader with
`O_DIRECT` sees them (the kernel writes dirty pages back before a direct read of their range).

## A power loss of one service: `L=`

### Options

What a power loss takes away lives in two places: the guest kernel's page cache (data written but
not yet written back) and the disk's volatile write cache (written back, not flushed; the engines
keep it, `HVX_GET/SET_UNSYNC`, and drop it at `DROP_UNFLUSHED`). A per-service power loss must
take both away for that service only.

1. **A second virtio disk per service, and `DROP_UNFLUSHED` per disk.** The engines would map
   several disks (hvx: in the kernel module; hvm and KVM: in the engine), and drop one disk's
   unflushed writes. That covers the disk's cache but not the page cache: the guest kernel still
   holds the service's dirty pages and writes them back later. The page cache must be dropped by
   the guest anyway (below), so this only adds the second half.
2. **The unflushed writes of one partition's block range dropped by the engine.** The same as 1
   without a second device: the engines' unsync cache already records each write's block, so a
   "drop the unflushed writes in blocks [a, b)" request would do it. It changes all three engines
   and the hvx kernel module (a side module and the user's approval to reload).
3. **Shutting down the service's own file system in the guest.** Each service that wants it gets
   its own ext4 file system (a partition of the data disk); at the fault the controller stops the
   service's process tree, tells the kernel the file system failed (ext4's sysfs file
   `/sys/fs/ext4/<dev>/trigger_fs_error`, with the mount option `errors=remount-ro`: the journal
   is aborted, the file system is marked shut down and read-only, so nothing more of its data or
   metadata reaches the disk), kills the tree, unmounts the file system (the kernel drops the
   pages it had not written back) and mounts it again (the journal is replayed, as at a boot after
   a power loss). This is the guest-side half, and it needs no engine and no new program: the
   agent's `signal`, `run` and `mount` commands and the image's busybox do it. In a run with
   `cf=`, busybox mounts the file system and reads a `G=` byte in a child process instead of
   the agent (Milestone 271). The data disk can lose power under such a mount, and then only
   the child waits on it.
4. **A file system in user space that keeps unsynced writes and drops them on command** (the
   approach of LazyFS, which Jepsen's analyses use). A FUSE program in the guest: a new pinned
   guest program, a kernel with FUSE, and a second copy of every write.
5. **A loop device per service.** Like 3, but over a file on the shared data file system: the
   loop file's pages in the shared page cache are a second cache level that the fault would not
   take away, and the hvx guest kernel may not have the loop driver built in.

### Choice: option 3 now, option 2 as the later refinement

Option 3 is the simplest sound one. Sound: every state it leaves is one a real power loss can
leave. What the kernel had written back before the fault stays, which is what a disk that kept
every write it was given would leave; what it had not written back is gone. Journal transactions
committed before the fault are replayed, uncommitted ones are not. Deterministic: the guest's
writeback is deterministic under every engine, so what had been written back at the stop where
the controller acts is too. It works on hvx, hvm and KVM unchanged, and it changes no existing
image (only a manifest that asks for an own file system gets the new disk layout).

It is not the harshest power loss: writes already handed to the disk but not flushed survive,
where a real disk's volatile cache could lose them. Most of what a service has not made durable
is still in the page cache at the fault (Linux writes dirty data back after about 30 s, and a
service that does not `fsync` keeps recent writes there), so the common bug, an acknowledgement
before `fsync`, is reached. Option 2 adds the disk-cache half: the engines' unsync cache dropped
for the partition's block range at the same stop. It is left for later because it changes the
engines and the hvx module (open items).

### The disk layout

`services[].storage: {dir: <dir under /data>, size_mib: <40..3072>}` makes the directory the
service's own file system. hydo-build (`image::assemble_disk_volumes`) keeps the root partition
(p1) and the data file system at the start of p2 as they are and adds an extended partition p3
after the data file system that holds one logical partition per own file system, in the
manifest's order of the services: `/dev/vda5`, `/dev/vda6`, ... Each is an empty journaled ext4
made with the image builder's pinned `mke2fs` under the frozen build clock (the data disk's
recipe, its own UUIDs), 1 MiB after its extended boot record. The whole disk stays within the
4 GiB an engine maps (hydo-build refuses more).

**p2 spans the own file systems.** The hvx engine treats MBR entry 2 as the data partition: it
keeps p2 in its snapshots (S0, S1), fills a fresh VM's p2 from them, hashes p2 into the
fingerprint and carries the flushed p2 into the recovery boot after a power cut; the rest of the
disk comes from the image file. (hvm and KVM keep the whole disk copy-on-write.) A first version
put p3 after p2: in an exploration every run from S1 then saw the own file systems as built (an
empty ext4 under a page cache that held the service's files: TigerBeetle panicked with
`superblock not found` after a plain kill and restart), and after a whole-guest power cut the
recovery boot found them empty (TigerBeetle formatted a new data file); `hydo run` from a fresh
boot without a cut hid it, because the one VM keeps its disk. So p2's entry now runs to the end of
the disk, over p3 (the data file system is smaller than its partition, which ext4 allows, and
Linux reads overlapping MBR entries as written): the own file systems travel with p2 on every
engine, with no engine change. The guest kernels of
all three engines read MBR logical partitions (`CONFIG_MSDOS_PARTITION`), have ext4 and sysfs,
and the agent mounts devtmpfs, so the device nodes exist.

The controller mounts each own file system on its directory right after the data disk, in the
boot to S1 and in the recovery boot after a whole-guest power cut, with the data disk's options
and `errors=remount-ro`. A whole-guest power cut acts on these partitions as on the rest of the
disk.

### The token

`L=<svc>@<at>+<down>`: before step `at`, the power loss of the service (above); it starts again
before step `at+down`. A service without an own file system: the token is logged and ignored.
A file system that does not mount again is the verdict `VIOLATION <svc> storage unmountable after
its power loss`; a service that does not start again is `ERROR <svc> restart failed (after its
power loss)` (as `K=`; with `restart_may_fail` it is left to the heal).

## The strict power loss: `L=<svc>@<at>+<down>:strict`

### What the plain `L=` keeps

The plain `L=` is milder than a real power loss in two ways, and the NATS onboarding met both
(Milestone 235, open item 61):

- **Writes that Linux wrote back without a sync stay.** Linux writes a dirty page back about
  30 s after the program wrote it, also without a sync. A service that syncs every two minutes, as NATS
  does by default, keeps on its disk most of what it never synced. Jepsen's LazyFS drops every
  write that was not synced.
- **The peers see the dead node's connections closed at once.** The killed processes' sockets
  are closed by the guest's kernel, which sends their ends to the peers. A machine that loses its
  power sends nothing: its peers hear silence until their own timeouts fire.

### Options for the writes

1. **The engines drop the unflushed writes of the service's partition** (option 2 of the plain `L=`). This
   covers only what Linux handed to the disk and did not flush. Every journal commit of
   every ext4 file system on the guest's one disk flushes the whole disk, by default every 5 s.
   So almost nothing would be dropped. It also needs a change of all three engines and of the
   hvx kernel module.
2. **Linux does not write anything back on its own.** The guest sets
   `vm.dirty_writeback_centisecs` to 0 before the workload starts, so the flusher threads stop
   their periodic writeback. A dirty page then reaches the disk through a sync of its file
   or of its file system. It also does when the dirty pages pass the kernel's thresholds
   (`vm.dirty_background_ratio`, 10% of the memory that can hold them). It works the same on
   hvx, the Mac and KVM, and it changes no engine and no image.

### Choice: option 2, from the run's start

At the stop before step 0, a strict `L=` does three things:

- It sets `vm.dirty_writeback_centisecs` to 0.
- It mounts the service's own file system again without ext4's `auto_da_alloc`. That option
  writes a file's data back when a program replaces the file by a rename or truncates it to
  zero, which is a writeback without a sync. The remount syncs the file system once, so the
  state at the run's start is on the disk.
- It logs the sectors written to the partition so far.

At the loss, after the service's processes are stopped, it logs the guest's dirty pages and the
sectors written to the partition since the run's start. Then the file system is shut down as
for the plain `L=`. What stays on the disk is what the service synced, the journal's metadata,
and dirty data beyond the thresholds. The log line shows the dirty pages, so a run that crossed a
threshold can be told apart.

The setting is the guest's, not the service's: partitions of one disk share one writeback
device, and Linux has no periodic writeback interval per file system. The other services keep
their unsynced writes in the page cache too. While they run they see no difference, because
their reads come from the page cache. A whole-guest power cut (`C=`, `cf=`) in the same run
takes more of their writes away than it would without the strict `L=`. That is also what a
real power cut does to a program that does not sync.

### The links

With `network: bridge` every service has its own network namespace, joined to the bridge by
the port `vh<i>`. Right after the service's processes stop, a strict `L=` sets that port down
with the pinned `ip`. Nothing the namespace sends leaves it, and nothing reaches it. The ends of
the killed processes' connections are lost on the way, so the peers see a silent node. The port
goes up again before the service starts again, or at the end of the workload if the service is
still down then. Then the namespace's kernel answers a peer's next packet on an old connection
with a reset, as a rebooted machine does. One difference stays: a closed socket of the killed
service sends its end again after a timeout, and such a retry can reach a peer after the port is
up. Without `network: bridge` the services share one network namespace, so the links cannot be
cut; the run logs `L: <svc>'s links are not cut`.

## The explorer

`--storage-faults` (opt-in, like `--more-faults`) draws, from a stream of its own (so every other
field of a seed's schedule stays as it was), a `G=` in half of the schedules on a service with
`storage:` (in 70% of them while the service is down for 1 to 3 steps; flips of 1, 4 or 32 bits,
zeroed ranges of 512 B to 64 KiB, truncations; a drawn seed) and an `L=` in 40% on a service with
its own file system. A manifest's `faults:` decides (`corrupt`, `powerloss`; without a `faults:`
list, `storage:` is the opt-in). The shrinker drops each token, shortens the time down to one
step and a flip to one bit. A failure with `G=` has the class `corrupted-files`; a relaxed knob
with `L=` is `unsafe-knob`, as with a whole-guest cut.

With `--corrupt-several` as well (Milestone 245), half of the drawn `G=` tokens hit several
services. The target is a group's selector (`minority`, `majority` or `all`) when a group's
every member has `storage:`, else a list of two services. The draws come from a stream of their
own, so every other field of a seed's schedule stays as it was. The shrinker takes such a target
towards fewer services, as it does for `K=`, and a strict `L=` towards the plain one. The
explorer does not draw `:strict`; a schedule written by hand may use it.

## What stays the same

No engine, kernel module, guest kernel or agent changed; images of manifests without `storage:`
are built byte for byte as before (the old disk assembly runs for them); schedules without `G=` or
`L=` send the same commands (the new mounts and declarations happen only with `storage:` or the
tokens). The project format gained an optional key and two `faults:` values (additions only).

## What the whole-guest power cut keeps, and zero bytes at a file's end

Milestone 554 (tentative number) checked that the whole-guest power cut (`C=`, `cf=`) leaves only
states that a real disk and a real ext4 can leave. Bug campaign Y had found that Redis could not
start after any of 17 power cuts with `disk=cut`. Its append-only file ended in zero bytes
inside its size.

### What each engine keeps at a cut

With `disk=cut`, every write to the data disk waits in the engine's volatile write cache. A
FLUSH request writes the whole cache to the disk image in the order of the writes. A read sees
the cached bytes. A cut drops the cache, so the disk keeps exactly what it had at the last FLUSH.
A real disk with a volatile write cache can keep the same state, when the power goes right after
that FLUSH. The code is `cache_stash`, `cache_commit`, and `cache_overlay` in
`hydo/crates/hydo-hvm/src/virtio.rs` for the Mac engine and KVM (KVM arms the class with
probability 100, `hydo/crates/hydo-kvm/src/serve.rs`). For hvx it is `vblk_unsync_stash`,
`vblk_unsync_commit`, and `vblk_unsync_overlay` in `hv/hvx/hvx.c`. hvx writes a request of more
than 8 KiB, or one that finds its 256 cache entries full, straight to the image. A real disk may
also write any cached write before a FLUSH, so this state is real too.

The virtio disk has no FUA flag (a write that the disk stores before it answers). Linux sends a
FLUSH after such a write, so a journal commit record reaches the image only with its FLUSH.
Without `disk=cut` (`disk=none`) the disk has no cache: a cut keeps every write that the guest
sent. The guest mounts the data disk with `data.mount`, default `rw`. That gives ext4 its
defaults: `data=ordered`, delayed allocation, barriers, and a journal commit every 5 seconds.

### The zero bytes are ext4's

In Linux 6.6.35, `ext4_da_do_write_end` (`fs/ext4/inode.c`) handles a write that makes a file
longer. Take a write that ends inside a block that the file already has on the disk. The
function sets the inode's on-disk size at once and logs the inode in the running journal
transaction. In
`data=ordered` mode, ext4 writes the data of newly allocated blocks before a commit
(`ext4_map_blocks`). It does not do that for a block that the file already has. So the next
journal commit stores the new size, and the block's new bytes can still be in the page cache. A
power loss then leaves the block's old bytes inside the size, and ext4 wrote those as zeros. The
commit can come from another file's `fsync()`, from the 5-second timer, or from an
`fdatasync()` that runs while another thread appends.

The example `hydo/onboard/examples/append-sync` (its `RESULTS.md` has every run) shows it with
appends and a sync once a second:

- Under hydo, zeros appear on hvx and KVM when a second thread syncs. They appear at 1 or 2 of
  9 to 12 cuts. When a second program syncs every 100 ms, they appear at 4 of 12 cuts on hvx and 9 of 9
  on KVM. They also appear on KVM with `disk=none`, a disk without a cache.
- On a real Linux 7.0 kernel without hydo, the same program runs on ext4 over the device
  mapper's log-writes target, and so does Redis 7.4.1. The log is replayed up to each flush, which is the state
  `disk=cut` keeps. Zeros appeared at 263 of 342 points, and in Redis's file at 324 of 378,
  when a second program synced. Without it they appeared at 2 of 89 points in the threaded mode
  and 0 of 68 for Redis.
- No run and no point lost a synced record. Each zero run lies in the file's last 4 KiB block
  and runs to its end. With `data=journal` no run and no point had zeros.

So hydo's cut keeps no state that real hardware cannot leave, and nothing in the engines
changes. Redis stops at such a tail because its loader takes only a file that ends early as
damage it may cut (`aof-load-truncated`). Users report the same after real outages in
redis/redis#5177 and valkey-io/valkey#1148. A project that wants to test past it mounts the data
disk with `data.mount: "rw,data=journal"`.

## Left for later

- The disk-cache half of a service's power loss (option 2): the engines drop the unflushed writes
  of the partition's block range at the same stop; hvm and KVM first, hvx on a side module. The
  strict `L=` makes it matter less, because Linux then hands the disk almost nothing that was
  not synced.
- A strict power loss of one service whose writeback setting is its own: it needs a disk per
  service, because Linux keeps one writeback interval for the whole guest.
- Corruption at the block level below the file system (misdirected or lost writes of one
  service), which option 2's request would also make possible.
- A corruption that changes bytes the kernel has cached but the disk does not (or the reverse):
  only what the page cache shows is changed today.
