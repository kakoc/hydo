# A failure in plain words (Milestone 567, design)

Status: built (Milestone 567, tentative number). The code is
`hydo/crates/hydo-cli/src/htmlreport/account.rs`. `hydo run`, `hydo report` and `hydo explore`
show the account first for a failure, and the technical details one level down.

## The problem

hydo finds a failing schedule, shrinks it, and replays it bit for bit. Until this milestone the
words that `hydo run` printed for a failure were written for a reader who knows hydo:

```text
HYDO-ORACLE: VIOLATION [jobs.no-loss] j0 was acknowledged to process 0 at 43.466 s and never delivered
hydo: diagnosis: a check failed: VIOLATION [jobs.no-loss] ... No service exited and every readiness check passed; look at the state behind it with hydo inspect
```

A developer who has never heard of deterministic testing needs six answers, in this order:

1. The promise: what the app promised, in its own words (the check, the claim, the request).
2. The faults: what hydo did, and when, measured against what the app did. An example is a
   restart 2 s after the twelfth order was confirmed. A race has requests at the same moment instead.
3. The outcome: the broken promise and its ids and values.
4. The cause: the likely cause in the app, with the log lines, and the place in the code when a
   log or a stack names one.
5. The replay: one command that shows it again.
6. The certainty: how often the run was replayed, and whether each replay ended the same.

hydo calls this text the *account* of a failure. Upstream bug reports that the project posted
(the list in the section [Measured on real failures](#measured-on-real-failures)) answered the
same six questions by hand, and maintainers asked for exactly these facts.

## The inputs hydo already has

Every input is a file of the run's directory, or the project's own `hydo/` folder. Nothing needs
a new VM run.

| Input | Where it is | What the account takes from it |
|---|---|---|
| The schedule | `result.json` `schedule` | the faults in words (`hydo_schedule::describe`), and the replay command |
| The verdict and the findings | `result.json` `verdict`, `findings`, `messages` | which check failed, what it found, the ids it names, each claim's sentence |
| The check's own words | `hydo/hydo.yaml` `checks:` `msg:`, the `# hydo-msg:` line of a script in `hydo/checks/` | the promise, as the project wrote it |
| The control transcripts | `control.jsonl`, `control.recovery.jsonl` | the faults as hydo applied them, at their stops (`hydo-ob: KILLED faktory before step 7`) |
| The merged console | `one.log`, `one.recovery.log` | the history records (`HYDO-HIST`) of every request, with the guest's time, in the order of the run |
| The agent's events | `agent-events.jsonl` | each process's exit, each check's output |
| The services' logs | `logs/<service>.log`, `logs/recovery-<service>.log` | the lines that say that something failed, and the places in the code that they name |
| The diagnosis | `result.json` `diagnosis` (Milestones 178, 555, 556 and 558) | the likely causes, the evidence a replay read, whether the replay took the same path |
| The stacks | `stacks-at-end.json` (Milestone 466) | the places in the code where the threads were |
| The repeats | `repro-*/*/result.json` (`hydo repro`), an exploration's replays | how often the run was replayed, and whether each gave the same fingerprint |
| The shrink | `exploration.json` `failures` (the minimal schedule, the passing candidates) | which fault the failure needs ("without the kill it passes") |

## How the account is made without a language model

The account is a template over these facts. Each sentence comes from one rule, and each rule is
a function with tests, so the same run directory always gives the same account.

- **Promise.** The failing check's id comes from the verdict (`[jobs.no-loss]`). Its words come
  from `msg:` or `# hydo-msg:`. A messages claim without such words gets its own sentence: the
  claim `no-loss` says that every message the app accepted reaches a consumer.
- **What hydo did.** hydo reads the run's events in their order. For each fault it names the last
  request the app confirmed before it, with the guest's time from the history record, and what
  came after it. A run without faults says so; with requests at the same moment it says how many
  ran at once.
- **What happened instead.** The verdict's own words, then the violated claims' sentences, then
  the first ids each claim names. The check's output adds its first lines.
- **The likely cause.** The diagnosis's first likely cause when it has one. Then a sentence
  from the fault and the claim, for example that a crash loses what the service held only in memory. Then
  up to three log lines that say that something failed, each with the service, and the places in
  the code that the logs and the stacks name.
- **See it again.** The `hydo run` command of the schedule, from the project's folder, and `hydo
  inspect start` for the moment it failed.
- **How sure.** The run itself, the diagnosis's replay to the moment it failed, each `hydo repro`
  of the directory with its fingerprint, and an exploration's replays and shrink.

A fact that the run did not record leaves its sentence out. The account never guesses an id, a
time or a cause that no file names.

## Where the account shows

- `hydo run`: after the run's verdict, the account comes first. The technical lines follow under
  `Details:`: the resources, `hydo: diagnosis:`, `hydo: likely:`, and the run directory.
- `hydo report <run dir>`: the account, then the commands of the web page and of the technical
  report (`hydo report --details`).
- `hydo report --html`: the account is the first card of a failed run's page, and of each
  problem of an exploration. The timeline and the diff stay below it.
- `hydo report <explore dir>`: each problem shows its account, made from the run of its minimal
  schedule (its console in `consoles/`). How sure hydo is comes from the exploration: how many runs
  failed this way, the shrink's tries, and whether its confirmations were the same.
- `hydo explore` in a terminal ends with the account of its first problem.

## An example

Svix's message lost while Redis was paused (campaign Y; `svix/svix-webhooks#2934`), as `hydo
report` prints it for the run of `disk=none dseed=0 | run P=redis@5+5 W=680546dd,p4,q1,r3000`:

```text
Svix failed your check while redis was paused

What your app promised:
   Every message that Svix accepted reaches the endpoint, as your check hooks
   says.

What hydo did:
   redis was paused, 3 s after Svix confirmed m4 (5 requests confirmed by then).
   redis continued 15 s later.

What happened instead:
   Your check found 4 messages that Svix confirmed and that never arrived: m5,
   m6, m7 and m8.
   All 4 were confirmed while redis was paused. The check names none of the
   other 16 requests that Svix confirmed.
     | svc: undelivered m5: GET msg 200 <nil> id=msg_3NtdjXKWBP6elpug41ZZyQi1V10 created=2026-12-24T00:00:32.679542Z; attempts 0 (GET 200)

The likely cause:
   Svix answered while redis did not respond, and did not finish the work after
   redis came back. A request that fails half way needs a retry, or a record
   that something later picks up.
   postgres logged this error 4 times, first while redis was paused:
     | postgres: 2026-12-24 00:00:37.730 UTC [446] ERROR: duplicate key value violates unique constraint 'ix_message_uid_unique_app_cond'

See it again:
   hydo run --backend kvm "disk=none dseed=0 | run P=redis@5+5 W=680546dd,p4,q1,r3000"
   hydo inspect start hydo-out/pause --at end   (opens your system as it was when it failed)

How sure:
   hydo ran this schedule 2 times, and every run was the same, bit for bit.
```

The rules behind it: the pause's time is the `HYDO-FAULT` record's `up_before_ms`, and `m4`'s is
its history record's. The ids come from the claim's lost list. Each was confirmed between the
note of the pause and the note of its end in the console. PostgreSQL's error line is the error scan's
`HYDO-ERRLOG` record, whose step 5 is inside the pause (steps 5 to 9).

## The rules, one by one

Each rule is a function of `account.rs`:

- `promised`: the check's `msg:`, else the message of its assertion or of its property. A claim
  gets its own words only when the check has none.
- `did`: a disk fault first, then each fault note with the last confirmed request before it. The
  end of a pause or a restart says the time since its fault. A network fault takes the schedule's words.
  Without a fault, the workload's commands come with the first line of their comment.
- `witnesses`: the known ids that the failing words name. Known ids are the history's items,
  their system ids, and the confirmed list. The failing words are the verdict, the claim, its lost
  list, the check's output, and a read-back's items with `f=0`.
- `when_words`: whether every id was confirmed before the first fault, or within its window, or
  is among the first ids of the confirmed list.
- `fault_cause`: one sentence by the first fault and the promise. The cases are a crash, a power
  cut, a pause, a clock step, a network fault, and a race. A race is a broken rule with no fault,
  or with a delay only, while requests ran at the same moment. A failing disk takes the advice's
  words.
- `cause`: the error scan's records, the fault's service first, each placed in a fault's window by
  its step. Without a scan, the lines at an error level of the failed service's log and of the
  faulted services' logs.
- `lines::app_places`: the `file:line` places of the quoted lines, the diagnosis, and the stacks.
  The app's own places come before a library's.
- `sure`: the run, each `hydo repro` under `repro-*`, and the diagnosis's replay. In an
  exploration, the failing runs, the shrink's tries, and its confirmations.

## What it does not do

- It names the likely cause by the type of fault and the broken promise. It does not read the
  app's code, so a place in the code comes only from a log line or a stack.
- A run without history records (`HYDO-HIST`) gives no times. The account then orders the ids by
  the confirmed list only.
- The account compares nothing with a passing run. `hydo explain --why` does that, at the cost of
  more runs.
