# A flaky memory test under hydo (DataFusion issue 26354): not reproduced

This page records an attempt to make an open flaky test of Apache DataFusion fail under hydo. The
test is `memory_limit_validation::smj_mem_validation::smj_with_mem_limit_1` in the test target
`extended_tests` of the crate `datafusion`. It did not fail: not natively on the bare-metal machine,
and not under hydo with 1 to 8 vCPUs and drawn timing. The last section says what hydo lacked.

## The issue

Issue 26354 ("Memory limit test `smj_with_mem_limit_1` is flaky") was open on 2026-12-18. It had no
fix and no linked pull request. Its reporter saw the test fail on 32-vCPU Linux hosts (Amazon
Linux 2023, EC2 c7a.8xlarge) at 55.1.0. The test runs a sort-merge join of 5,000,000 rows under a
memory pool of 40,000,000 bytes. It asserts that the growth of the process's peak resident set
size (RSS) stays below 160,000,000 bytes (152.6 MiB). The growth is the peak RSS of the query minus
the peak RSS of a query over 10% of the rows. The reporter measured about 200 MB in the failing runs,
and wrote that the results are bimodal. The suspected cause is an extra heap arena of glibc's
`malloc`, which was not checked.

The test samples the RSS every 7 ms in a task beside the query
(`datafusion/core/tests/memory_limit_validation/utils.rs`, `measure_max_rss`). The reporter changed
that helper to refresh only the current process and to take a first sample before the query. That
change is in 56.0.0 (commit `8f77b417`, "the RSS sampling fix from #26208"). In 56.0.0 the test moved
from `core_integration` to the target `extended_tests` (pull request 26694).

## The test programs

`build-test.sh` builds the test target in the profile `ci`, as DataFusion's CI builds its extended
tests, with Rust 1.99.1, the version that `rust-toolchain.toml` pins:

| file | source | sha256 |
|---|---|---|
| `bin/extended-56.0.0.test` | the release 56.0.0, the newest release | `d54fe538…` |
| `bin/extended-main.test` | main at `fbe66d79` (2026-12-18) | `780f8531…` |

The programs load the C library of Ubuntu 24.04 (glibc 2.39), which `build-test.sh` downloads by
sha256 into `bin/lib/`. The workload runs the inner test as the test's own runner does: the
program with `DATAFUSION_TEST_MEM_LIMIT_VALIDATION=1` and the test's exact name.

## Native runs

On the bare-metal machine (Xeon E3-1270 v6, 8 threads, Ubuntu 24.04, glibc 2.39), the 56.0.0
program passed every run:

| setting | runs | growth of the peak RSS |
|---|---|---|
| default | 6 | 92.8 to 94.4 MB |
| `MALLOC_ARENA_MAX=1` (one run on 1 CPU, one on 8) | 2 | 102.9 and 103.3 MB |
| `MALLOC_ARENA_MAX=2` (one run on 1 CPU, one on 8) | 2 | 94.1 MB |
| `taskset -c 0` (1 CPU) | 1 | 93.7 MB |
| `RAYON_NUM_THREADS` of 8, 32, and 64 | 3 | 93.2 to 93.9 MB |

The limit is 152.6 MB, so every run had about 58 MB of room. The baseline query's peak was 100 to
104 MB here, against 141 MB in the report.

## Under hydo

`hydo.yaml` has no services. Its workload runs the test once in step 0, and the invariant
`datafusion.test_passes` fails when the test fails. Its message gives both peaks and the growth.
The image was built at the fingerprint epoch 7, and every run is on hvx:

| schedule or exploration | schedules | failed | growth of the peak RSS |
|---|---|---|---|
| `disk=none \| run`, 1 vCPU | 2 | 0 | 95.6 MB, `b8f210e3b282a926` both times |
| `disk=none \| run`, `--vcpus 2` | 1 | 0 | 92.9 MB |
| `disk=none \| run`, `--vcpus 4` | 1 | 0 | 93.3 MB |
| `disk=none \| run`, `--vcpus 8` | 1 | 0 | 93.4 MB |
| `hydo explore --timing --seeds 1-30` | 30 | 0 | 94.1 to 97.5 MB |

The growth moved by at most 4.7 MB over every run, far from the 58 MB that a failure needs. An
exploration with `--vcpus 4 --turns --timing` ran no schedule in 10 minutes and was stopped (the
next section).

What the reported hosts have and these runs lack is the number of CPUs (32 against at most 8),
Amazon Linux's glibc 2.34, and AMD Zen 4 processors. hydo's guest has at most 8 vCPUs. The test
uses tokio's runtime of one thread (`#[tokio::test]`), so DataFusion's settings that follow the CPU
count do not apply to its query.

## What hydo lacked

- A guest has at most 8 vCPUs, and nothing makes a program see more CPUs than the guest has. A
  flake that its reporter sees only on 32-CPU hosts is out of reach.
- `hydo explore --vcpus 4 --turns --timing` ran 0 schedules in 10 minutes. The engine used a whole
  CPU after the boot's snapshot, and the explorer printed only its count of 0. It does not print the
  schedule that runs, nor its turn length, and it has no limit per schedule in wall time. A short
  turn costs that much: `hydo run --vcpus 4 "disk=none q=1024 | run"` did not end in 900 s, and
  the same run at the default turn of 1,048,576 branches took 11.8 s.

## A limit of host time (Milestone 461)

Milestone 461 (tentative number) gave hvx's runs a limit of host time that names a short turn. The
runs below used an image of this example built at the fingerprint epoch 8 (`4e1d0bf8…`), on hvx
with 4 vCPUs:

| run | host time | verdict |
|---|---|---|
| `hydo run --vcpus 4 "disk=none \| run"` | 10.8 s | passes, `990b5865957ef73e` |
| `hydo run --vcpus 4 "disk=none q=1024 \| run" --run-limit 120` | 120.3 s | `ERROR host time workload: the workload did not end in 120 s of host time; its vCPU turns of q=1024 guest branches on 4 vCPUs are 1024 times shorter than the default of 1048576, ...` |
| `hydo explore --vcpus 4 --turns --timing --seeds 1-20 --workers 1 --run-limit 120` | 619.8 s | 20 schedules, no failure; 4 drawn turns (`q=91`, `q=1262`, `q=6218`, `q=9096`) counted as not run |

The exploration ran 18 schedules in its first 10 minutes. Before the milestone, the exploration
of the previous section ran none in 10 minutes. Its worker printed the schedule and the turn of
each run that took longer than 60 s.
