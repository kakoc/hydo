# Why a run failed, and looking inside a run without changing it

Use this page when a run did not pass and you do not know why. Use it also when you need the
state behind a verdict to explain it: rows in a database, a file, a log. Do not change the image to find out:
an image with a debug command has other timing, and the failure can disappear. hydo replays a
recorded run exactly, so it can bring the run back to any of its stops and look there; the
recorded run is never changed.

Every `hydo inspect` call prints one JSON document. `--text` prints a view for people of a
diagnosis, the stacks, the values, a file and a command's output, and the same JSON indented for
the other calls. A call that fails prints `"type": "inspect-error"` with `message` and `try`
(commands that would work) and exits with status 2.

## The account of a failure

For a failed run, `hydo run` and `hydo report <run dir>` first print the account of the failure:
six short parts in plain words, made from the run's own files. `hydo report` of an exploration
prints one account for each problem, and `hydo explore` ends with the account of its first
problem. The web page of `hydo report --html` shows the same parts at its top.

| Part | What it says | Where hydo reads it |
|---|---|---|
| What your app promised | the failing check, in its `msg:` or `# hydo-msg:` words | `hydo.yaml`, `checks/` |
| What hydo did | each fault, with the last request your app confirmed before it and how long after | the history records (`HYDO-HIST`) and the faults of the run's console |
| What happened instead | what the check found, the ids it names, and when your app had confirmed them | the verdict, the claims, the check's output, the read-back |
| The likely cause | what the fault and the broken promise point to, and the error lines and code places of the logs | the error scan (`errors:`), `logs/`, the diagnosis |
| See it again | the `hydo run` command, and `hydo inspect start` for the moment it failed | the schedule |
| How sure | how often hydo ran the schedule, and whether every run was the same | `hydo repro` runs in the run directory, an exploration's shrink and replays |

The likely cause is a rule over these facts, not a guess. Examples are a crash that lost what was
confirmed before it, and a power cut that lost what was not synced. Others are a pause during
which the app answered, and a race: a rule that broke with no fault while requests ran at once. Read the cause lines of
the logs and the code places to confirm it. The technical lines, `hydo: diagnosis:` and `hydo:
likely:`, follow under `Details:`.

## Contrast runs

`hydo run --contrast "<schedule>"` runs a failing schedule, then up to three contrast runs. A
contrast run is the same schedule with one change, picked by the type of failure:

| The failure | The contrasts |
|---|---|
| a power cut | a kill of every service at the same step; the cut two steps earlier and later |
| a kill | a graceful stop (SIGTERM) at the same step; the kill two steps earlier and later |
| a pause | a kill in place of the pause; a pause of one step; the pause two steps later |
| a race | the same commands one at a time; the schedule without its network fault |
| a clock step | a tenth of the step and one second; the same step the other way |
| a network fault | the fault on each direction alone; the fault for one step |

The contrasts run side by side when the machine has room, and none starts after 1800 s
(`--contrast-budget SECS`). The account says what they show in its likely cause. An
example is "A kill of every service at the same step loses nothing, so the data was in memory."
It lists each contrast with its outcome and its `hydo
run` command. `hydo explore --contrast` does the same for each problem after the exploration.
Each contrast is a run directory under `contrast/` in the run's directory: `hydo repro` of it
runs it again and compares its fingerprint. hydo has no contrast for a failing disk.

## 1. Read the diagnosis first (free)

`hydo run` writes `diagnosis` into the run directory's `result.json` when a run fails, and prints
it as `hydo: diagnosis: ...`. For an ERROR, and for a violation that names a service
(`service cannot recover ... (<svc>)`), it has already replayed the run once. At the stop where
the verdict was given, it read the evidence (`evidence`):

- every service's log (its output, and the files its `logs:` names), and the setup and
  provisioning logs;
- the output of the workload: of a plain `workload.run`, or of up to 4 composed commands that
  ended with an exit status other than 0;
- the readiness check, run once;
- the kernel's memory and crash messages, `free`, and `ps`.

The replay also writes the end of each service's log (its last 64 KiB, without terminal color
codes) into the run directory as `logs/<service>.log`. The workload's output goes to
`logs/workload.log`, and a composed command's to `logs/command.<id>.log`. When a service exited,
the `hydo: diagnosis:` line quotes the last lines of its log whole and names that file. Read the
file with any tool; it needs no inspection session. `hydo run --no-diagnose` skips that replay.

A failed run keeps the agent's events in `agent-events.jsonl`. From the fingerprint epoch 8 it
also keeps the services' logs in `logs/`. When they explain the failure, the run is not replayed:
a service exited, or a check failed. Its `evidence_status` is then `kept`, and `evidence` holds the
kept logs. Some failures need what only the guest has: a readiness check that did not pass, a
failed setup or provisioning command, or a timeout. Then the replay runs, and `evidence_note` says
why.
`hydo inspect diagnose <run dir> --evidence` always replays.

Every run, a passing one too, keeps the output of each composed command in
`commands/<entry>-<command>.log`. The entry is the `i=` of the command's `HYDO-CMD start` line in
`one.log`. Each file holds the last 16 KiB of the output. hydo reads the output during the run
anyway, so these files need no replay and change no fingerprint. An exploration keeps them in
`consoles/<run>.commands/`.

The same folder keeps the other outputs that hydo reads. An `eventually_` or
`finally_` command's output is in `end-<n>-<command>.log`, and a check's last output in
`check-<check>.log`. A `first_` command's output is in `first-<n>-<command>.log` only when the
command fails, and its last lines are in the run's log. hydo does not read the output of a
`first_` command that succeeds, or of a check's `final:` read-back, because the extra reads would
change every fingerprint. To see such output, write it to a file in the command, and print the
file from an `eventually_` command.

A composed command's output stays in the guest. A run without a replay still shows why a
command failed. The first time in a boot that a command ends with an exit status other than 0
and 100, the run's console log (`one.log`) gets one `HYDO-CMD-OUT` line. The line has the
command's last 20 lines of output, at most 2,000 bytes.
A command that reports a violation (exit 100) gets a `HYDO-CHECK-OUT` line, and `result.json`
keeps those lines with the finding, as it does for a failing check.

Every run also keeps each service's resources (`resources` in `result.json`). At each service's
exit and at the verdict, hydo reads each service's threads, resident memory, and open files from
the guest's memory. It also reads the use of the data disk and of each own file system.
It runs nothing in the guest, so the run does not change. `hydo run` prints them as `hydo:
resources at the verdict`. A full file system is a warning, and the diagnosis names it and a
service with far more threads than the others of its program. The reading needs the guest
kernel's `System.map` beside the kernel, as section 5 says. `HYDO_RESOURCES=0` turns it off.

A session of `hydo inspect start` keeps the guest's memory (`guest.ram_mib`) until
`hydo inspect stop <id>`, or until it is idle for 5 minutes. `hydo inspect list` shows the
sessions. When `hydo run` refuses for lack of memory, it names the sessions that are running.

```sh
hydo inspect diagnose <run dir>              # the host-side part only, instantly
hydo inspect diagnose <run dir> --evidence   # plus the evidence (one replay of the run)
hydo inspect diagnose <explore dir> [--problem N] [--run]   # problem N of `hydo report`
```

Each prints the diagnosis as one JSON document. With `--text` it prints lines for people: the
verdict, why it failed, how each process ended, the likely causes, the evidence, and the next
commands.

An exploration keeps no run directory of its own. `hydo report <explore dir>` and `report.md`
print, for each problem, the command that makes one:
`hydo run [--backend kvm|hvx] --image <image> "<schedule>" --out <explore dir>/runs/seed-<n>`,
with the minimal schedule when hydo shrank it. `hydo inspect diagnose <explore dir> --problem N`
(default 1) reads, in this order:

1. that run directory, when the command made it;
2. the replay that `hydo explore` made of a run that stopped with an error (`replays/<tag>/`);
3. the exploration's own control transcripts of the run (`consoles/<tag>.control.jsonl`), the
   host-side part only.

When none is there, it prints the command, and `--run` runs it once and reads the result. The
other `hydo inspect` commands and `--evidence` take the run directory.

What to read in it:

- `summary`.
- `failure`: one of `service-exited`, `service-not-ready`, `service-setup`, `provision`,
  `restart`, `mount`, `timeout`, `vm`, `control`, `violation`, `other`.
- `process`: the process whose end caused it, with `status`, `signal_name`, and
  `signal_by_hydo: false` for a signal that hydo did not send.
- `probe`: a readiness check, with `why` (`deadline` or `died`), `tries`, and `last_status`.
- `likely`: conclusions with their reason.
- `kernel`.
- `evidence`: each item with `what`, `source`, `text`, and `truncated`.
- `next`: commands to look further.

Typical causes and what they look like:

- a service exits with status 1 at once: its log (evidence `the log of <svc>`) ends with the
  program's own error, such as a bad option, a missing directory, or a read-only path. The image
  root is read-only, so give the program a tmpfs or a directory on the data disk;
- `service-not-ready` with `why: deadline`: the readiness check runs but fails; the evidence runs
  it once and shows what it prints (`Connection refused` on another port, a missing client);
- `signal_name: KILL` with `signal_by_hydo: false`: the out-of-memory killer; `kernel` names the
  process (`Out of memory: Killed process ...`): raise `guest.ram_mib` or make the service smaller;
- status 127: a program is not in the image or not on PATH.
- `VIOLATION service cannot recover (committed data unrecoverable) (<svc>)` after a power cut:
  the service did not start in the recovery boot. The diagnosis gives its exit and its last log
  lines. The cause can be a real finding (the program refuses its own files after the power
  cut) or a setup problem. The verdict alone does not say that data was lost.
- a violation of a check while a service was down (`failure: service-exited` or
  `service-not-ready` with a check's verdict): the check read a service that did not answer.
  Start the check with a test that the store answers, and `exit 2` when it does not.

## 2. Find the moment (free)

```sh
hydo inspect events <run dir> --kind exit,probe,fault,verdict
hydo inspect events <run dir> --grep redis --from run:1 --to run:900 --limit 50
```

Each event has a `point` (`boot:172`, `run:812`): the form `--at` takes. Kinds: `command` (a
command hydo typed), `exit` (a process hydo started ended), `probe` (a readiness check ended),
`done`, `refused`, `fault` (a kill, pause, network fault, power cut), `note`, `report`, `assertion`,
`guest` (a line the guest printed), `kernel`, `snapshot`, `engine`, `end`, `verdict`. A stop is the
state *before* the commands hydo typed at it, so to see the state just after a kill, take the next
stop. `conversations` says, per conversation (`boot`, `run`, `recovery`), which stops can be kept
as a snapshot.

When the program has `// hydo: record` lines, the kind `value` lists each recorded call with its
values. `hydo inspect values <run dir> --changes --text` shows them per key, with each change
marked (`hydo guide values`).

## 3. Hold the stop and look (one replay, then cheap calls)

```sh
hydo inspect start <run dir> --at run:812       # -> {"id":"i-3f2a9c1e","session":{...}}
hydo inspect logs    i-3f2a9c1e redis --lines 80
hydo inspect exec    i-3f2a9c1e -- redis-cli GET k:11
hydo inspect exec    i-3f2a9c1e --service db --sh 'psql -U app -c "select * from orders"'
hydo inspect read    i-3f2a9c1e /data/redis/appendonly.aof --tail 2000
hydo inspect ls      i-3f2a9c1e /data
hydo inspect ps      i-3f2a9c1e
hydo inspect sockets i-3f2a9c1e --service db
hydo inspect advance i-3f2a9c1e --ms 2000        # let the system run 2 s further, then look again
hydo inspect stop    i-3f2a9c1e
```

`logs` shows the service's output and then the last lines of every file its `logs:` key names
(`hydo guide services`). Without the key, a database's own log under its data directory is read
with `read` or `exec`.
An output longer than `--max-bytes` keeps its end, where the newest lines are, and a note says
how many bytes were left out. A run that failed keeps the end of each service's
log in `logs/` of its directory without a replay, from the fingerprint epoch 8 or with
`guest.violation_logs: true` (`hydo guide manifest`).

`start` costs one replay up to the stop (about as long as the run took to get there). Each later
call costs a restore and a few engine stops (`cost` in every answer). In a `snapshot` session
every call starts from the stop's state, so a command that writes leaves nothing for the next
call. `advance` is the one call that moves the session's state forward.

Some stops cannot be kept as a snapshot: stops after the workload's end, stops in a recovery
boot, and stops under timing tokens (`tj`, `xt`, `pp`, `q`, `cf`, `pct`). Such a session is
`live`, and calls run one after another on one branch. `--freeze`
stops every process at the stop first (for reading files and processes exactly; a stopped server
does not answer queries). A session ends after 5 minutes without a call (`--idle SECS`).
`hydo inspect list` shows your sessions.

A session holds a whole guest's memory (`guest.ram_mib`) until it ends. While sessions run,
`hydo run` and `hydo explore` can refuse for memory, and the refusal names each session with its
memory and its age. `hydo inspect stop --all` stops every session of yours and says how many it
stopped. The answer of `start` has the session's id at the top, `.id`, and in `.session.id`.

Instead of a session id, every call takes a run directory and `--at`: then it replays, does the one
thing and ends (each such call costs a replay):

```sh
hydo inspect logs <run dir> redis --at end
```

The second such call on one run directory within 10 minutes prints a hint to start a session
instead: five reads of five logs are then one replay, not five.

Limits:

- Output is cut at `--max-bytes` (default 16 KiB; `truncated: true`).
- A command runs for at most `--timeout` ms of guest time (default 10,000).
- `--service` runs in the service's own network namespace (`network: bridge`).
- `--service` of a service from a Docker/OCI image also runs inside the service's own root,
  through `hydo-oci <svc>`, where its files are. `--sh` runs the line with the image's `/bin/sh`.
  `--guest-root` runs in the guest's root instead, with the guest's tools.

## 4. Try several things from one state (branches)

In a `snapshot` session, `exec --branch NAME` runs the command on a branch of the stop and keeps
the state after it as `NAME`; the next call with `--branch NAME` starts there. `--from OTHER` makes
a new branch from another branch instead of the stop. Every answer has `state_fp`, the guest's
whole state after the call: two branches with the same `state_fp` are in the same state.

```sh
hydo inspect exec <session> --branch fix --sh 'cd /data/ws && sed -i s/a/b/ app.py'
hydo inspect exec <session> --branch fix --sh 'cd /data/ws && python -m pytest -q'
hydo inspect exec <session> --branch other --sh 'cd /data/ws && python -m pytest -q'
```

A session holds at most 61 branches on the KVM and Mac engines (5 on hvx), and a branch cannot be
dropped yet.

## 5. Which lock a hung service waits on (every thread's stack)

Use this when a service stopped and its log just stops: no error, no exit. hydo reads every
guest thread's stack at the stop from the guest's memory and its registers. It does not run
anything in the guest and does not change the run. It works on hvx, on KVM, and on the Mac
engine.

```sh
hydo inspect start <run dir> --at end
hydo inspect stacks <session> --text               # every thread, the locks, the cycles of waits
hydo inspect stacks <session> --pid 312 --text     # one process
hydo inspect stacks <run dir> --at run:400 --text  # one call at another stop (a replay)
hydo inspect stacks <session> --follow --steps 4 --ms 500 --text   # stacks, then advance, 4 times
```

What the answer has (`stacks` in the JSON):

- `threads`: each thread's pid, tid, name, service and state (`sleeping`, `stopped` or
  `frozen`, for example), and the system call it is in with its first arguments. Then its kernel stack (for
  example `futex_wait` or `do_epoll_wait`) and its user stack, each frame with its function,
  file and line;
- `goroutines`: for a Go program, each goroutine's status, its wait reason as the Go runtime
  says it (`sync.Mutex.Lock`, `chan receive`), and its frames;
- `locks`: each address a thread or a goroutine waits on, named by the program's globals
  (`main.accountsMu`), with its waiters and its likely holders, and why hydo thinks so;
- `cycles`: waits that close a cycle, which is a deadlock.

A likely holder is a thread or goroutine with a frame whose function refers to the lock's
variable and has not returned, or whose stack keeps the lock's address. A lock records no owner,
so read it as a strong hint, not a fact.

hydo names the frames from the programs in the image's root tree, which `hydo build` keeps beside
the image. For a copy elsewhere, give `--program /guest/path=./host/file`. A Go program needs its
DWARF for the goroutines (do not build it with `-ldflags=-w`); a Rust program needs line tables
for file and line (`debug = "line-tables-only"`). The guest kernel's symbols are the file
`<kernel>.System.map` beside the guest kernel; `--kernel-map FILE` names another. The release
ships that file beside its guest kernels. Without it, `hydo inspect stacks` stops and names the
file it looked for.

The KVM engine's guest kernels keep no type information of their own. So on KVM the reading also
needs the kernel's structure layouts: the file `<kernel>.btf` beside the guest kernel, or the file
that `--kernel-btf FILE` names. The Mac engine's guest kernels need the same two files. The
release ships both files beside the kernels of the images that hydo 0.8.0 and later build. The
KVM and Mac kernels of older images, and of images whose manifest says `guest.proc_io: false`,
have no such files. Their runs show no stacks and no resource account. Build such an image again
with this hydo, without `guest.proc_io: false`, to get them.

In a checkout, `SYMBOLS=1 PROCIO=1 sh hv/kvm/linux/build-kernel.sh` makes both files of
`bzImage-kvm-io` with Nix. Add `SMP=1` for `--vcpus 2` and more, and `CONTAINERS=1` for
`guest.kernel: containers`. For the Mac kernels, on an x86_64 Linux machine,
`SYMBOLS=1 PROCIO=1 NETNS=0 sh hv/hvm/explore/build-guest-cg.sh` makes them for
`Image-explore-io`; `NETNS=1` gives `Image-explore-netns-io`, and
`build-guest-containers.sh` with `SYMBOLS=1 PROCIO=1` gives `Image-explore-containers-io`. Put
them in `hv/hvm/explore/out/` beside the kernel. A file of another kernel is refused with a
message that says so.

To check that reading changes nothing, replay the run with a read at one stop in every 25 and
compare its fingerprint with the recorded one:

```sh
hydo inspect stacks <run dir> --check-run --every 25
```

The example `hydo/onboard/examples/deadlock` has a Go service and a Rust service that hang after a
pause, and its RESULTS.md shows the answer.

### A run that the engine ended

Sometimes the engine ends a run itself, before the host controller gives a verdict:

- a SPIN: the guest runs without VM exits, or its clock stands still;
- the exit budget: `ERROR boot: exit budget exhausted`, for example;
- hvx's time limit of a phase: `TIMEOUT boot`, for example.

Such a run has no stop where a session can start. So at the stop where the engine ended the run,
`hydo run` reads every thread's stack from the guest's memory. It keeps the answer as
`stacks-at-end.json` in the run directory. Read it with the same command:

```sh
hydo inspect stacks <run dir> --text
```

The answer starts with what each vCPU ran and which threads waited for a vCPU. Here hvx's limit
ended a boot of the stack example (`hydo/onboard/examples/stack`) while mysqld created its
tables:

```text
25 threads, 0 goroutines, 21 locks waited on (hvx x86_64 guest, Linux 6.6.35)
vCPU 0: pid 90 tid 111 (mysqld) in user mode at set_timespec_nsec
```

A thread that waits for a vCPU shows `running, waiting for a vCPU`. The first `likely` line of the
run's diagnosis names each vCPU's thread too. The reading keeps the user threads, and `--pid` and
`--frames` apply to it. `--program`, `--kernel-map` and `--kernel-btf` do not apply, because no
replay reaches that stop.

## 6. Why a failing run differs from a passing one

A schedule fails, and the same schedule without one of its faults passes. Both runs are the same
run up to some moment, because hydo replays them exactly. `hydo explain --why` finds that moment
and says what the system did differently there:

```sh
hydo explain --why <run dir> --with "<the schedule without the fault>"
hydo explain --why <run dir> --with <a passing run's directory>
hydo explain --why hydo-out/<image> "<schedule>"
```

Without `--with`, it runs the schedule once without each of its faults and takes the passing run
that stays the same for longest. `why.txt` in the output folder has the report, in five parts:

1. Where the two schedules' difference first acts. This is often the fault itself.
2. The first thing the system did differently. hydo's own commands and faults are left out, and
   so are the answers to commands that only one run sent. A second line leaves the numbers out,
   so that a thing done only at another time does not count.
3. Up to which stop the two runs are the same run.
4. Where each service's log first differs in words, with the times left out. Then up to six
   lines of each log that the other run's log never has. When a log has more, the first three
   come first, then the lines that name what the other run's own lines name, such as a node or a
   stream. `--lines N` shows up to N lines.
5. Every thread's stack at the stop of part 2, in both runs: the threads that the other run does
   not have there. A run with `// hydo: record` lines also gets the first values that differ.

Each run that has no logs kept is replayed once to its end, and each run once more to the stop of
part 2. The recorded runs do not change. The stacks need the kernel's files of section 5.

## A worked example

An image whose provisioning fills memory ends with `ERROR provision failed`:

```
$ hydo run hydo-out/explore-ob-redis-oom-disk.img "disk=none | run"
RESULT one fp=5bb29ba3997bd7bf ... verdict=HYDO-ORACLE: ERROR provision failed
hydo: diagnosis: the provisioning command failed (killed by SIGKILL, status 137)
hydo: likely: the kernel's out-of-memory killer: [   13.760807] Out of memory: Killed process 88 (busybox) total-vm:394628kB, anon-rss:198316kB, ...
```

`result.json`'s `diagnosis.process` says `"handle": "provision", "signal_name": "KILL",
"signal_by_hydo": false`; `evidence` holds the provisioning's log and `free -m` at that stop. The
fix is in `hydo.yaml` (`guest.ram_mib`, or a provisioning step that does not hold everything in
memory); no image change was needed to find it.

A violation (a check failed, no process failed) is explained by the state behind it. Find the
fault with `hydo inspect events <run dir> --kind fault,verdict`, and `start` at the stop after it.
Then read what the check reads: the database rows, the acknowledged ids in `/tmp/hydo/acked`, and
the service's log.

## Share a failure as one page

`hydo report --html` writes what the run directory knows as one web page. The page is for a
developer who knows their own system and not hydo. The page holds its own style and its one
small script and loads nothing from the network. It opens from disk, and you can attach it to
an issue or keep it as a CI artifact.

```sh
hydo report --html <run dir>                          # <run dir>/report.html
hydo report --html <run dir> --against <passing run dir>
hydo report --html hydo-out/explore -o failures.html  # an exploration
hydo report --html <hydo ci run output dir>           # a CI run, each finding against its base
```

For one run, the page shows these parts, in this order. Every line is a fact of the run:

1. A short title that says what broke, with the fault, for example "Redis lost data it had
   confirmed, after a power cut, with Redis appendfsync set to `everysec`". A lead paragraph says
   what the workload had confirmed, the faults, and what the check found. The line under it
   quotes the check once.
2. "When it happens": each part of the schedule as a numbered sentence, with the names and
   values of the project's settings from `knobs:`. A step has the schedule's own number, which
   starts at 0, as on the engine's lines and in a walk's `repro.spec.ts`. `C=12` is a power cut
   after 12 steps, before step 12. `H=api.get_order@3-4` acts during step 3.
3. "Is this a bug?": a label, why, and what to do. The label comes from the failure's class:
   - "Expected under a failing disk" when hydo made the disk fail. It gave errors, threw away
     writes it had confirmed, tore or misplaced writes, or had bad sectors, or a file was
     damaged. Most systems stop or lose data then.
   - "Expected for this setting" for a setting that trades safety for speed.
   - "Worth a look" for a failed test program, a new error line, and a check you wrote, under
     kills, pauses, network faults, clock jumps and power cuts on a working disk. For a check you
     wrote, the page does not guess whether it must hold.
4. "What hydo saw": what the system confirmed (named as the check's output names the items,
   such as `k:0 … k:11`), the faults as they happened, the restart, and what the check found.
5. "See it again": the `hydo run` command for the project's folder, the words of its schedule
   that change the run, and the `hydo inspect start` command.

With a passing run (`--against`, or a `hydo diff` or `hydo explain` directory with `--diff`),
"Is this a bug?" also says how that run differed and that it passed.

`hydo report <run dir>` prints these parts in the terminal, and `hydo report --details <run dir>`
prints the technical report: the verdict, the fingerprints, each finding, and the property table.

For an exploration, the page groups the failures into problems, the ones worth a look first. A
service that did not start again is one problem, whatever words its verdicts use. Each problem
shows how many runs show it, the label, and "When it happens" as numbered steps of its minimal
schedule. A problem hydo did not shrink shows the failing run with the fewest faults. For runs
that stopped with an error, it shows how the failing service ended and the last lines of its
log, from the replay `hydo explore` made (`hydo guide faults`, `--no-diagnose`). Then come
whether it is a bug, the command, a `hydo ci accept` command for each of its findings, and a link
to its runs in the details. A section "What held" says how many runs passed. A section "Next"
gives the command for more runs. For a CI run, each problem also says whether it is new in the
change, already on the base commit, or fixed.

The folded section "Details for a bug report" at the bottom keeps the rest. A link in a
problem opens it at that problem's runs:

- the verdict, the schedule, the finding class, and the fingerprint;
- the engine, the host's CPU, and the hydo version with its fingerprint epoch;
- the image and the run's folder, and the `hydo repro` command;
- the failing run's timeline: the events of `hydo inspect events`, the faults, the service
  starts and ends, the checks, and the forced thread switches when the run recorded them. hydo's
  own setup (the declared assertions, the network fault's modules and `tc` calls) is shown with
  "Show every event";
- where the failing run first differs from a passing run, as `hydo diff` finds it. For an
  exploration, the page compares each minimal schedule with the passing schedules the shrinker
  ran next to it;
- the properties that held, failed, or were never reached, the faults the runs never had, and
  the versions of `hydo versions`.

A timeline keeps at most 400 events, the main ones first, and a log at most 4,000 bytes. The page
says what it left out and which command shows all of it.
