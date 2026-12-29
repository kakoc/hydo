# The race finder: requests that meet on purpose (Milestone 559, tentative number)

Status: built. `hydo explore --strategy races` and the netem argument `slot,<ms>ms` of `N=` and
`O=` are opt-in, so no recorded fingerprint moves. On four web apps the strategy hit the race in
14 to 20 of 20 runs, against 2 to 8 of 20 for the default strategy. The numbers are in
[Measurements](#measurements).

## The problem

A race between requests is a bug that needs two requests to be under way at the same time. The
common form is check-then-act. A request reads a count, decides that one more is allowed, and
writes. Two requests that read before either writes both pass the check. Bug campaigns Y, AA and
AB found such races without any fault:

| example | what broke | the request's check and act |
|---|---|---|
| `evershop` | 12 orders for 10 in stock | the stock read in cart validation, then the order's insert |
| `kimai` | 4 running timers for a limit of 1 | the timer's insert, then the read of the running timers |
| `qloapps` | one room booked by 5 guests for one night | the free rooms read, then the booking's insert |
| `indico` | 4 or 5 registrations for a limit of 3 | the limit check, then the registration's insert |
| `opnform` | 24 answers for a limit of 10 | a cached answer count, then a queued insert |
| `misskey` | one user's vote counted twice in a single-choice poll | the read of the user's votes, then the vote's insert |

Each test client sent a burst: several requests held behind one gate and released together.
Kimai's first client sent one request per command, and the test composer ran up to four commands
at once. Its runs without faults passed with one vCPU and with four vCPUs. Its exploration with four vCPUs
and vCPU turns hit the race in 3 of 20 schedules, each with a fault that slowed the requests
([kimai/RESULTS.md](../../hydo/onboard/examples/kimai/RESULTS.md)).

So the races were found by luck twice over: an author who knew to write a burst, and requests
that happened to meet. The race finder makes requests meet on purpose. A plain workload then hits
the race in its first runs, every run replays, and the shrink names the fewest commands and the
narrowest window that still fail.

## What hydo controls

hydo already decides every input of a run ([ARCHITECTURE.md](../ARCHITECTURE.md), the section
"Why a run repeats"). These are the points where it can change the order of concurrent work:

| level | what hydo changes | tokens | engines |
|---|---|---|---|
| thread preemption on one vCPU | the moment of a timer interrupt, so the guest's scheduler switches threads there | `tj=`, `xt=`, `pp=` (the PMU clock); `pct=` (forced preemption points counted in exits) | hvx; the Mac and KVM engines |
| the order of several vCPUs | the length of each vCPU's turn | `q=`, `qs=`, `qb=` | hvx; KVM (turns of counted exits) |
| network delivery | when each packet between two services arrives: delay, loss, duplicates, reordering | `N=`, `O=` (netem in the guest's kernel) | every engine |
| request arrival | when each workload command starts, and how many run at once | `W=` (the test composer) | every engine |
| answers of fake services | the order of the answers | `H=...:order=<k>` | every engine |

A web app serves each request in a worker of its own. The worker is a PHP-FPM or Apache process,
a uWSGI process, or an asynchronous handler of a Node.js process. Between its check and its act,
a request waits for the database at least once. Each wait is a point where another request runs,
also on one vCPU. So the interleaving that decides a race is the order of the database
statements of concurrent requests. Thread preemption adds little, because the workers already
yield at every statement.

The levels give that order in these ways:

- Preemption (`pct=`, `tj=`) moves a thread switch. On one vCPU the other request is often not
  under way yet, so it cannot make two requests overlap.
- vCPU turns run requests in parallel when they overlap, and do nothing when they do not.
- A delay on the link to the database (`N=sqldb-kimai@10-11:delay,20ms`) widens every window
  between a check and an act to at least the delay. Kimai's seed 15 failed with it on one vCPU.
- The composer starts several commands in one round. Its usual draw takes the number of commands
  per round and at once from 1 up to the plan's limits, so most rounds start one or two.

The level with the most races per run is therefore the arrival of requests, and of their
statements at a service's port. hydo controls both on every engine: the composer starts the
commands, and netem holds the packets on the guest's clock.

## Lockstep slots

netem's `slot` option (Linux 4.19 and later, `net/sched/sch_netem.c`) holds packets and lets
them go in batches. The kernel's dequeue does this:

- A packet that reaches an idle queue starts a slot: the slot opens `<ms>` ms later
  (`slot_next = now + delay`).
- Every packet that arrives before the slot opens waits for it.
- When the slot opens, every waiting packet leaves, in the order it came.
- The next packet after that starts the next slot.

hydo's token is a netem argument of `N=` and `O=`: `slot,<ms>ms`. The host controller passes it
to `tc` as `slot <ms>ms`. With one length the slot needs no random draw, and the guest's clock
decides when each slot opens. So a run with slots repeats bit for bit.

Slots on two ports make concurrent requests run in lockstep:

- On the port of the front service, the service that the workload's commands call, requests that
  leave up to `<ms>` ms apart arrive together.
- On the port of a store, the database that the front depends on, the statements of those
  requests arrive in rounds. Round 1 holds the first statement of every request, round 2 the
  second, and so on.

A check-then-act race then fails on purpose. Both requests read in one round and both write in a
later round, so every request's check comes before any request's act. In the terms of the
randomized scheduler PCT (below), the race has depth 2. It needs two ordering constraints: each
request's check before the other's act. Lockstep meets both whenever the two requests share
their rounds. The slot's length decides which statements share a round, so the strategy draws it.

Slots are not faults. Nothing is lost, duplicated, damaged, or reordered. A slot of 20 ms is a
network that delivers in bursts. A busy host or a shared link delivers so too. A failure with slots alone
is a failure of the system with a slow network. The explorer gives it the class `timing`, the
class of the host's tick and turn tokens, not `network`.

## How a schedule names the interleaving

The schedule names the commands and the slots. The guest's execution does the rest:

```text
disk=none | run N=kimai@0-20:slot,20ms O=sqldb@0-20:req:slot,20ms W=5d6c3d22,p4,q4,r300
```

- `N=kimai@0-20:slot,20ms`: the requests to Kimai's port arrive in slots of 20 ms, for the
  workload's steps 0 to 20.
- `O=sqldb@0-20:req:slot,20ms`: the statements to MySQL's port arrive in slots of 20 ms, and its
  answers pass as they come.
- `W=...,p4,q4,r300`: every round of 300 ms starts 1 to 4 commands, and at most 4 run at once.
  These are the largest values of Kimai's plan (`parallel: 4`, `per_round: 4`).

`hydo run` with this text replays the run exactly, as for every other schedule. The engine's
clock decides every slot, so the statements meet in the same rounds. The interleaving is not
written statement by statement. It follows from the commands, the slots and the system's code.
A list of statements would need a proxy that reads each database protocol
([What stays open](#what-stays-open)).

## The strategy

`hydo explore --strategy races` draws no fault. Each seed gives:

- the slot's length: 5, 10, 20 or 40 ms;
- where the slots go, for the whole workload: a front and a store (half of the seeds), the
  front alone (a quarter), or the store alone (a quarter);
- a composition that starts as many commands together as the plan allows: at most the plan's
  `test.parallel` at once, and 1 to its `test.per_round` in each round.

A front is a service with a port that no service names in `depends_on`. A store is a service with
a port that another service depends on. A system without `depends_on` gets slots on its fronts
only. A plan of `parallel: 1` stays one command at a time, which keeps the contrast of a serial
workload. The strategy needs `tc` in the image: `faults:` must list `network` or `oneway`, or be
absent. Without it, or without a service with a port, `hydo explore` refuses the strategy.

The other strategies draw what they drew before. The races strategy draws from streams of its
own, so a seed's schedule does not depend on the options of other kinds.

## The shrink

The explorer's shrink keeps a candidate when it fails with the same signature. For slots it
tries these candidates beside its others:

- the schedule without the `N=` or without the `O=`;
- half the slot's length;
- the first half and the second half of each window of steps;
- a composition with fewer commands (the composer's own candidates).

The minimal schedule names what the race needs. The races explorations of
[Measurements](#measurements) shrank 12 failures. Nine of the minimal schedules need no slot, so
their class becomes `no-fault`. They need only commands that start close together: 3 commands
for Kimai, 5 for Indico and 6 for QloApps, with 2 to 4 of them in one round. EverShop's need 14
to 23 commands, because it oversells only after more than 10 checkouts. Three minimal schedules
of EverShop keep their slots. One of them is `N=app@2-5:slot,20ms O=database@0-20:req:slot,10ms`
with the composition of seed 6, and that seed's run without slots passed.

## Prior work

- PCT: S. Burckhardt, P. Kothari, M. Musuvathi, S. Nagarakatte, "A randomized scheduler with
  probabilistic guarantees of finding bugs," ASPLOS 2010. A bug of depth d needs d ordering
  constraints. PCT finds it with a probability of at least 1/(n k^(d-1)) for n threads and k
  steps. hydo's `pct=` points are PCT's priority change points, counted in exits.
- Preemption bounding: M. Musuvathi, S. Qadeer, "Iterative context bounding for systematic
  testing of multithreaded programs," PLDI 2007, in the CHESS tool. Most concurrency bugs need
  few preemptions.
- Delay bounding: M. Emmi, S. Qadeer, Z. Rakamarić, "Delay-bounded scheduling," POPL 2011. A
  deterministic scheduler with a few delays covers the bugs of a small depth. A slot is a delay
  at a port, and the shrink reduces the slots to the fewest ports and steps.
- ACIDRain: T. Warszawski, P. Bailis, "ACIDRain: concurrency-related attacks on database-backed
  web applications," SIGMOD 2017. It found 22 such anomalies in 12 web shops with concurrent
  requests: the class of the campaigns' races.
- netem's slots: the `slot` option of Linux 4.19's `sch_netem`, made to model networks that
  deliver in bursts.

## Measurements

The measurements ran on GitHub's KVM runners with hydo built from this branch over the 0.16.0
release (the workflow run `52582993268`, the fingerprint epoch 11). Each example ran as a plain
workload. Every command sends one request to one shared resource, and the composer runs up to 4
commands at once (`parallel: 4`, `per_round: 4`). The resources are one night of one room type,
one registration form, one product, and the administrator's timers. The examples' own clients
send bursts, and their runs without faults fail, so they cannot show what a strategy adds.

**Runs until the race.** Each cell is the runs of seeds 1 to 20 that broke the example's rule, and
the first such seed. The default strategy drew its faults (the fingerprint epoch 11 draws pauses,
clock steps and one-way faults too). It ran with `--turns` on 4 vCPUs.

| example (its rule) | default, 1 vCPU | default, 4 vCPUs | races, 1 vCPU | races, 4 vCPUs |
|---|---|---|---|---|
| Kimai (one running timer) | 6, seed 2 | 4, seed 12 | 18, seed 1 | 18, seed 1 |
| QloApps (no room twice) | 8, seed 2 | 8, seed 2 | 20, seed 1 | 20, seed 1 |
| Indico (the form's limit) | 3, seed 2 | 2, seed 12 | 14, seed 2 | 14, seed 2 |
| EverShop (the stock) | 2, seed 2 | 2, seed 2 | 18, seed 2 | 17, seed 2 |

Seed 2 of the default strategy draws the composition `W=5764a73c,p3,q4,r300`, which starts up to 4
commands in a round. That is why its first race comes at seed 2 in six of the eight cells.

**What the slots add.** Each races schedule of seeds 1 to 10 ran again without its `N=` and `O=`
tokens, so only its composition was left:

| example | with slots, 1 vCPU | without, 1 vCPU | with slots, 4 vCPUs | without, 4 vCPUs |
|---|---|---|---|---|
| Kimai | 9 of 10 | 9 of 10 | 9 of 10 | 9 of 10 |
| QloApps | 10 of 10 | 10 of 10 | 10 of 10 | 10 of 10 |
| Indico | 7 of 10 | 4 of 10 | 7 of 10 | 6 of 10 |
| EverShop | 8 of 10 | 6 of 10 | 7 of 10 | 6 of 10 |

For Kimai and QloApps the composition alone makes the requests meet. For Indico and EverShop the
slots add 1 to 3 races in 10. Each registration of Indico is two requests (the form, then its
answer), and each checkout of EverShop goes through Node.js's event loop. With Kimai's own
composition, one vCPU and `hydo run`, slots on the store alone broke the rule:

| schedule | verdict | fingerprint, both runs |
|---|---|---|
| `disk=none \| run` | OK, 56 starts, 1 running | `e30e9a5d4ef011a3` |
| `disk=none \| run N=kimai@0-20:slot,20ms` | OK | `8bc98423e36174a9` |
| `disk=none \| run N=sqldb@0-20:slot,20ms` | VIOLATION, 2 running | `52ef613474b673c8` |
| `disk=none \| run N=kimai@0-20:slot,20ms O=sqldb@0-20:req:slot,20ms` | VIOLATION, 2 running | `c73610171e6498f9` |
| `disk=none \| run O=sqldb@0-20:req:delay,20ms` | VIOLATION, 2 running | `b66c36a1ba7fb07b` |

**The contrasts never fail.** The same four workloads with one command at a time (`parallel: 1`)
ran the races strategy for seeds 1 to 10 on one vCPU: 40 runs, all OK.

**Every failure replays.** Each re-run of the explorations gave its first run's fingerprint: 52
re-runs in all. Each minimal schedule's two confirmations gave one fingerprint.

**The cost per run.** The mean host time of a first run, on one vCPU:

| example | default | races | races, contrast |
|---|---|---|---|
| Kimai | 31.9 s | 15.2 s | 10.5 s |
| QloApps | 26.2 s | 35.5 s | 22.9 s |
| Indico | 35.9 s | 30.8 s | 35.4 s |
| EverShop | 50.5 s | 25.8 s | 26.8 s |

A races run has no fault to recover from, and more commands. A slot on a store makes each request
wait up to the slot's length per statement. Indico's contrast runs with a store slot took 50 to
54 s, and those without one 16 to 29 s.

**hvx.** The Redis example, with `network` added to its `faults:`, ran on the bare-metal machine.
`disk=none | run N=redis@0-20:slot,10ms` gave `2842c3b9243698d3` twice, and the same with 40 ms
`8fdfb5ef051c0745` twice. Both were OK.

## What stays open

- The schedule names the slots, not the statements. A readable list of which request's statement
  ran when needs a proxy that reads the database's protocol, or a trace of the store's own log.
- A race between two threads of one process, which share memory without the network, needs
  thread timing (`--preempt`, `--timing`, or `--turns` on several vCPUs). The races strategy does
  not draw those, and the two were not measured together.
- A database inside the front's own container has no port of its own (QloApps' image runs
  Apache, PHP and MySQL together). The slots there align the requests only.
- The strategy did not run on the Mac engine.
- The composition is the larger part of the gain. The composer's usual draw stays as it was,
  because a new draw would change every recorded composition.
