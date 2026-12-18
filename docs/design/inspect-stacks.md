# Every guest thread's stack at a stop (Milestone 383)

Status: a first version on hvx (Milestone 383, tentative number), on KVM (Milestone 398,
tentative number) and on the Mac engine (Milestone 418, tentative number).
[What each engine needs](#what-each-engine-needs) says what each engine reads.

A service hangs under one schedule. Its processes stop with no error, and its log just stops.
The run replays the same way each time, but nobody can say which lock the threads wait on. The
guest has no debugger, and a debugger in the image would change the image and its timing. The
question a maintainer asks is: which lock, held by which function?

hydo is the hypervisor. At every stop it holds every vCPU's registers and all of guest memory.
`hydo inspect stacks` answers the question from those alone, without a change of the guest:

```sh
hydo inspect start <run dir> --at end          # a session at the stop where the verdict was given
hydo inspect stacks <session> --text           # every thread's stack, the locks, the cycles
hydo inspect stacks <run dir> --at run:400     # one call: replay to the stop, read it, end
hydo inspect stacks <session> --follow --steps 5 --ms 500   # the stacks, then advance, 5 times
hydo inspect stacks <run dir> --check-run --every 25        # the proof that reading moves nothing
```

## Decisions

1. **The engine only writes the stop's state; the host reads it.** A new command of the
   engines' lock-step protocol, `DUMP <path>`, writes every vCPU's registers and the guest's RAM
   to a file (the format is in [The dump](#the-dump)). The engine reads its own state and writes
   nothing into the guest, so the guest, its clock and the run's stops are as they were. All the
   rest runs on the host, in `hydo_contracts::stacks`, as pure functions of the file: they are
   tested with memory images made in the tests. A new engine needs only the dump.
2. **The kernel's symbols come from a file kept beside the pinned kernel; its layouts come from
   the kernel itself.** The task list starts at `init_task`, and its offsets are those of the
   running kernel's `struct task_struct`. hvx's guest kernel is nixpkgs's `linux-6.6.35` with
   `CONFIG_DEBUG_INFO_BTF`, so the kernel keeps its own type information (BTF, 4.6 MB) in its
   image, between `__start_BTF` and `__stop_BTF`. hydo reads it from guest memory, so no
   offset is written down by hand and a wrong table cannot be used. The symbols are nixpkgs's
   `System.map` of the same build (161,287 lines), kept as `<kernel>.System.map` beside the
   kernel. Reading `kallsyms` from guest memory was the other way: it needs no file, but finding
   the kernel's compressed symbol tables without a symbol is a search of the whole image by
   pattern, which a new kernel version can break. The map is checked against the guest: the name
   of `init_task` must read `swapper/0`.
   The KVM engine's kernels and the Mac engine's are `allnoconfig` builds without debugging
   information, so they keep no BTF. For each of them `hv/kvm/linux/kernel-symbols.nix` makes `<kernel>.btf`, the layouts
   as raw BTF, from a second build of the same sources and the same list with debugging
   information added; `pahole` turns the build's DWARF into BTF. The kernel's own
   `CONFIG_DEBUG_INFO_BTF` was not the way: it needs `CONFIG_BPF_SYSCALL`, which adds two members
   to `struct task_struct`. Debugging information changes
   no structure's layout, and the build checks that its `.config` differs from the pinned one
   only in debugging options. The same recipe makes `<kernel>.System.map` from the pinned
   build's own `vmlinux`, and it compares the second build's symbols with it. `hydo inspect
   stacks` reads `<kernel>.btf` beside the kernel, or the file that `--kernel-btf` names. A file
   of another kernel is refused: `init_task`'s list of tasks must read as a list. The pinned
   kernels and the release's guest files do not change. The Mac kernels are built without Nix,
   so `hv/hvm/explore/kernel-symbols.sh` does the same steps inside their scripts: `SYMBOLS=1`
   of `build-guest-cg.sh` and `build-guest-containers.sh` keeps the pinned build's `System.map`,
   builds the same list again with debugging information, and runs nixpkgs's pahole 1.26 on it.
3. **Threads come from the kernel's task list.** hydo walks `init_task.tasks` (the thread
   groups) and each group's `signal->thread_head` (its threads). For each thread it reads the
   pid, the tid, `comm`, `__state`, the program (`mm->exe_file`'s path, from its dentries), the
   user registers, and the system call the thread is in. A thread that a vCPU runs (the vCPU's
   `pcpu_hot.current_task`, on arm64 `__entry_task`) has the vCPU's registers. Any other thread
   has the registers the kernel saved at the top of its kernel stack (`struct pt_regs`). On
   x86_64 its kernel stack starts at the frame `__switch_to_asm` left (`thread.sp`, `struct
   inactive_task_frame`), on arm64 at the frame record and the return address that
   `cpu_switch_to` left (`thread.cpu_context.fp` and `.pc`). arm64 keeps a system call's number
   in `pt_regs.syscallno` and its first argument in `orig_x0`.
4. **Addresses are translated by each process's own page tables.** A process's top table is
   `mm->pgd`. The kernel's image and its direct map of RAM are translated by their fixed offsets
   (`phys_base`, `page_offset_base`, read from the kernel), and the rest, such as the
   virtually mapped kernel stacks, by `init_top_pgt`. The walk handles x86_64's four levels with
   2 MiB and 1 GiB pages, and arm64's three or four levels with 4 KiB pages and blocks. On arm64
   the number of levels comes from the vCPU's `TCR_EL1` (the Mac kernels have 39 bits of
   address, so three levels). The kernel's tables are the vCPU's `TTBR1_EL1`, and the linear map
   of RAM starts at `memstart_addr`.
5. **A stack is unwound from what the program keeps.** In this order: Go's table of frame sizes
   (`.gopclntab`, which a stripped Go program keeps too); the call frame information
   (`.eh_frame`, which Rust and C programs have); frame pointers. The kernel's stacks use the
   kernel's ORC tables (`CONFIG_UNWINDER_ORC`, in its image). arm64's kernel always has frame
   pointers, so its stacks follow the frame records (x29 and x30); an interrupt's `pt_regs` keeps
   a record too, and the record of zeros of an entry from user mode ends the stack. A kernel
   without either gets the kernel text addresses found on the stack, marked `scan`. On arm64 a
   function that has not stored its frame record yet, such as a C library's system call stub,
   keeps its caller in x30, and the unwind takes that caller from x30 (`lr`). Each frame says
   how it was found (`regs`, `go`, `cfi`, `fp`, `lr`, `orc`, `scan`).
6. **Frames are named from the image's own files.** `hydo build` keeps the image's root tree
   beside the image (`<name>-root`), so the guest path of a process's program is a file on the
   host. Its symbols name the function (Rust's names demangled), its DWARF line tables or Go's
   table give the file and the line. `--program GUEST=HOST` names another copy.
7. **A Go program's goroutines come from its runtime.** The runtime's own structures say what
   each goroutine waits for: `runtime.allgs`, each `runtime.g`'s status, wait reason
   (`runtime.waitReasonStrings`) and saved registers (`sched`). For a goroutine parked on a
   semaphore it is the `sudog`'s `elem`, the semaphore's address. The offsets come from the
   program's DWARF. A Go program's threads park on the runtime's own futexes, so for Go the
   locks are the goroutines'.
8. **A lock is an address that someone waits on.** A thread in `futex` with a wait operation
   waits on its first argument. A goroutine in `sync.Mutex.Lock` waits on the mutex whose
   semaphore its `sudog` names. hydo names the address by the program's global variables
   (`main.accountsMu`, `bank::ACCOUNTS+0x20`).
9. **The holder is a likely one, and the answer says why.** Neither a futex nor Go's mutex
   records its owner. hydo takes as a likely holder another thread or goroutine with a frame
   whose function refers to the lock's variable (on x86_64, a 32-bit `rip`-relative
   displacement in the function's code that points into the variable; on arm64, an `adrp` and the
   `add`, load or store that completes the address) and has not returned. When no function refers
   to it, a stack slot that keeps the lock's address counts. A function that a waiter of the lock
   runs too is not counted, and neither is a thread that waits on another part of the same
   variable: Redis's three background threads each wait on their own element of one array of
   condition variables, in one function, and made a false cycle before this rule. The waits and
   the likely holders make a graph; a cycle in it is a deadlock, and the answer lists each wait of
   the cycle.
10. **Reading a stop moves nothing, and a command proves it.** `hydo inspect stacks <run dir>
    --check-run --every N` replays the whole recorded run with a dump at every N-th stop and
    compares the replay's fingerprint with the recorded run's. Equal values mean that the guest's
    RAM, disk, registers and console ended the same with the reads and without them.

11. **A run that the engine ended keeps its stacks from its last stop (Milestone 466).** A SPIN,
    an exit budget and hvx's time limit of a phase end a run at a stop where the engine ended it
    (`why=exit`), and the run has no later stop. There the host writes the dump that Milestone
    449 reads the services' logs from. From the same dump it reads every user thread's stack,
    with 48 frames each, and writes the answer to `stacks-at-end.json` in the run directory
    (`<tag>.stacks-at-end.json` in an exploration's `consoles/`). `hydo inspect stacks <run dir>`
    answers from that file. The answer also has `vcpus`, the task that each vCPU runs and where,
    and each thread's `runnable`: a running task on a run queue that no vCPU runs. Before this,
    Milestones 459 and 464 named MySQL's spinning threads by hand from the engines' traces.
    hvx's time limit ends the phase at a stop of its own since this milestone. A program in the
    Nix store is named from the same store path on the host when the image keeps no root tree.
    C++ names are demangled to their qualified names (`IB_thread::start`), with each template's
    arguments as `<…>`.

## The dump

```text
HYDODUMP 1
{"arch":"x86_64","engine":"hvx","vcpus":[{"rip":...,"rsp":...,"cr3":...,"cs":...,...}],"ram":[{"gpa":0,"len":...,"off":4096}]}
(zero bytes up to the first range's offset)
the guest's RAM, range after range, each at its offset
```

A page of zeros is a hole of the file, so a dump takes the disk space of the RAM the guest uses.
hvx's RAM above 3 GiB is a second range at 4 GiB (Milestone 179). The engine answers `OK dump
at=<n> bytes=<n>`; an engine without the command answers `ERR dump ...`. In a session the file
is in the session's folder and is removed after the reading.

## What each engine needs

| Engine | The dump | The stacks' reading |
|---|---|---|
| hvx | Built. The engine program reads `HVX_GET_SNAPSHOT` per vCPU and the guest RAM it maps. No module change, no new ioctl. | Built for its guest kernel, nixpkgs's 6.6.35 with BTF and ORC. |
| KVM | Built (Milestone 398): `KVM_GET_REGS` and `KVM_GET_SREGS` per vCPU and the engine's guest RAM, in hvx's format with `"engine":"kvm"`. | Built for the kernels of the fingerprint epoch 7, with `<kernel>.btf` and `<kernel>.System.map` beside each (Decision 2). They have ORC tables, so the kernel stacks are unwound as on hvx. A kernel without SMP has no `__per_cpu_offset`, and its running task is the one `pcpu_hot` at its own address. |
| Mac (hvm) | Built (Milestone 418): the vCPU's registers as the fingerprint reads them (x0 to x30, `pc`, `cpsr`, `SP_EL0`, `SP_EL1`, `TTBR0_EL1`, `TTBR1_EL1`, `TCR_EL1` and others) and the guest RAM, which starts at guest-physical 1 GiB, with `"arch":"arm64","engine":"hvm"`. | Built for the kernels of the fingerprint epoch 7, with `<kernel>.btf` and `<kernel>.System.map` beside each (Decision 2). The walk reads three levels of tables, `pt_regs` and `cpu_context` by arm64's names, and the kernel stacks by frame records. |

## The proof

The example `hydo/onboard/examples/deadlock` (its RESULTS.md has the whole answers) runs a Go and
a Rust service whose worker and watchdog take two locks in opposite orders after a pause. On hvx:

| Schedule | Verdict | Fingerprint | `hydo inspect stacks --at end` |
|---|---|---|---|
| `disk=none \| run` | OK | `79ada02759c5cdbb` | no lock waited on but the Rust main thread's `join` |
| `P=bank_go@3+2` | VIOLATION `[bank_go.progress]` | `c81b3f5264c80d56` | goroutine 6 waits on `main.journalMu`, held by goroutine 7 in `main.checkJournal`; goroutine 7 waits on `main.accountsMu`, held by goroutine 6 in `main.transfer (main.go:35)` |
| `P=bank_rs@3+2` | VIOLATION `[bank_rs.progress]` | `c315abec6fffde94` | tid 85 (`worker`) waits on `bank::JOURNAL`, held by tid 86 (`watchdog`) in `bank::check_journal`; tid 86 waits on `bank::ACCOUNTS`, held by tid 85 in `bank::transfer (main.rs:23)` |

Each schedule ran twice with one fingerprint. At a stop before the pause no lock is waited on.
A session right after the pause, read with `--follow --steps 4 --ms 20`, shows the cycle form
within 20 ms of guest time. `--check-run --every 2000` replayed both failing runs with 93 and 94
dumps and ended with the recorded fingerprints, `c81b3f5264c80d56` and `c315abec6fffde94`.

On KVM (Milestone 398, GitHub's runners, run 46189011298) the same image built at the
fingerprint epoch 7 gave the same answers, with one and two vCPUs, on AMD EPYC 7763 and Xeon
6975P-C hosts: both locks by name, both likely holders in `main.transfer (main.go:35)` and
`main.checkJournal`, and in `bank::transfer (main.rs:23)` and `bank::check_journal`, and the
cycle. The fingerprints are each vendor's own, as every KVM fingerprint is. `--check-run --every
10` replayed each failing run with 117 to 180 dumps and ended with the recorded fingerprint.
`docs/HISTORY.md` Milestone 398 has the values.

On the Mac engine (Milestone 418) the same example, built for arm64 from the same sources with
Go 1.27.3 and Rust 1.90.0, gave the same answers at the stop of the verdict: `main.journalMu`
held by goroutine 7 in `main.checkJournal` and `main.accountsMu` held by goroutine 6 in
`main.transfer (main.go:35)`; `bank::JOURNAL` held by the `watchdog` in `bank::check_journal` and
`bank::ACCOUNTS` held by the `worker` in `bank::transfer (main.rs:23)`; and both cycles. The
kernel stacks run from `__switch_to` through `futex_wait` to `el0t_64_sync`. `--check-run
--every 10` replayed the two failing runs with 319 and 385 dumps, and the quickstart's Redis run
with 40, and each ended with its recorded fingerprint (`f0dd16c7f61c5fcd`, `ff1378717b4cbd9d`,
`690ba17b113132a5`). A dump of these guests took about a second on the Mac.

Three cases of `docs/design/debug-benchmark.md` were tried:

| Case | Engine | What the answer gave |
|---|---|---|
| ClickHouse Keeper's loop (M325, C8), known | hvx | At M325's stop, the two `KeeperHandler` threads 333 and 338 of `keeper2` are the only runnable threads of the Keeper, with `exit_to_user_mode_prepare` under `schedule`, as M325's 100 samples had it. Its other handlers sleep in `futex`. |
| Typesense's crash at start (M373, C9), known | KVM | Not handled: a crash needs a stop at the signal. KVM writes the dump since Milestone 398, and the image's kernel of epoch 7 no longer crashes it (Milestone 376). |
| Garnet's replica that answers nothing (M371, A), open | hvx | The replica `g4` has 90 threads against 16 to 19 in each other node: 78 thread-pool workers, each asleep in `futex` on its own address. Its .NET frames are not named. |
| Garnet's replica that answers nothing (M371, A), open | Mac (M418) | The `fs` image built for arm64 fails the same way. `g4` has 113 threads against 16 to 19: 102 thread-pool workers, each asleep in `futex`. |

The two recorded runs were made by other versions of hydo (the 0.4 era and 0.6.0), and the
replays followed them, so a run recorded before this milestone can be read.

## Left for later

- Several vCPUs on hvx: the code reads each vCPU's registers and its current task, but no hvx
  run with `--vcpus 2` was made. KVM ran two vCPUs. The Mac engine has one vCPU.
- On the Mac only the kernels of the fingerprint epoch 7 (`Image-explore-io`,
  `Image-explore-netns-io`, `Image-explore-containers-io`) have their two files. An image of an
  older epoch boots a kernel without them.
- On KVM no thread of the services ran on a vCPU at any reading, so the running task of a kernel
  without SMP was read in a unit test only.
- The KVM kernels of the fingerprint epoch 6 and before have no `.btf` and no `.System.map`, and
  no release ships them; `SYMBOLS=1` of `build-kernel.sh` with their variables makes them.
- A shared library's frames are not named: hydo reads the program's own file only, and a
  dynamically linked program's `libc.so` frames show as addresses. The process's mappings
  (`mm->mm_mt`, a maple tree) are not read, so no library's load address is known, and an
  unwind through a library without frame pointers stops there.
- A runtime with a JIT (.NET, the JVM) keeps its frames in memory that no file describes. The
  Garnet case shows its threads and waits, not its methods.
- A thread that was woken but has not run yet reads `running`, with its old kernel stack.
- The likely holder is a guess. A lock that a function takes through a pointer it was handed
  (a mutex in a structure on the heap) is not found by the code search; then only a stack slot
  with its address names a holder. A lock in a heap structure is named by its address, not by the
  structure that holds it.
- The goroutines need the program's DWARF; a Go program built with `-ldflags=-w` shows its
  threads only.
- A frame's file and line are the innermost inlined function's. A `Lock` that the compiler
  inlined into `main.checkJournal` names `mutex.go:70`. Go's inline tree (`FUNCDATA_InlTree`) and
  DWARF's inlined calls would give the caller's line.
- A dump writes the guest's whole RAM, holes aside. The proofs' guests had 512 MiB; a guest of
  several GiB writes that much to the session's folder for each reading.
- Since Milestone 419 the releases ship the files beside the kernels: the hvx kernel's
  `System.map`, and both files of the KVM and Mac kernels of the fingerprint epoch 7. The KVM and
  Mac kernels of the epochs 6 and before ship without them. A kernel that the install cache
  fetches from another release's archive (docs/design/install-cache.md) comes without them too.
  `--kernel-map` and `--kernel-btf` name files elsewhere.
