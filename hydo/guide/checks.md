# Checks in hydo/checks/

The full reference is in `hydo guide manifest`, in the sections `Invariants`, `Liveness`,
`History checks`, `Reading the stores`, and `Side-effect checks`. Shell templates for common properties:
`hydo guide invariant-patterns`.

## Check files

| filename | when it runs | header keys |
|---|---|---|
| `final_<name>` | once at the end of the run (after the heal, the retries and the `eventually_` commands); after a power cut, in the recovery boot | none |
| `always_<name>` | also every `every` seconds of guest time while the workload runs | `# hydo: every=1` |
| `eventually_<name>` | polled after the anchor until it holds or the deadline passes: bounded liveness | `# hydo: within=20 after=heal poll=1` (`after=start` counts from the start of the workload, `after=commands` from the end of the `eventually_` commands) |
| `linearizable_<name>` | the file is the final read-back; the host checks the recorded history | `# hydo: history=kv model=register` (or `model=cas`, `initial=any`) |
| `list_append_<name>` | the same, for list appends | `# hydo: history=log consistency=strict-serializable` |

Every check file can carry `# hydo-msg: <one line>`, the property's description in reports.

Exit status of a `final_`, `always_` or `eventually_` check: `0` = holds, `1` = violated, `2` =
cannot be evaluated now (the store is down, a read timed out). A check that times out counts as
2; its time limit is `test.command_timeout` (default 60 s; after a power cut a clustered store
may need longer to elect its leaders). The explorer groups failures by the last line with its
numbers blanked. So print lists of ids on an earlier line, and keep the last line to counts, for
example `lost 3 of 20 acknowledged messages`. A list of ids in it makes every count its own
finding.
The last output line is the explanation; it becomes the details of the property's
`HYDO-ASSERT` record and, for the first violation, of the verdict line
`HYDO-ORACLE: VIOLATION [<id>] <details>`. When the check fails, the lines before it are kept
too. Up to the last 20 lines (2,000 bytes) go into `result.json` as the finding's
`details.output`, and `hydo report --details` prints them under the finding. So a check that lists what
differs needs no copy of its output on `/dev/console`. Start every check by testing that the store answers,
and `exit 2` if not, so a killed service is not reported as a violation. An `eventually_` check
returns 0 when satisfied and anything else for "not yet"; a missed deadline is a violation.
To choose `within=`, look at two outputs. `hydo run` prints how many seconds of guest time each
`eventually_` check needed. An exploration's `report.md` (section `Liveness`) gives, per check,
the slowest run that held in time, the deadline, and the slowest run that held only after it,
with the deadline that run needed.

An `eventually_` check and an `eventually_` command differ in who retries. hydo polls an
`eventually_` check: it runs the check every `poll=` seconds until it holds or `within=`
passes, so the check asks once and exits. An `eventually_` command in `hydo/workload/` runs
once, and one failure is a violation. So the command must retry by itself until its own
deadline (`hydo guide composer`).

An `eventually_` check that waits for something an `eventually_` command makes happen takes
`after=commands`. The `eventually_` commands then run first, and the check's deadline counts from
their end. With the default `after=heal` the check is polled from the end of the faults, before
the commands run. So a command that steps the clock to a billing time cannot help a check that
waits for the invoice.

Use `always_` for properties that can break and heal during the run (stale reads, a negative
balance seen for a moment). An `always_` check runs only while the workload lasts, so keep the
period short (1 or 2 s) or rely on `final_` checks.

## The exit budget

The Mac and KVM engines count the guest's VM exits. Each phase of a run (the boot, the
workload, the checks, a recovery boot) may take at most 50,000,000 of them. A phase that uses
them up ends the run with `ERROR <phase>: exit budget exhausted`. A guest makes exits when it
starts processes, sends packets, reads the disk and sets timers, so the work of a check counts
too. For example, a check that starts one client per stuck query at every try can use up the
budget before its deadline.

The verdict names what ran when the budget ran out, for example the check `<id>` or the
workload's steps 0 to 29. When an `eventually_` check failed every try until
then, the run gets that check's violation instead, with its last output:
`VIOLATION [<id>] not satisfied ... the engine's exit budget for the phase ran out after <n>
failed tries`. To stay inside the budget, let an `eventually_` check do little per try. Stop
at the first operation that is still open, and print the count of the rest, instead of asking
about every operation.

### What the run says when the budget runs out

The engine counts the last tenth of each phase's budget, at most 1,000,000 exits. When the
budget runs out, it writes what the guest did in them to its log, `engine.log` in the run
directory, and to `budget-at-end.json`. The verdict's words after `exit budget exhausted` say
which of two cases the run is in:

- `(the guest was busy)`: the guest took its timer interrupts, so its programs worked. The phase
  needs more exits than the budget, or a program loops.
- `(no timer interrupt reached the guest: likely a hydo bug)`: the guest's clock moved 100 ms
  or more, and the guest took fewer than one timer interrupt per 100 ms of it. Also, the timer's
  interrupt was due at half of the exits or more, or the guest never waited idle. A window of
  1,000,000 exits or more without a timer interrupt is this case too. The interrupt must then
  be due at half of the exits, however little the clock moved. A guest kernel gets its tick every
  4 ms while it runs a task, so this is a loop of the engine or of a device. A larger budget
  does not help. The explorer does not shrink such a run.

The verdict also names the services whose readiness check had not passed yet:

```text
ERROR boot: exit budget exhausted (the guest was busy) while the service `mysql` was not ready yet
```

The diagnosis of `hydo run` and `hydo inspect diagnose` then gives two lines. The first says
what the case means and what to do. The second gives the numbers of the last exits:

- how far the guest's clock moved, and the timer interrupts the guest took;
- the kinds of exit with their counts;
- the five addresses with the most exits. An address in the kernel carries its function's
  name, such as `arch_counter_get_cntpct+0x4`.

The run has no ending where a replay could read the guest. Its other files come from the
guest's memory where the engine ended the run:

- `hydo inspect stacks <run dir> --text` gives every thread's stack and what each vCPU ran.
- `hydo inspect logs <run dir> <service>` gives the end of a service's log.

### When a larger budget makes sense

Raise the budget only for a busy guest. Each phase gets the same budget:

| Engine | Setting | Default |
|---|---|---|
| Mac | `HVM_RUN_EXITS` | 50,000,000 |
| KVM | `HYDO_KVM_RUN_EXITS` | 50,000,000 |

Try twice the default first, for example `HVM_RUN_EXITS=100000000 hydo run ...`. Up to 4 times
the default is reasonable. Each 50,000,000 exits take minutes of host time. A phase that runs
out of 4 times the default loops: the addresses in the diagnosis say where. A run with a larger
budget gives the same fingerprint as before for every phase that ended inside the old budget.

hvx has no exit budget. Its limit is the host time of a phase, `HVX_EXPLORE_WALL_SECS` (900 s by
default) or `--run-limit SECS`, and a phase out of it ends as `TIMEOUT <phase>`. That run also
keeps its stacks where the engine ended it. The hvx module records the guest's last exits too.
The summary covers the last tenth of the phase's host time, and the verdict carries the same
words and names the services that were not ready:

```text
TIMEOUT boot (the guest was busy) while the service `db` was not ready yet
```

For a busy guest, give more host time with `--run-limit SECS` only when the system needs it. A
module without the record gives the plain `TIMEOUT <phase>`, and `HYDO_HVX_EXIT_WINDOW=0` turns
the record off.

### MySQL and `times()` on hydo 0.12.0

On the Mac engine of hydo 0.12.0 and before, a program used up the budget when it waited in a
loop for the `times()` system call to change. MySQL 8.4 does so at its start. The guest's timer
interrupt never came during such a loop, so the value never changed. A newer engine delivers the
interrupt after one second of guest time for an image of an older hydo, and after 4 ms for an
image that it builds itself.

## What the run did: `$HYDO_FAULTS`

Some rules depend on the faults of the run. For example, a server that lost its power may lose
writes that it had not synced yet, but a killed server must lose nothing. A rule about expiry
times needs the clock before and after a clock step. A check learns these facts from hydo's own
record of the run, so the client needs no marks of its own.

Set `guest.faults_file: true` in the manifest. Every check and workload command then gets the
variable `$HYDO_FAULTS`. It names a file with one line for every fault hydo made so far in this
run. The end of a fault gets a line too: a restart, the end of a pause, or a healed network. This file is from a run
of the Prometheus example, `disk=none | run L=prometheus@12+3`:

```text
power-loss prometheus boot=1 step=12 wall_before_ms=1795392037597 up_before_ms=40054 wall_after_ms=1795392037746 up_after_ms=40203
restart prometheus boot=1 step=15 wall_before_ms=1795392043761 up_before_ms=46219 wall_after_ms=1795392044765 up_after_ms=47222
```

Each line starts with the fault's kind and its target. Then come `<field>=<value>` words:

- `step=12`: hydo made the fault before workload step 12.
- `wall_before_ms` and `wall_after_ms`: the guest's wall clock just before and just after the
  fault, in milliseconds since 1970.
- `up_before_ms` and `up_after_ms`: the same moments as the guest's time since its boot, the
  clock of `/proc/uptime`. A clock step does not move it.
- `change_ms` on a `clock` line: the size of a clock step. A service with `clock: own` gets
  `offset_ms` and `drift_ppm` too. The regression `T=20:-300` of the same example gives this
  line:

  ```text
  clock guest boot=1 step=20 change_ms=-300000 wall_before_ms=1795392053625 up_before_ms=56082 wall_after_ms=1795391753000 up_after_ms=56082
  ```

To judge a write, compare the uptime that the client recorded for it with the fault's
`up_before_ms` and `up_after_ms`. The Prometheus example's rule says: an acknowledged sample
must survive, unless a `power-loss` line of the server ends after the sample's acknowledgement
(`client/main.go`, `lostPower`). A check in shell finds the lines with `grep`:

```sh
#!/bin/sh
# hydo-msg: every acknowledged key is in Redis, unless Redis lost its power
if grep -q '^power-loss redis ' "$HYDO_FAULTS"; then
  echo "redis lost its power: not judged"
  exit 0
fi
exec hydo-check subset --unreadable violation \
     --left 'acked=hydo acked --item "k:{id}=v{id}"' \
     --right 'redis=redis 127.0.0.1:6379 scan "k:*" --item "{key}={value}" --timeout 5'
```

This check is the pattern of `hydo guide invariant-patterns` with one more rule: a run with a
power loss of Redis is not judged.

A power cut carries the first boot's lines into the recovery boot's file, and a `cut` line ends
it. The host prints every line on the console as `HYDO-FAULT <line>`, so host-side checks read
the same list. The key is off by default: the file changes every fingerprint of the image.
Every kind and field is in the section "The run's faults" of `hydo guide manifest`.

## Ready-made store readers: `hydo-read` and `hydo-check`

`hydo-read <store> <args>` prints what a store holds as sorted JSON Lines (exit 2 = could not
read). Stores: `mysql <dsn> "<query>"`, `postgres <dsn> "<query>"`, `kafka <bootstrap> <topic>`,
`redis <addr> get|scan|hgetall|smembers|lrange|zrange|cmd ...`, `etcd <endpoint> get|status`,
`hydo acked|failed|told-failed|unknown` (the client's records), `file`, `jsonl`, `range <a> <b>`.

`hydo-check <check> <sources>` compares readings with one explanation line and the check exit
codes, so a check file can be one line:

```sh
#!/bin/sh
# hydo-msg: every acknowledged order is on the Kafka topic exactly once
exec hydo-check exactly-once --unreadable violation --left 'acked=hydo acked' \
     --right 'kafka=kafka 127.0.0.1:9092 orders'
```

Checks: `subset`, `equal`, `exactly-once`, `disjoint` (nothing reported failed was applied),
`no-duplicates`, `count --eq|--min|--max N`, `never-wrong-value --cache C --truth T` (a cache
versus the source of truth; a missing cache key is fine). A source is `name=<hydo-read words>`
plus a projection (`--field F`, `--item 'k:{id}'`, `--key F --value F`, `--strip-prefix P`,
`--add-prefix P`). `--unreadable violation` turns an unreadable store into a violation, for a
final check after recovery where an unreadable store is itself lost data.

hydo stages `/bin/hydo-read` and `/bin/hydo-check` only when a command or check file mentions
them. The arm64 build stages the arm64 binary; whether a release bundles them is in
`hydo guide capabilities`.

## History checks (linearizability, list-append)

For properties every data store must keep, record the operations and let a ready-made checker
decide. In the commands, call the recorder (source `/etc/hydo/prelude.sh` to get it):

```sh
hydo_hist kv $HYDO_CMD_ID invoke write k1 5      # before the request
hydo_hist kv $HYDO_CMD_ID ok write k1 5          # after an acknowledged reply
hydo_hist kv $HYDO_CMD_ID info write k1 5        # no reply: the outcome is unknown
```

Go programs use `hydohist` (module `github.com/kakoc/hydo/sdk/go`), Rust `hydo_assert::history` or `hydo_test::HistoryCheck`,
JavaScript `require("hydo-assert/history")` and Python `from hydo_assert import history`; all write the
same lines.
The check file `checks/linearizable_<name>` reads every key back at the end and records the reads,
so a write lost in a crash shows up. The host checks the history after the run and names a
minimal witness. `linearizable` checks registers and compare-and-set objects per key. It works
as Knossos and Porcupine do. `list_append` works as Elle does, at the `consistency:` level that
the system claims. The record
format and the models: `hydo/HISTORIES.md` in hydo's repository. Example:
`hydo/onboard/examples/redis-composed-hist/` in hydo's repository.

## At most one effect per request: `effects: at-most-one`

A client may tag each write with its own request id: an external id or an idempotency key. It
may send a write again after a timeout, or send it twice at once. The write may
then take effect once or not at all, but never twice. The claim `effects: at-most-one` of a
`type: messages` check judges that for every id the client sent, whether the system acknowledged
it, refused it, or gave no answer. `acked_outcome` judges only the final state of each write.

```yaml
checks:
  - id: writes
    type: messages
    history: w                      # a send record of each request, with its id
    final: /bin/client readback     # one status record of each id, with f=<count>
    claims:
      effects: at-most-one
```

The read-back counts the records that each id made and writes the count as `f=` of the id's
status item: `f=0`, `f=1`, or `f=2` for two records of one request. A count of 2 or more
breaks the claim, and the violation names each such id with its sends and their answers. An id without
`f=` is undecided, and a read-back without any count is an ERROR. A run in which no send was
acknowledged and the read-back reported none of the ids has nothing to judge: the claim holds, and
its summary starts with `nothing was acknowledged`. A power cut before the first answer gives such
a run. Plane's API made two work
items from one create sent twice (`hydo/onboard/examples/plane` in hydo's repository). The
section "Read back the final states" of `hydo guide messages` has the records and the read-back.

## What clients of an HTTP API saw: `type: api-consistency`

`hydo-drive api` sends creates, updates, reads, lists and deletes of a few objects from several
clients at once, and records each request before it leaves and when its answer comes. The check
`type: api-consistency` judges that history per object, and reports five properties:

- `fresh-reads`: no read returns an older value than one acknowledged before the read began.
- `monotonic-reads`: no read goes back to an older value than an earlier read saw.
- `deletes-stay`: no deleted object comes back.
- `no-lost-updates`: no two updates that name the same version both succeed. This is judged only
  when the plan's `version` line says that the app claims versions.
- `list-agrees`: after the faults heal, the list agrees with the reads of single objects.

```yaml
checks:
  - id: api.r0
    type: api-consistency
    history: api.r0                        # hydo-drive api records every request here
    final: hydo-drive api-final --resource r0
```

The plan's HTTP resource needs a `write`, a `read` by `{sid}`, and an `update` or a `delete` line
(MANIFEST.md in hydo's repository, "The consistency workload of an API"). `hydo onboard --auto --consistency`
writes the lines, the command `workload/parallel_driver_api_r0` and the check. A finding names the
requests with their times and values. The example is `hydo/onboard/examples/api-consistency` in
hydo's repository: a cache in front of a store that serves stale notes while the store restarts.

## Side effects at fake outside services

When the system talks to a fake (`hydo guide outside-services`), its record answers "what did the outside
world see?":

```sh
#!/bin/sh
# hydo-msg: no order was charged twice
exec hydo-world check at-most-once payments.charge --by ref
```

Kinds: `at-most-once <ep>.<route> [--by ref|idem]`, `effect-for-acked <ep>.<route> --ref 'o{id}'`
(every acknowledged id produced its effect; as an `eventually_` check: within N seconds),
`exactly-once`, `none-after <ep>.<route> --after event:<name>` (no payment after its
cancellation; the workload adds events with `hydo-world event <name> <ref>`), `count`.

## Assertions inside the program

The services themselves can state properties with an assertion SDK (always, sometimes,
reachable, unreachable, eventually), and both kinds of record mix on the console. See `hydo guide sdks`.

## What not to check

- Properties the system documents as weaker under a relaxed setting. Keep the check; the
  explorer records the knob in the schedule and classifies the finding as an unsafe setting.
- Timing (latency bounds): guest time is virtual and faults stretch it on purpose.
- The order of events by the system's own timestamps (a `created_at` column, a log time, a
  message's time field). A clock fault (`T=`) steps the realtime clock, so a later event can
  carry an earlier time. Order the events as the client saw them: the order of its outcome
  lines, or a sequence number the client writes. A check that sorts by the system's times fails
  under a clock fault without a bug, or misses a bug.
- Anything that depends on operations marked `unknown`: the system may or may not have applied
  them, and either is correct. Whether such an operation ends is a property, though: an
  `eventually_` check says how it must end (`hydo guide strategies`, "How each unknown outcome
  ends").
