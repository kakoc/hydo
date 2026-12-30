# The leak finder: exact counts that grow with the commands (Milestone 568, tentative number)

Status: built on hvx. `--leaks` of `hydo run`, `hydo explore`, `hydo repro` and `hydo shrink`, and
`HYDO_LEAKS`, are opt-in. A reading sends nothing to the guest, so no recorded fingerprint
moves, and a run without a leak keeps its fingerprint, its control transcript, and its verdict.
The numbers are in [Measurements](#measurements) and [The proof](#the-proof).

## The problem

A leak is a resource that a program takes for a request and never gives back: an open file, a
socket, a thread, a process, or a buffer. On a real server it shows after hours, as a slow
climb among the requests in flight, the caches, and the garbage collector. A soak test there
needs a long run and a threshold that the noise does not cross.

Nothing in hydo found a leak. The resource account (Milestone 406,
[resource-account.md](resource-account.md)) reads each service's processes, threads, resident
memory, and open files from guest memory. It reads them only at each service's exit and at the
verdict, at most 8 times a run. `hydo run --memory` (Milestone 239) reads the peak memory at the end.
`perf:` (Milestone 237) compares the work of two versions. Section 6 of
[cost-tracking.md](cost-tracking.md) proposed counters per acknowledged operation for CI, not a
growth test.

In a hydo run, every count is the kernel's own and repeats bit for bit. A growth of one file
descriptor per command is then a signal with no noise around it.

## Measurements

All runs ran on the bare-metal machine with hvx, the 0.16.0 release's guest files, and this
branch's programs. Each run read the counts after every command (`--leaks`), on the schedule
`disk=none | run`. Six examples served as healthy systems:

| example | what it runs | commands | readings twice the same bytes | fingerprint and control hash with and without `--leaks` |
|---|---|---|---|---|
| `redis-composed` | Redis, with the release's Redis | 38 | yes | `5fb3e6476bc3ff27`, `5dc25b4b5ec48018` both |
| `shiori` | Shiori (Go, SQLite) | 33 | yes | `2b7fbbf36a922af1`, `5568254dbb2c4ec0` both |
| `kanboard` | Kanboard (PHP) and PostgreSQL | 33 | yes | `17e799fbd839cd99`, `5c7c79d3be38a046` both |
| `dufs` | dufs (Rust file server) | 33 | yes | `de2a21d5554bf851`, `a561b4b0de4e08b4` both |
| `papra` | Papra (Node.js, SQLite) | 33 | yes | `c774cc4bd3e0f915`, `428c0c2fd8cb9a47` both |
| `silverbullet` | SilverBullet (Deno) | 33 | yes | `fb43ad6a8e6e1a73`, `b93f466be0b8b69d` both |

Copies of the five real apps and of `redis-composed` with 100 rounds ran 152 and 177 commands.
Two runs of Shiori's and of Papra's copy read the same bytes and kept their fingerprints. So every count is exact: a count that rises by one from a reading to the next is
one more file, thread, or page, and nothing else.

What a healthy service's counts look like:

- The counts that hold resources stay in a band. Redis kept 1 process, 5 threads, and 8 open
  files for 177 commands. PostgreSQL's processes went between 9 and 11 with its connections, and
  SilverBullet's threads between 15 and 24.
- Memory fills during a warm-up, and a runtime's heap rises and falls. Papra's anonymous memory
  climbed from 127.6 MiB to 130.9 MiB in its first 18 commands and fell to 116.3 MiB at a garbage
  collection. Then it climbed again, by 456 KiB per command over the second half of a run of 33
  commands. Over 152 commands its second half grew by 28 KiB per command, and Shiori's by 26 KiB,
  as their SQLite page caches followed their data.
- A store's files grow with its data: dufs, Papra and SilverBullet kept about one more file on
  the data disk per command.

The first measurements also showed that the account counted the workload's own processes:
`redis` had 13 to 36 processes, the `timeout`, `busybox` and `redis-cli` processes of the
composer's commands. The next section's decision 3 is the fix.

A reading took 12 to 62 ms of host time on hvx: the runs of 33 to 152 commands took 0.4 to
5 s longer (`secs` of the run). The example `leaks` typed 557 messages for 81 commands, so the
limit of 65,536 messages of one run (`hydo_engine_proto::MAX_SENDS`) allows about 9,000
commands.

## Decisions

### 1. The counts are read at the commands' ends, from guest memory

The runner asks the controller after each step how many commands of the workload have ended
(`Controller::ops_ended`: the composer's drivers and anytime commands, without the drain's
kills). When the count reaches the next multiple of N (`--leaks=N`, 1 by default), the link
reads the services' counts at that stop, before any of the step's commands reaches the guest
(`Link::at_ops`). The reading is the resource account's: the engine reads the guest's RAM
itself (`RESOURCES`, Milestones 511, 534 and 537). No command reaches the guest and the control
transcript does not change. The readings are not among the account's 8 stops.

A command's end is the unit because it is the workload's unit. A test that counts per second of
guest time would mix the work done with the time spent in faults and waits.

### 2. What is counted

For each service: its processes, threads, open file descriptors, sockets, resident memory and
anonymous memory, and the lowest process id among its processes. For each file system of the
data disk: the KiB used and the inodes used.

- Sockets are new: a descriptor whose inode's mode is `S_IFSOCK` (`file->f_inode->i_mode`). A
  leaked connection grows the sockets of both ends.
- Anonymous memory is new: `MM_ANONPAGES` of `mm->rss_stat`. The resident memory also holds the
  shared memory of a database's buffer pool and the pages of mapped files, which fill during a
  warm-up and are no leak.

### 3. Which processes belong to a service

A process belongs to the service whose log is its standard output (Milestone 406). The first
measurements counted the workload's own client processes too: 14 to 36 processes of the Redis
example's `redis` service were `timeout`, `busybox`, and `redis-cli` processes of the composer's
commands. Every process that hydo starts inherits `HYDO_SVC` of the last service started, and a
client's output is the command's log or a pipe. So the attribution walks up: a process whose
output says nothing (a pipe, `/dev/null`) takes the service of its nearest ancestor whose output
does. Output to another file of the run directory, such as `compose/log.<entry>`, marks hydo's
own process. Only when no ancestor tells does `HYDO_SVC` decide, and never for busybox, hydo's
shell and tools. The parent comes from `task_struct.real_parent`. The resource account uses the
same rule, so its counts at the exits and at the verdict lost the workload's processes too.

### 4. The growth test

For each count of each service:

1. Only the readings of the service's last process generation count. A reading where the service
   has no process is left out, and a new lowest process id (a kill and a restart) starts the
   series again.
2. The first half of those readings is the warm-up.
3. The second half is cut into 4 windows of consecutive readings. Each window's lowest value
   leaves out the requests in flight at a reading.
4. The count grows when the lowest value rose from each window to the next, by at least 3 in
   all (1 MiB for memory). The last rise must be at least a quarter of the first.
5. The reading at the verdict confirms it. hydo reads the counts once more at the stop where the
   verdict is given, after the faults healed and the commands ended (`settled`). The count there
   must still be at least the last window's lowest value, for the same processes.

The test needs 16 readings. Exactness makes the thresholds small: a count that repeats bit for
bit has no noise to step over, so one rise in each window is enough evidence. The quarter rule
tells a warm-up from a leak: a pool or a cache fills fast and then slower, and a leak per
command grows at one rate.

Step 5 came from an exploration of the example without a leak. Under `P=store@22~16:27580`, a
pause of the store, the front's threads grew from 1 to 19: each request waited in a thread of
its own. The threads ended when the store answered again. Before step 5 that run failed as
`leak.front.threads`; with it, the growth is reported and the run passes.

Memory also needs even rises: no window's rise may be more than 3 times another's. Memory grows
in steps, when a heap expands or a worker process starts, and a leak per command grows the same
in every window. The rule came from two explorations of the real apps. Kanboard's PHP, started
again after `K=app@3+4`, grew its anonymous memory by 12, 36, and then 7,720 KiB from window to
window, the warm-up of its workers. Papra's heap grew by 680, 6,780, and 172 KiB in a run of 100
commands one at a time, with and without the clock step `T=59:-3600` of its schedule. Before the
rule both runs failed as `leak.<service>.anon_memory`. The planted buffer leak rose by 1,320,
1,320, and 1,452 KiB.

Threads, processes, sockets, and open files fail a run. Anonymous memory fails it only from
64 KiB per command over at least 64 readings. A store's page cache and a runtime's heap grew by
up to 28 KiB per command in the measurements. Papra's heap grew by 456 KiB per command in a run of
33 commands, and a garbage collection then took most of it back. A slower growth of memory is reported.
Disk use and files on disk are reported only. A store's data grows with its writes, and the test
cannot tell data from a file that should have been deleted. Each reported growth says
why it does not fail the run (`reported_only`).

### 5. A leak fails an OK run

At the verdict, when the controller's verdict is OK and a count leaked, the link gives the
verdict `VIOLATION [leak.<service>.<count>] <sentence>` in its place (`Link::amend_verdict`).
The runner records it in the control transcript as a report of `leaks`, so `hydo repro
--transcript` gives it again. A run that failed for another reason keeps its verdict, and its
lines still name the growth.

Because a leak is a verdict, the explorer needs nothing new. It runs the schedule again, groups
the failure by its signature (the verdict with every number as `#`), and shrinks it. A shrink
candidate that leaves out the commands a leak needs gives too few readings and passes, so the
shrink keeps enough commands. `result.json` records `resources.leak_every`, and `hydo repro
<run dir>` reads again with the same step when no `--leaks` is given.

### 6. Faults start the interesting leaks

A leak on the path of every request shows in the first run without a fault. The leaks that last
in production are on the paths that a test without faults never takes: after a reconnect, a
retry, a failed request, or a killed peer. `hydo explore --leaks` draws faults as usual, and each
run is tested. The example `hydo/onboard/examples/leaks` plants such a leak.

## The proof

The example `hydo/onboard/examples/leaks` is a front that answers HTTP and keeps one connection
to a store. The build parameter `leak` plants one leak in the front. Its `RESULTS.md` has every
run:

| leak | without a fault | with `--leaks` under faults (`hydo explore --leaks`) |
|---|---|---|
| none | OK, 81 readings, the same fingerprint `3ae18f5c2dc35eef` with and without `--leaks` | seeds 1-20: no failure; two growths during a pause, back down at the verdict, reported |
| one open file per request | `VIOLATION [leak.front.open_files]`, 1.00 file per command | seeds 1-4: 3 failures, shrunk to a composition without a fault |
| 128 KiB per request | `VIOLATION [leak.front.anon_memory]`, 132 KiB per command | seeds 1-4: 2 failures, shrunk to a composition without a fault |
| a connection per request after a reconnect | OK | seeds 1-20: 3 failures, `leak.front.sockets`; the shrink kept the kill of the store |

The reconnect leak is the one a test without faults never sees. Its minimal schedule is
`disk=none dseed=0 | run K=store@8+1 W=3e71cf9e,p1,q2,r200,n27,oanytime_get`: one kill of the
store and 27 commands. Every failure ran again with the same fingerprint.

`hydo explore --leaks --seeds 1-10` on copies with 100 rounds of `redis-composed`, Shiori,
dufs, SilverBullet, Papra, and Kanboard with PostgreSQL drew kills, pauses, network faults,
clock steps, power cuts, and disk faults. No app grew a thread, a process, a socket, or an open
file per command. Their failures were of other kinds, each with a disk fault. The reported
growths were the SQLite page caches of Shiori and Papra, and the files that the apps store. The
two memory steps of decision 4 came from these explorations. `docs/HISTORY.md` has the table.

## Left for later

- Every run of the proof ran on hvx. The KVM and Mac engines read the same account
  (`RESOURCES`), but no run on them used `--leaks`.
- The readings come at the ends of the composer's commands, so a manifest's `workload.run` gets
  none.
- The test judges the second half of the readings. A leak that starts late in a run rises in too
  few windows to fail it.
- The memory limit of 64 KiB per command over 64 readings comes from six examples.
- A file system's growth, and rows of a table that should be cleaned up, are not judged.
- One run holds at most 65,536 messages, about 9,000 commands.

Open item 325 has the details.
