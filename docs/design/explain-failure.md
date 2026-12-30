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

1. What did my app promise? In the app's own words: the check, the claim, the request.
2. What did hydo do? The faults, or the requests at the same moment, and when, measured against
   what the app did ("2 s after the 12th order was confirmed").
3. What happened instead? The broken promise, with the ids and the values.
4. What is the likely cause in my app? The log lines, and the place in the code when a log or a
   stack names one.
5. How do I see it again? One command.
6. How sure is hydo? How often the run was replayed, and whether each replay ended the same.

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
  from `msg:` or `# hydo-msg:`. A messages claim adds its own sentence: `delivery:
  at-least-once` is "each one reaches a consumer at least once".
- **What hydo did.** hydo reads the run's events in their order. For each fault it names the last
  request the app confirmed before it, with the guest's time from the history record, and what
  came after it. A run without faults says so; with requests at the same moment it says how many
  ran at once.
- **What happened instead.** The verdict's own words, then the violated claims' sentences, then
  the first ids each claim names. The check's output adds its first lines.
- **The likely cause.** The diagnosis's first likely cause when it has one. Then a sentence
  from the fault and the claim, such as "a crash loses what the service held only in memory". Then
  up to three log lines that say that something failed, each with the service, and the places in
  the code that the logs and the stacks name.
- **See it again.** The `hydo run` command of the schedule, from the project's folder, and `hydo
  inspect start` for the moment it failed.
- **How sure.** The run itself, the diagnosis's replay to the moment it failed, each `hydo repro`
  of the directory with its fingerprint, and an exploration's replays and shrink.

A fact that the run did not record leaves its sentence out. The account never guesses an id, a
time or a cause that no file names.
