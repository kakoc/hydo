# Races between requests: `hydo explore --strategy races`

This page shows how to find races between requests that arrive at the same moment, such as two
checkouts that both buy the last item. Read it when your system checks a rule in its code between a read and a write: a limit, a
stock, a balance, or a unique value.

## What a race between requests is

A request that checks a rule and then writes is a check-then-act. For example, a booking
request reads the free rooms and then inserts the booking. Two such requests that both read
before either writes both pass the check, and the hotel gives one room to two guests. The bug
needs no fault. It needs two requests that are under way at the same time.

A test client that sends requests one after another never shows such a bug. A client that runs
several commands at once shows it only when their requests happen to meet. With `--strategy
races`, hydo makes them meet on purpose.

## Run it

1. Write the workload as usual: each command sends one request, such as one booking
   (`hydo guide composer`).
2. Let the composer run several commands at once: `test.parallel: 4` and `test.per_round: 4`.
3. Write a check for the rule, such as `checks/final_rooms` (`hydo guide checks`).
4. Build the image with `hydo build`.
5. Explore with the strategy:

```sh
hydo explore --strategy races --seeds 1-20
```

The strategy draws no fault: no kill, pause, clock step, power cut, or disk fault. A failure it finds is a
race of the system with its safe settings and a healthy disk.

## What the strategy does

hydo holds the packets to a service's port and lets them go in batches. A packet that comes to
the idle port waits a slot of 5 to 40 ms, and every packet that comes while it waits goes with
it. These are lockstep slots. Each schedule puts them on one or two ports:

- the port of a front, a service that no other service names in `depends_on`. Requests that
  leave close together arrive together.
- the port of a store, a service that another service depends on, such as the database. The
  statements of those requests arrive in rounds, so every request reads before any request
  writes.

Each round of the composition also starts as many commands as the plan allows
(`test.parallel` and `test.per_round` at their largest). Nothing is lost or
reordered, so the slots model a network that delivers in bursts, not a broken one.

A schedule of the strategy looks like this:

```text
disk=none | run N=kimai@0-20:slot,20ms O=sqldb@0-20:req:slot,20ms W=5d6c3d22,p4,q4,r300
```

`N=kimai@0-20:slot,20ms` holds the requests to the service `kimai` in slots of 20 ms for steps 0
to 20. `O=sqldb@0-20:req:slot,20ms` does the same for the statements to `sqldb`, and lets its
answers pass. `hydo run` with the same text replays the run bit for bit.

## Read the result

The class of such a failure is `timing`: only the moments when packets arrive changed. The
shrink removes every slot, command, and step that the failure does not need. Often the minimal
schedule has no slot left, and its class is `no-fault`. For example, Kimai's minimal schedule
starts 3 timer starts in the first round, and 3 timers run for a limit of 1. When a slot stays,
as in `N=app@2-5:slot,20ms` of EverShop, the race needs the requests to arrive together in those
steps.

Check the contrast before you report a race: run the same commands one at a time
(`test.parallel: 1`) with the same strategy. A race fails only with requests at once.

## Write slots by hand

`slot,<ms>ms` is a netem argument of `N=` and `O=`, as `delay,<ms>ms` is
(`hydo guide faults`). Put it on the port that you suspect:

```sh
hydo run 'disk=none | run N=db@0-20:slot,10ms'
```

## Limits

- A race inside one process, between two threads that share memory without the network,
  needs thread timing instead: `--preempt`, `--timing`, or several vCPUs with `--turns`.
- A database inside the front's own container has no port of its own. The slots on the front
  align the requests, and the database's own scheduling decides the order of their statements.
- The slots need `tc` in the image. `hydo build` puts it there when `faults:` lists `network`
  or `oneway`, or when the manifest has no `faults:` list. Without it, `hydo explore` refuses
  the strategy and says so.
