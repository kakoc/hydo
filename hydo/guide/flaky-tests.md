# Flaky tests: run a test program under hydo

A flaky test passes on some runs and fails on others with the same code. Often the cause is a
race between threads of one test process. hydo runs the test program in a guest whose execution
is the same on every run, so a failing run fails again every time. You can then change one
setting, such as the vCPU count or the turn length, and see the verdict change. This page shows
how to set up such a project, which settings reach a race, and how to find the turn length where
the verdict changes.
The worked examples are in hydo's repository: `hydo/onboard/examples/nats-flaky-8363` (a Go test
of nats-server) and `hydo/onboard/examples/datafusion-flaky-20027` (a Rust doctest of Apache
DataFusion).

## The first setting to try: more runtime threads than vCPUs

Start with this setting when the test runs on an async runtime: tokio in Rust, or the Go
runtime.

1. Run the test on one vCPU, the default of `hydo run` and `hydo explore`.
2. Give the runtime two worker threads: `TOKIO_WORKER_THREADS=2` for tokio, `GOMAXPROCS=2` for Go.
3. Let the explorer move the guest's timer ticks: `hydo explore --preempt --timing`.

A timer tick then can stop one thread between two of its steps and run the other one, as a
busy machine does. DataFusion's flaky `spill_pool::channel` doctest failed in 5 of 30 schedules
of this setting, the first after 8 s. Each run started the program 20 times. Turn sweeps and
drawn turns on 2 and 4 vCPUs failed in 0 of 93 schedules. On several vCPUs, hvx runs one vCPU at a
time for a whole turn, and the doctest's writer task pushed all five of its batches in one turn.

`hydo explore` uses `--preempt --timing` by default for a test program on one vCPU. The default
applies when the manifest has `workload.kind: test`, no `faults:`, and the command names no
option that varies the timing:

```text
hydo explore: a test program (workload.kind: test) on one vCPU, and no option that varies its timing: drawing --preempt --timing, ...
```

Without this default, every seed of such an exploration drew the same schedule: on the DataFusion
example, `hydo explore --seeds 1-30` ran `disk=none dseed=0 | run` once and counted 29 repeats.
With it, the same command failed in seeds 1, 3, 4, 26 and 27, and shrank the first failure to
`disk=none dseed=0 tjx=246:373896,248:109901 | run`. Use the turn lengths of several vCPUs (the
next sections) when one vCPU does not fail the test.

## The project: `workload.kind: test`

A test project has no services. Its workload runs the test program once, and an invariant turns
the test's own output into a verdict:

```yaml
name: my-flaky-test
root:
  files:
    - {src: bin/pkg.test, dst: /bin/pkg.test, mode: "0755"}
data:
  dirs: [t]
workload:
  kind: test
  steps: 1
  run: |
    [ "$HYDO_FROM" = 0 ] || exit 0
    cd /data/t
    /bin/pkg.test -test.run '^TestName$' -test.count=2 -test.v > out 2>&1
    echo 0 >> $HYDO_ACKED
invariants:
  - id: test.passes
    cmd: |
      grep -q -- '^--- FAIL' /data/t/out && { grep -m1 _test.go /data/t/out; exit 1; }
      exit 0
```

With `workload.kind: test`:

- `workload.steps` may be 1. Faults that the explorer draws for later steps are moved into the
  workload's own steps.
- `faults:` is optional. Without it, the explorer draws no fault kinds. It varies only what its
  options add: tick jitter (`--timing`), preemption points (`--preempt`) and vCPU turn lengths
  (`--turns`, `--sweep turns`).
- A failure that no fault explains is in the class `test-failed`. A system workload's failure is
  in the class `durable-defaults`.

## Build the test program

Build one program that runs the test, with the toolchain the project pins. The guest has no
compiler and no network, so the program and every file it loads go into the image.

### A Go test

Build a static program:

```sh
CGO_ENABLED=0 GOOS=linux GOARCH=amd64 go test -c -trimpath -o bin/pkg.test ./pkg
```

- Run the test at least twice in one process (`-test.count=2`) when its failure depends on what
  an earlier iteration leaves behind, such as a goroutine that has not exited yet.
- Set `GOMAXPROCS=2` in the workload for the setting of the first section. Without it, Go uses
  one processor per vCPU of the guest.
- A `-race` program needs cgo, so it needs a dynamic program and the C library in the image, as
  a Rust program does.

### A Rust test

`cargo test --no-run` builds one test program for each test target and prints its path. Use the
profile that the project's CI uses, for example `--profile ci` for DataFusion. A doctest has no
program of its own: copy its code into `examples/<name>.rs` of its crate and build it with
`cargo build --example <name>`. The DataFusion example does that in its `build-test.sh`.

```sh
cargo test --release -p <crate> --test <target> --no-run --locked \
  --target x86_64-unknown-linux-gnu --message-format=json-render-diagnostics > build.json
strip -o bin/pkg.test "$(grep -o '"executable":"[^"]*"' build.json | tail -1 | cut -d'"' -f4)"
```

The program loads the C library of the build machine. Put the same files into the image, from
the distribution's packages:

- `ld-linux-x86-64.so.2`, `libc.so.6` and `libm.so.6` from the package `libc6`.
- `libgcc_s.so.1` from the package `libgcc-s1`.
- Any other library that `ldd bin/pkg.test` lists, from its own package.

Take the packages of the release that built the program, so that the library is not older than
the one the program was linked against. `build-test.sh` of the DataFusion example downloads Ubuntu
24.04's packages from a fixed snapshot and checks each sha256, so the image is the same on every
machine. Copy its function `fetch_deb`, the lines `SNAP=` to
`LIBGCC_DEB_SHA=` that name the packages, and its two calls of `fetch_deb`. The manifest then lists the
files:

```yaml
root:
  files:
    - {src: bin/pkg.test, dst: /bin/pkg.test, mode: "0755"}
    - {src: bin/lib/ld-linux-x86-64.so.2, dst: /lib64/ld-linux-x86-64.so.2, mode: "0755"}
    - {src: bin/lib/libc.so.6, dst: /lib/x86_64-linux-gnu/libc.so.6, mode: "0755"}
    - {src: bin/lib/libm.so.6, dst: /lib/x86_64-linux-gnu/libm.so.6, mode: "0644"}
    - {src: bin/lib/libgcc_s.so.1, dst: /lib/x86_64-linux-gnu/libgcc_s.so.1, mode: "0644"}
```

Run the program with `LD_LIBRARY_PATH=/lib/x86_64-linux-gnu`, as the Rust examples do. Set `TOKIO_WORKER_THREADS=2` for a test on tokio's runtime of several
threads (`#[tokio::main]`, `#[tokio::test(flavor = "multi_thread")]`). The workload of the
DataFusion example runs the program 20 times in one step, because one run of it fails rarely:

```yaml
workload:
  kind: test
  steps: 1
  run: |
    [ "$HYDO_FROM" = 0 ] || exit 0
    export TOKIO_WORKER_THREADS=2
    cd /data/t
    i=0
    while [ $i -lt 20 ]; do
      LD_LIBRARY_PATH=/lib/x86_64-linux-gnu TMPDIR=/data/t /bin/pkg.test >> out 2>&1
      echo "rc=$?" >> out
      i=$((i+1))
    done
    echo 0 >> $HYDO_ACKED
```

The invariant then fails when a line `rc=` is not `rc=0`.

## Several builds of one test: `hydo build --set`

A parameter of `hydo.yaml` (`params:`) picks a value when the image is built, for example the
program of the commit before a fix or after it. `hydo build --set` with a value other than the
manifest's own writes the image into a folder of its own, next to the default build:

```sh
hydo build hydo.yaml                         # hydo-out/explore-ob-<name>-disk.img
hydo build hydo.yaml --set variant=fixed     # hydo-out/params-variant-fixed/explore-ob-<name>-disk.img
hydo run --set variant=fixed "disk=none | run"
hydo explore --set variant=fixed --seeds 1-60
```

`--set` on `hydo run` and `hydo explore` takes the image whose build parameters have those
values. Without `--set`, they take the default build.

## Threads on one processor or on several

A race between threads needs the threads to run at the same time, or to be switched at the right
instruction.

- On one vCPU (the Mac engine, or hvx or KVM without `--vcpus`), a second thread runs
  only when the first one blocks or a timer interrupt arrives. KVM and the Mac count guest time in
  VM exits, so a window of a few microseconds with no exit in it is never interrupted. On KVM the
  nats-server test failed on every one of 209 schedules, whatever the timing tokens.
- On hvx with several vCPUs (`--vcpus N`, up to 8), the vCPUs take turns of exactly `q=` guest
  branches (default 2^20). The other vCPU's threads run between the turns, so the turn length
  decides where the threads interleave. The nats-server test fails at `q=18870` and passes at
  `q=18813` on two vCPUs, each twice with one fingerprint. These are the values of the
  fingerprint epoch 5; another epoch, image or engine can move the boundary.

```sh
hydo run --vcpus 2 "disk=none q=18870 | run"
hydo run --vcpus 2 "disk=none q=18813 | run"
```

- On the KVM engine with several vCPUs (`--backend kvm --vcpus N`, up to 8), the vCPUs take turns
  of `q=` VM exits (default 256), so a turn can end only at an exit. That still reaches races
  whose threads meet at a wake-up or a clock read. On two vCPUs the nats-server test passes at
  `q=3`, `q=8`, `q=12`, `q=16`, `q=24` and `q=32`. It fails at the default turns, at `q=1`, `q=2`,
  `q=4` and `q=6`, and at `q=48` and longer. The verdicts are the same on five AMD hosts and one
  Intel host; the values are in the example's `RESULTS.md`.

```sh
hydo run --backend kvm --vcpus 2 "disk=none q=16 | run"
```

The run's `result.json` records the vCPU count, so `hydo repro <run dir>` runs it again on as many
vCPUs.

## Find where the verdict changes: `--sweep turns`

```sh
hydo explore --vcpus 2 --sweep turns --out turns
```

The sweep runs the schedule `disk=none | run` (or `--sweep-with "<schedule>"`) with 12 turn
lengths from 64 to 2,097,152 branches. Then it bisects every pair of neighbouring lengths whose
verdicts differ, until they are at most 100 branches apart. Each boundary's two lengths run a
second time. The options are:

- `--turn-range LO-HI`: the lengths searched (default `64-2097152`).
- `--turn-points N`: the size of the first grid (default 12).
- `--turn-resolution N`: how close the two lengths of a boundary get (default 100; 1 is exact).

The sweep prints each boundary with the `hydo run` command of both lengths. `report.md` has the
same, and every length it ran with its verdict and fingerprint. `exploration.json` has them in
`turn_sweep`, and `hydo repro <out dir>` runs the failing length of every boundary again.

On KVM the turn lengths are VM exits, so the sweep's defaults are other ones: 12 lengths from
1 to 4,096 exits (`--turn-range 1-4096`), narrowed to one exit (`--turn-resolution 1`). On the
nats-server image the default KVM sweep made 20 runs and found two boundaries: `q=15` fails and
`q=16` passes, and `q=39` passes and `q=40` fails. Both hosts it ran on, AMD EPYC 9V74 and 7763,
gave the same fingerprints.

```sh
hydo explore --backend kvm --vcpus 2 --sweep turns --out turns
```

The verdict need not change only once. The sweep bisects only between the lengths it ran, so a
narrow band of other verdicts between two grid points stays hidden. On the nats-server image
the default sweep made 21 runs at the fingerprint epoch 4 and found one boundary, between
`q=19726` (passes) and `q=19783` (fails). A dense sweep of 17,000 to 19,000 found five
boundaries in 56 runs: failing bands start at 18,103, 18,421 and 18,895. The default sweep
stepped over all three: its grid points `q=7222`, `q=18585` and `q=19498` pass. At the
fingerprint epoch 5 the test fails at most lengths: of the default sweep's 27 runs, 6 passed,
between `q=5911` and `q=7222` and between `q=18585` and `q=18813`. It found two boundaries:
`q=5842` fails and `q=5911` passes, and `q=18813` passes and `q=18870` fails.

```sh
hydo explore --vcpus 2 --sweep turns --turn-range 17000-19000 --turn-points 41 \
  --turn-resolution 10 --out turns-dense
```

| turn lengths | verdict |
|---|---|
| 18,000 to 18,165 | passes (but 18,140 fails) |
| 18,171 to 18,387 | fails |
| 18,394 to 18,455 | passes |
| 18,461 to 18,606 | fails |
| 18,612 to 18,802 | passes |
| 18,808 to 19,000 | fails |

## Where the forced preemption points fired (KVM and the Mac)

On one vCPU of the KVM or the Mac engine, `pct=<seed> pctn=<n> pctk=<exits>` puts `n` forced
preemption points at seeded VM exits among the first `pctk` exits of the workload. At a point
whose guest timer is armed, the guest's clock jumps to the timer's deadline, so the timer
interrupt preempts the thread that runs there. A verdict can change between `pctn=39` and
`pctn=40` (the Qdrant example `hydo/onboard/examples/qdrant-flaky-10200`, on its image built at
the fingerprint epoch 2; at epoch 3 its failure needs a pause of the test's thread). The first 39 points
of both schedules are the same, so the fortieth point decides. To see where each point fired, set
`HYDO_PREEMPT_RECORD=1`:

```sh
HYDO_PREEMPT_RECORD=1 hydo run --backend kvm "disk=none pct=ec699251106e8e0c pctn=40 pctk=3000 | run" --out r40
HYDO_PREEMPT_RECORD=1 hydo run --backend kvm "disk=none pct=ec699251106e8e0c pctn=39 pctk=3000 | run" --out r39
hydo diff r39 r40                          # the first point where the two runs' records differ
hydo inspect events r40 --kind preempt     # every point, at the stop that follows it
```

The run directory then has `one.preempt.jsonl`, one JSON line per point:

- `i`: the point's index in exit order.
- `exit`: the engine's exit count where it fired.
- `result`: what the point did. `moved` means the clock moved to the timer's deadline. `due`
  means the timer was already due. `missed` means no timer was armed, so the point did nothing.
- `vtime_ns`, `to_ns`: the guest's clock before the point and after it.
- `pc`, `mode`, `page_table`, `thread_pointer`, `sp`: the guest's registers at the point. They
  are the instruction, `user` or `kernel`, the page-table root (the process) and the user thread
  pointer (the thread). The thread pointer is the FS base on x86_64 and TPIDR_EL0 on arm64. The
  last one is the stack pointer.

The engine only reads registers, so the fingerprints are the same with and without the records.
hvx has no such record yet: its preemption points (`pp=`, `xt=`) fire inside the kernel module.

## Explore the timing

```sh
hydo explore --vcpus 2 --turns --timing --seeds 1-60
```

`--turns` draws a turn length for half of the schedules. `--timing` adds tick jitter. The report's
"by hand" lines carry `--vcpus`, so a copied line runs the same schedule. On the nats-server image
this exploration gave 56 failures and 4 passes at the fingerprint epoch 1. Every pass had turns
of at most 9,096 branches.
Each failure is in the class `test-failed`.

On KVM, `--turns` draws a turn length in exits. A third of the drawn lengths are 1 to 32 exits,
a third 33 to 255, and the rest 128 to 512, around the default of 256. On the nats-server image,
`hydo explore --backend kvm --vcpus 2 --turns --seeds 1-40` drew a turn length for 21 schedules.
It gave 8 passes and 32 failures. `hydo repro` ran the 32 failures and the minimal schedule
again, and all 33 gave their recorded fingerprints. `--bursts` and `--turn-margin` are hvx's
options.

On hvx, `--preempt` draws a shorter tick period (`pp=65536` or `pp=16384`) or extra ticks
(`xt=`). With `--timing` too, the drawn tick jitter stays below half of that period, because hvx
refuses a jitter delay of a tick period or more. The engine refuses a schedule it cannot arm
before any VM, for example a hand-written `tjmax=500000` with `pp=65536`. `hydo run` stops with
the reason. The explorer records such a run with the class `refused` and counts it in
`refused`, never as a failure.

## A run that takes long: `--run-limit`

A short turn makes a run slow on hvx. Each turn's end makes the host switch the vCPUs, so a turn
of 1,024 branches costs about a thousand times more switches than the default turn. A memory test
of DataFusion ran for 10.8 s at the default turn on 4 vCPUs, and did not end in 900 s with
`q=1024`.
`--turns` draws turns of 1 to 10,000 branches for one schedule in ten.

hvx ends a phase of a run (the workload, the checks, the recovery) after 900 s of host time.
The KVM and Mac engines end a phase after 7,200 s. That limit is for a run that would never end.
The longest real runs there, Twenty's on KVM, took up to 2,268 s. `--run-limit SECS` on `hydo run`,
`hydo repro` and `hydo explore` sets the limit on every engine. A phase that runs out of it ends the run with `TIMEOUT workload` (or `check`,
`recovery`). When the run's turns are shorter than the default on several vCPUs, the verdict names
the turn instead. The explorer counts such a run with the class `not-run`, as a schedule that
tested nothing, and does not run it again:

```text
ERROR host time workload: the workload did not end in 120 s of host time; its vCPU turns of q=1024 guest branches on 4 vCPUs are 1024 times shorter than the default of 1048576, and every turn's end costs the host a switch of vCPUs. Give a longer q=, or more host time with --run-limit SECS
```

On the KVM and Mac engines a short turn costs little, and the slow runs come from the clock. Their
guest clock moves only at VM exits, so a program that computes between reads of its own clock gets
little guest time for much host time. At the limit these engines compare the guest's seconds with
the host's. When the guest's clock moved less than a hundredth of the host time, the verdict says
so, and the explorer counts the run as not run. A workload that computed until 20 s of its own
clock had passed ended like this on KVM with `--run-limit 120`:

```text
ERROR host time workload: the workload did not end in 120 s of host time; the guest's clock moved 0.098 s in it, 1222 times slower than the host's. The guest computed between VM exits, and this engine's clock moves only at exits, so a program that waits for a time of its own clock runs that much longer. Give more host time with --run-limit SECS
```

Without a limit, the same run had not ended after an hour.

The KVM and Mac engines also watch the clock while the guest computes between VM exits. When the
clock moves less than a thousandth as fast as the host time of that computing for 30 s, the engine
writes one line to its log. The line names the address where the guest computed most often. After
300 s of such computing the run ends as a SPIN, an invalid run, and `hydo run` names the cause
first among the likely causes. `HYDO_KVM_CRAWL_SECS` and `HVM_CRAWL_SECS` set that
time, and 0 turns the watcher off.

A crawling clock cannot tell an endless loop of the system from a program that waits for a time
of its own clock: both compute, and the clock barely moves. The system's own limits, such as a
workload's `timeout`, count guest time, so neither gets the time that its limits need. That is
why such a run tells nothing of the system. A system that hangs and waits gets its time, because an idle guest's
clock jumps to its next timer. Its run ends with `TIMEOUT` or with a violation, and the explorer
shrinks it.

While a run takes long, `hydo explore` prints a line for it after 60 s and each time that time
doubles:

```text
worker 0: seed-14 has run for 60 s: disk=none dseed=0 q=91 qs=7733f65d4857efe | run (turns of q=91 guest branches on 4 vCPUs, 11522 times shorter than the default 1048576: each turn's end costs the host a switch, so such a run is slow; --run-limit SECS ends it sooner)
```

On that memory test, one run at the default turn takes about 11 s. `hydo explore --vcpus 4 --turns
--timing --seeds 1-20 --workers 1 --run-limit 120` ran 18 schedules in its first 10 minutes,
and counted 4 of them as not run. Without a limit, the exploration of seeds 1 to 30 ran no schedule in 10
minutes, because seed 1 draws `q=1262`.

## A test that fails when its whole process stops

Some tests fail only when the whole test process gets no CPU for some milliseconds. A container
with a CPU limit does that: when the container has used its CPU time for the period, all its
threads wait. hydo's timing tokens change which thread runs next. They do not stop every thread
for a given time, so they do not reach such a failure.

A pause of the workload does. The timed pause `P=workload@<step>~<start ms>:<length ms>` stops
every process of the workload, the test program here, at a moment of guest time inside the step:

```sh
hydo run "disk=none | run P=workload@0~4:45"     # stopped 4 ms after the step's start, for 45 ms
hydo explore --pause-workload --seeds 1-100       # draws such pauses (hydo guide faults)
```

The example is `hydo/onboard/examples/etcd-flaky-22796` (etcd's `TestCacheCompactionResync`).
Its test never failed under the timing tokens alone. With a pause of the workload:

| engine | schedule | verdict | fingerprint |
|---|---|---|---|
| Mac | `disk=none \| run P=workload@0~4:45` | fails: `expected cached revision 5 after compaction, got 20` | `24dedf9da7af0a08` (3 runs) |
| Mac | `disk=none \| run P=workload@0~4:35` | passes: the pause is too short | `b8b9b46b4027b5af` (2 runs) |
| Mac | `disk=none \| run P=workload@0~8:45` | passes: the pause starts too late | `9402add9274c87ce` (2 runs) |
| hvx | `disk=none \| run P=workload@0~155:45` | fails, with the same line | `2ae2f4390bb012b8` (3 runs) |
| hvx | `disk=none \| run P=workload@0~155:30` | passes: the pause is too short | `3244703db66dae96` (2 runs) |
| hvx | `disk=none \| run P=workload@0~170:45` | passes: the pause starts too late | `42f3053533e11faa` (2 runs) |

The failing start differs between the engines, because each engine's guest clock runs at its own
pace. Find it with runs of `P=workload@0~<start>:60` at several starts. Or let
`hydo explore --pause-workload --pause-max <ms>` draw it: on hvx that exploration failed 3 of 200
schedules with `--pause-max 200`, on the Mac 13 of 100.

The same pause works on every engine, because the guest's own clock measures it. A CPU limit in
the guest (a cgroup `cpu.max` with busy loops beside the test) works only on hvx. On the Mac and
on KVM a busy loop makes no VM exits, so it uses no guest time and never uses up the limit.

## A test that fails when one thread stops

Some tests race two threads of one process: a check in the test's thread against a background
worker. Such a test fails only when the check's thread stops at the wrong moment while the worker
runs on. A pause of the workload stops both threads, so it does not reach the race. A pause of a
thread does:

```sh
hydo run "disk=none | run P=workload/nosuch@0~3000:10"           # names the workload's threads
hydo run "disk=none | run P=workload/tests::wal_reco@0~4433:500" # stops the test's thread only
```

The first run stops nothing. Its control transcript names the threads the workload has at that
moment: `busybox, collection.test, tests::wal_reco, tokio-rt-worker (4)`. The test's thread is
named after the test, cut to 15 bytes.

The example is `hydo/onboard/examples/qdrant-flaky-10200` (Qdrant's
`test_wal_replay_loads_pending_to_queue`). The test reads the length of a queue that a worker
empties, and fails at 0. On hvx with one vCPU, without a pause, it reads 35 on every run:

| schedule | verdict | fingerprint |
|---|---|---|
| `disk=none \| run P=workload/tests::wal_reco@0~4433:500` | fails: `length: 0, op_num: Some(500)`, the line of the upstream report | `4ae6099ea6e753a6` (3 runs) |
| `disk=none \| run P=workload/tests::wal_reco@0~4432:500` | passes: the pause starts 1 ms early, `length: 35` | `ab031f4dc2b53472` (3 runs) |
| `disk=none \| run P=workload/tests::wal_reco@0~4433:200` | passes: the pause is too short, `length: 3` | `f929e23e369aa175` (2 runs) |
| `disk=none \| run P=workload@0~4433:500` | passes: the whole process stops, `length: 35` | `fe44e7e86b9ea884` (2 runs) |
| the failing schedule on the fixed test | passes | `50b14ca4fb2e871d` (2 runs) |

The pause fails the test only when it starts while the test's thread waits for a blocking task.
Such windows are about 1 ms wide and come back every 2 to 4 ms. Find the moment from the test's own
output first: a run whose output lines carry the guest's uptime shows when the test reloads the
data. Then let the explorer draw starts around it:

```sh
hydo explore --pause-thread tests::wal_reco --pause-min 4400 --pause-max 4500 \
  --pause-lengths 500,1000 --seeds 1-100
```

On hvx it found 6 failures in 100 schedules, all reproduced, and shrank one to a 250 ms pause at
4,433 ms. With starts drawn from 0 to 5,000 ms it found none in 300 schedules.

A pause of threads needs the guest kernel's cgroup v2 freezer. hvx's guest kernel has it. On the
Mac and KVM engines, an image built at fingerprint epoch 3 or later boots a guest kernel with it.
An older image is refused there, with a message to rebuild it. Each engine counts guest time in its
own way, so the failing start differs. On the Mac engine, with an arm64 build of the test, the
reload comes at about 0.35 s after the workload starts. Pauses of 500 ms from 320 to 400 ms failed
at 11 starts. One of them is `P=workload/tests::wal_reco@0~321:500` (`f8b4f53073649991`, 2 runs).
The fixed test passes with that pause. `pause-check.sh` in the example finds such a start on the
Mac or KVM engine: it reads the reload's time from a copy with timed output, then tries every
millisecond around it.

## Steer the search by a number the test prints

The steered search is experimental: on the one test it was measured on, it did not help (the
numbers are at the end of this section). Some tests print how close they came to failing. The Qdrant example's test prints the length of
a queue that must not be empty, and fails at 0. A steered search keeps the schedules whose runs
printed the smallest numbers and spends half of its schedules on one change to them:

```sh
hydo explore --backend kvm --timing --preempt --seeds 1-400 --workers 1 \
  --steer-match 'length: (\d+)' --steer-stop
```

`--steer-match` takes the number from the first capture group. A manifest's `steer:` entry names
the pattern once, and `--steer <id>` takes it. A Rust test can report the number with
`hydo_assert::minimize` (the SDK's cargo feature `steer`). `--steer-goal max` steers towards
larger numbers. `--steer-mix 0` runs the same seeds without changes, which is the comparison to
make.

On the Qdrant test the steered search did not find the failure sooner. Over five seed ranges on
KVM, the plain exploration failed first after a median of 72 schedules, the steered search after
118. The changed schedules printed small lengths twice as often as random ones, but failed no
more often: the failing run's neighbour `pctn=39` prints 22, not 1. Report a number whose small
values come just before the failure. `docs/design/steered-search.md` in hydo's repository has the
measurements.
