# A flaky Rust doctest under hydo (DataFusion issue 20027)

This page records how hydo made an open flaky test of Apache DataFusion fail on every run. The
test is the doctest of `spill::spill_pool::channel` in the crate `datafusion-physical-plan`. A
writer task pushes 5 record batches into a spill file, a reader task reads them, and the test
asserts that the reader read 5. The flake is a race between two threads of one process. The fix
already exists: pull request 20159. The last section lists what hydo lacked for this test.

## The issue

Issue 20027 ("Indeterministic test failure in `SpillPool`") was open on 2026-12-18. The doctest
failed once in CI at commit `af771970` and did not fail again when it was run many times. Pull
request 20067 tried to fix it and was closed without a merge. Its author wrote that pull request
20159 fixes the problem. Pull request 20159, titled "Fix Arrow Spill Underrun" (commit `1799c314`,
merged on 2026-02-06), closed issue 19425, which reports the same cause in a real query. Nobody
confirmed on issue 20027 that pull request 20159 fixes the doctest, so the issue stayed open.

The same doctest had failed before: issue 19058, fixed by pull request 19110 in December 2025.
Issue 20027 came after that fix.

## The programs

`rustdoc` compiles each doctest into a program of its own. `spill_channel.rs` is the doctest's
code as an example program: the same lines, the hidden lines shown, and one more line that
prints the count before the assertion. `build-test.sh` copies it into
`datafusion/physical-plan/examples/` of three commits and builds it with Rust 1.99.1 in the
profile `ci`:

| file | commit | sha256 |
|---|---|---|
| `bin/spill-buggy` | `1799c314~1`, the commit before the fix | `28a44fa7…` |
| `bin/spill-fixed` | `1799c314`, pull request 20159 | `c1e95d7c…` |
| `bin/spill-56.0.0` | the release 56.0.0, the newest release | `13efdc1d…` |

The programs load the C library of Ubuntu 24.04, which `build-test.sh` downloads by sha256 into
`bin/lib/`, as the Qdrant example does.

## Native rates

The runs below used the commit before the fix on the bare-metal machine (Xeon E3-1270 v6, 8
threads, Linux 6.8).

| how | runs | failed | counts read |
|---|---|---|---|
| one at a time | 200 | 0 | 5 |
| 8 at once, beside a build | 480 | 2 | 1 |
| one CPU (`taskset -c 0`), `TOKIO_WORKER_THREADS=2` | 300 | 4 | 1 |
| one CPU, `TOKIO_WORKER_THREADS=4` | 300 | 1 | 4 |

The fixed program failed 0 of 200 runs one at a time.

## Why the test fails

At `1799c314~1`, `SpillPoolWriter::push_batch` appends the batch to the file's IPC writer and wakes
the reader. It does not flush the writer
(`datafusion/physical-plan/src/spill/spill_pool.rs:196`). On its first wake-up the reader creates
its stream with `read_spill_as_stream` (`spill_pool.rs:538`). That stream reads the file in a
background task (`spawn_buffered`, `spill_manager.rs:189`), ahead of the reader. The reader's thread
can run while the writer has pushed some batches and has not finished the file. Then the background
task reads the bytes on disk so far, reaches the end of the file, and ends. The reader then ends with
1 to 4 batches.

For this to happen, the writer's thread must stop between two pushes while the reader's thread
runs. The doctest uses `#[tokio::main]`, which starts one worker thread per CPU. On an idle machine
with several CPUs the writer pushes all 5 batches in a few microseconds, before the reader's thread
wakes. On one CPU with two worker threads, a timer interrupt between two pushes is enough.

On 56.0.0 and on main (`fbe66d79`, 2026-12-18) `push_batch` flushes after every batch
(`spill_pool.rs:244`), and the reader reads without the background task
(`read_spill_as_stream_unbuffered`, `spill_pool.rs:617`).

## Under hydo

`hydo.yaml` has no services. Its workload runs the program `count` times in one step, with
`TOKIO_WORKER_THREADS` set to `workers`. The invariant `datafusion.spill_channel_reads_all` fails
when a run exits with an error, and its message gives the count that the reader read. The images
were built at the fingerprint epoch 7, and every run below is on hvx.

The first tries followed `hydo guide flaky-tests`, with one program run per hydo run and tokio's
default of one worker per vCPU. None of them failed:

| image | how | schedules | failed |
|---|---|---|---|
| `count=1` | one vCPU, `disk=none \| run` | 1 | 0 |
| `count=1` | two vCPUs, `disk=none \| run` | 1 | 0 |
| `count=1` | `--vcpus 2 --sweep turns` (turns of 64 to 2,097,152 branches) | 12 | 0 |
| `count=20` | `--vcpus 2 --turns --timing --seeds 1-40` | 40 | 0 |
| `count=20` | `--vcpus 4 --turns --timing --seeds 1-40` | 40 | 0 |

On hvx the vCPUs take turns, so two worker threads on two vCPUs never run at the same instant. The
writer's 5 pushes fit in one turn. The native runs on one CPU gave the setting that works: two
worker threads on one vCPU, and a timer tick between two pushes. The image built with
`count=20` and `workers=2` (the defaults of `hydo.yaml` now) and the exploration
`hydo explore --preempt --timing --seeds 1-60` failed 21 of 60 schedules, and all 21 failed again
on their re-run. A failing schedule failed 1 to 4 of its 20 program runs, with counts of 1 to 4.
The explorer shrank the first failure to two tick-timing tokens:

The exploration's image had the same programs and settings as the final `hydo.yaml`, whose text
differs in its comments and defaults. The image holds the manifest's text, so its fingerprints
differ. The schedules below ran on the images of the final `hydo.yaml`:

| program | schedule | verdict | fingerprint |
|---|---|---|---|
| before the fix | `disk=none dseed=0 tjx=246:373896,248:109901 \| run` | fails: `failed 1 of 20: batches_read: 2` | `565f815471b96eff` (3 runs) |
| before the fix | `disk=none \| run` | passes 20 of 20 | `a0bcda373e282d3f` |
| pull request 20159 | `disk=none dseed=0 tjx=246:373896,248:109901 \| run` | passes 20 of 20 | `4a960be93a55764b` (2 runs) |

On the exploration's image the failing schedule gave `3735dae3a42fdeb0` in 4 runs, the same
schedule on the fixed program `bdd040a5ed45f3a0` in 2 runs, and `disk=none | run` passed
(`8991a30d07b39bdf`).

The token `tjx=246:373896,248:109901` is an explicit list of timer ticks and their delays: it
delays the guest's ticks 246 and 248. The delays move a tick into the writer's pushes, and the
kernel switches to the reader's thread there.

The same 60 seeds on the fixed program and on 56.0.0 failed 0 of 60 each. The saved schedule
`regressions/spill-reader-stops-early.schedule` holds the failing schedule with
`# expect: violation`, the verdict on the default image (the commit before the fix).
`hydo repro --regressions` on that image printed `1 of 1 regressions as expected`.

## At the fingerprint epoch 8 (Milestone 461)

Milestone 461 (tentative number) closed the three gaps of the next section. The runs below used
the programs that `build-test.sh` built again from scratch, with the same sha256 values, and
images built at the fingerprint epoch 8 with the final `hydo.yaml`. `hydo build hydo.yaml --set
variant=fixed` wrote its image into `hydo-out/params-variant-fixed/`, beside the default image.

`hydo explore --seeds 1-30 --workers 1` on the default image, without an option:

| hydo | schedules that differ | failed | first failure |
|---|---|---|---|
| before Milestone 461 | 1 (`disk=none dseed=0 \| run`, 29 repeats) | 0 | none |
| Milestone 461: `--preempt --timing` by default | 17 | 5 (seeds 1, 3, 4, 26, 27) | seed 1, after 8 s |

The explorer shrank the first failure to the schedule of the epoch 7:

| image | schedule | verdict | fingerprint |
|---|---|---|---|
| default (the commit before the fix) | `disk=none dseed=0 tjx=246:373896,248:109901 \| run` | fails: `failed 1 of 20: batches_read: 2` | `feffde8b9cb18520` (2 runs) |
| `--set variant=fixed` (pull request 20159) | the same | passes 20 of 20 | `bf68ffac33f1a803` (2 runs) |

`hydo repro --regressions` on the default image gave `1 of 1 regressions as expected`. `hydo
explore --set variant=fixed --seeds 1-30 --workers 1` failed in none of 30 schedules.

## What hydo lacked

- The guide's method for a race between threads is a turn sweep on several vCPUs. This race needed
  the opposite: one vCPU, more runtime threads than vCPUs, and forced ticks (`--preempt`). The guide
  does not say when to choose each setting. The Qdrant example sets `TOKIO_WORKER_THREADS` too, but
  the guide names the variable only for that example.
- A parameter of `hydo.yaml` is fixed when the image is built, and `hydo build --set` writes the
  image to the same path for every value. Each variant here needed a copy of the folder.
- The guide's build section shows a Go test only. A Rust test program that loads the C library
  needs the library files beside it, and each example writes its own script to fetch them.
