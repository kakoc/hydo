# Leaks per request: `hydo run --leaks` and `hydo explore --leaks`

This page shows how to find a leak with hydo: a count that grows with every request and is
never given back. Examples are open files, sockets, threads, processes, and memory. Read it when
your system runs for days and you want to know that it does not run out of a resource.

## What the leak finder does

On a real server a leak shows after hours, and it is hard to see. A few pages or one file per
request vanish among the requests in flight, the caches, and the garbage collector. In a hydo
run every count is exact and the run repeats bit for bit, so a growth of one file per request is
a clean signal.

With `--leaks`, hydo reads each service's counts from the guest's memory after every command of
the workload. It reads them as the kernel keeps them, and it sends nothing to the guest. So a run
without a leak keeps its fingerprint, its control transcript, and its verdict.

At the verdict hydo tests each count. The first half of the readings is the warm-up, where pools
and caches fill. The second half is cut into 4 windows. A count leaks when its lowest value in a
window rose from each window to the next and the growth does not slow down. It must also still
be there at a last reading after the faults healed and the commands ended. Then an OK run
becomes a violation:

```text
HYDO-ORACLE: VIOLATION [leak.front.open_files] front's open files grew from 48 to 88 files while 40 commands ended after the warm-up (1.00 files per command; the lowest value rose in each of the 4 windows), from run:11134 to run:14179
```

## Run it

1. Write the workload with the test composer: each command does one or a few requests
   (`hydo guide composer`). The leak finder counts the composer's commands; a manifest's
   `workload.run` gives it nothing to count.
2. Give the run enough commands. The test needs at least 16 readings. A leak that grows slowly,
   such as memory, needs more: raise `workload.steps` to 100 or more for a soak run.
3. Run one schedule, or explore:

```sh
hydo run "disk=none | run" --leaks
hydo explore --seeds 1-20 --leaks
```

`--leaks=N` reads after every N commands, for a run of many commands. `HYDO_LEAKS=N` does the same.
`hydo repro <run dir>` reads again when the run was recorded with the leak finder.

## What is counted

| count | what it is | fails the run |
|---|---|---|
| threads | the threads of the service's processes | yes |
| processes | the service's processes | yes |
| sockets | the open file descriptors that are sockets | yes |
| open files | every open file descriptor | yes, unless the sockets grew too |
| anonymous memory | resident memory without shared memory and mapped files | from 64 KiB per command over at least 64 readings, with even rises from window to window; a slower or stepwise growth is reported |
| disk use, files on disk | the data disk's and each own file system's use and inodes | no: a store's data grows with its writes |

A process belongs to the service whose log it writes, or to the service of its nearest ancestor
that writes one. The workload's own commands and hydo's tools are not counted.

A service that started again (a kill, a restart) starts its counts again: only the readings of
its last process are tested. A count that grew while requests waited, such as one thread per
request during a pause of a store, is back down at the last reading. hydo reports it, and the run
passes.

## Leaks that a fault starts

Many leaks start on an error path: after a reconnect, a retry, a failed request, or a killed
peer. Explore with faults to find them. The example `hydo/onboard/examples/leaks` plants one that
starts only after the front's connection to its store breaks:

```sh
hydo explore --leaks --seeds 1-20
```

A run without a fault passes. A run with a kill of the store fails with
`VIOLATION [leak.front.sockets]`, and the shrink keeps the kill.

## Read the result

`hydo run` prints a line for each count that grew:

```text
hydo: leaks: 81 readings, one after every 1 command of the workload
hydo: leaks: front's sockets grew from 53 to 133 sockets while 40 commands ended after the warm-up (2.00 sockets per command; ...)
```

`result.json` keeps every reading (`resources.samples`) and each growth (`resources.leaks`).
To see what holds the files, open the run at the last reading: `hydo inspect start <run dir>
--at <point>`.

## Limits

- The test judges the second half of the readings. A leak that starts late in the run, such as
  after a fault in the last rounds, can stay below the test.
- A cache that grows for the whole run looks like a leak. Run more commands to see it stop.
- The counts are each service's, not each code path's. The line names the service and the count;
  the stacks at the reading name the code.
