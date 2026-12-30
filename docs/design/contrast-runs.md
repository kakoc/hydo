# Contrast runs (Milestone 570, design)

Status: built (Milestone 570, tentative number). The code is
`hydo/crates/hydo-cli/src/contrast.rs`. `hydo run --contrast`, `hydo explore --contrast` and
`hydo report` use it. It builds on the account of a failure (Milestone 567,
[explain-failure.md](explain-failure.md)).

## The problem

The account of a failure names the broken promise, the fault, and a likely cause. Milestone 567
compared nine accounts with the upstream bug reports that the project posted. The facts that
only the reports had came from runs done by hand, each with one thing changed:

- Zipline: a kill at the same moment loses nothing, and a power cut loses every upload. So the
  uploads were not synced to the disk; the server did not crash.
- OpnForm and Faktory: a graceful stop of the store loses nothing.
- EverShop and Kimai: the same requests sent one at a time pass. So the failure is a race.
- A fault one second later passes. So the failure needs a window.

hydo calls such a run a *contrast run*: the failing schedule with one change, run from a fresh
boot. A maintainer believes a report that says "and with X instead, it works."

## What hydo runs

After a failure is minimal, hydo reads the type of the failure from its schedule and from the
run, and runs at most three contrasts. A contrast is a schedule, so it runs exactly like the
failure: from a fresh boot, deterministic, with its own fingerprint.

The type is the first match in this order:

1. A power cut (`C=`, `cf=`, or a power loss of one service, `L=`).
2. A race: the requests ran at the same moment, and the schedule has no fault or only a network
   fault. Two test commands ran at once, or a command says that it sends at once.
3. A kill (`K=`).
4. A pause of some steps (`P=<svc>@<at>+<n>`).
5. A clock step (`T=<at>:<delta>`).
6. A network fault (`N=` or `O=`).

| Type | Contrast | The schedule changes to |
|---|---|---|
| power cut | a kill of every service at the same step | `C=9` to `K=<every service>@9+1` |
| power cut | the cut two steps earlier, and two steps later | `C=7`, `C=11` |
| kill | a graceful stop at the same step (SIGTERM, then SIGKILL after 10 s) | `K=redis@3+1` to `K=redis@3+1:term` |
| kill | the kill two steps earlier, and two steps later | `K=redis@1+1`, `K=redis@5+1` |
| pause | a kill in place of the pause | `P=redis@5+5` to `K=redis@5+5` |
| pause | a pause of one step, and the pause two steps later | `P=redis@5+1`, `P=redis@7+5` |
| clock step | a tenth of the step, and one second | `T=10:-30` to `T=10:-3`, `T=10:-1` |
| clock step | the same step the other way | `T=10:30` |
| network fault | the fault on one direction only, then on the other | `N=a-b@3-5:loss,50%` to `O=a-b@3-5:req:loss,50%`, `O=...:resp:...` |
| network fault | the fault for one step | `N=a-b@3-4:loss,50%` |
| race | the same commands one at a time | `W=ca251a75,p3,q3,r150` to `W=ca251a75,p1,q3,r150` |
| race | the same schedule without its network fault | the `N=` token removed |

The serial contrast changes only how many test commands run at once (the composition's `p`).
The composition's seed and its entries stay, so the same commands run in the same order. A
schedule without `W=` takes the default composition: hydo writes it out from the run's
`HYDO-COMPOSE plan W=-` line with `p1`. A test command that sends its requests at once by itself
cannot run them one at a time. hydo then runs no serial contrast. A serial contrast whose
requests still ran at once says nothing.

hydo has no contrast for a failing disk (`disk=ioerr`, `disk=lying`). A failure that stopped
before its checks has none either: it broke no promise.

## The budget

- At most three contrasts for one failure.
- They run side by side, as many as the machine holds. The rule is Milestone 504's rule for an
  exploration's replays: the free hardware threads, and the memory of one guest each. The Mac
  engine runs one VM at a time, so they run one after the other there.
- No contrast starts after the time budget: 1800 s by default, `--contrast-budget SECS`. A
  contrast that did not start is listed as not run.
- `hydo explore --contrast` runs the contrasts of each problem after the exploration, in the
  order of the problems, within one budget for all of them.

The failing run and its fingerprint do not change. Each contrast is a run directory of its own:
`<run dir>/contrast/<n>-<role>/`, and `<explore dir>/contrasts/<tag>/contrast/<n>-<role>/` for
an exploration. `<run dir>/contrasts.json` keeps each contrast's schedule, outcome, verdict,
fingerprint, and time. `hydo repro <contrast dir>` runs one again and compares its fingerprint.

## From outcomes to sentences

Each contrast ends in one of these outcomes:

| Outcome | When |
|---|---|
| passes | every check held |
| fails the same way | the same check failed, or the same service did not start again |
| fails another way | another check failed |
| ended without a verdict | the run stopped before its checks |
| its requests still ran at once | a serial contrast whose commands overlapped |

A template turns the outcomes into at most two sentences of the account's likely cause. A third
sentence says where the failure happens: the moved fault, the shorter pause, or the smaller clock
steps. The words "loses nothing" and "loses them too" replace "passes" and "fails the same way"
when the broken promise names lost items. A moved fault, a shorter pause, and a kill in place of
a pause lose other items than the failing run, so their words are "loses confirmed data too".

| Type | Outcome | The sentence |
|---|---|---|
| power cut | the kill passes | A kill of every service at the same step loses nothing, so what the power cut took was still in memory and not yet on the disk. Zipline does not sync them (fsync) before it answers. |
| power cut | the kill fails the same way | A kill of every service at the same step loses them too, so it is not the disk. Zipline loses them when its processes stop. |
| kill | the graceful stop passes | A graceful stop of `redis` (SIGTERM) at the same step loses nothing, so `redis` keeps them in memory and writes them to the disk only when it stops: a crash loses them. OpnForm confirmed them before they were kept for good. |
| kill | the graceful stop fails the same way | A graceful stop of `redis` (SIGTERM) at the same step loses them too, so `redis` does not keep them even when it has time to stop. |
| pause | the kill passes | With `redis` killed at the same step instead of paused, it loses nothing. Svix copes with `redis` refusing connections, but not with `redis` that hangs. |
| pause | the kill fails the same way | With `redis` killed at the same step instead of paused, it loses confirmed data too. Svix also loses the work when `redis` is down. |
| clock step | the other way passes | A step forward of 30 s passes your check, so it is the clock going back that breaks it. |
| race | one at a time passes | The same commands run one at a time pass your check, so this is a race. |
| race | one at a time fails the same way | The same commands run one at a time fail the same way, so this is not a race. |

The account of Milestone 567 guessed a cause from the fault and the broken promise. A contrast
of a power cut, a kill or a race that passes or fails the same way measures that cause. Its
sentence then takes the place of the guess. The other contrasts add their sentences after the
guess.

The account lists every contrast after its replay command: what it changed, its outcome, and
its `hydo run` command. A fresh reader of Milestone 570 asked for the words of each change, so the
list does not show the bare commands only:

```text
What hydo changed to find the cause:
   A kill of every service in place of the power cut: passes.
     hydo run --backend kvm "disk=cut | run K=postgresql,zipline@9+1"
   The power cut 2 workload steps earlier: fails the same way.
     hydo run --backend kvm "disk=cut | run C=7"
   The power cut 2 workload steps later: fails the same way.
     hydo run --backend kvm "disk=cut | run C=11"
```

## When the contrasts disagree

Each sentence uses one contrast, so two contrasts never give one sentence two answers. A
contrast that fails another way, or ends without a verdict, gives no sentence. The list shows
its outcome, and its run directory shows why. A measured outcome wins over the guess: when the
kill of a power cut also loses the data, the account drops the sentence about the disk.

Some outcomes look like a contradiction and are not. A race can pass one at a time and fail
without its network fault: the race then needs no fault, only requests at once. The account says
both.

## Measured on real failures

The section of Milestone 570 in `docs/HISTORY.md` has the accounts with their contrasts, the time
each set took, and the replays of each contrast.

## What it does not do

- hydo picks the contrasts by rule. It does not search for the smallest change that passes.
- It cannot make one test command send its requests one at a time.
- A contrast that passes once is one run. hydo does not explore around it, so the window of a
  moved fault is the two steps it tried.
