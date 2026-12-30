# The API consistency check (Milestone 571, tentative number)

Status: built, and opt-in. `hydo-drive api` is a workload, and `type: api-consistency` is a check
of the history that it records. `hydo onboard --auto --consistency` writes both for an app's HTTP
API. Nothing changes for a folder that does not use them, so no recorded fingerprint moves at the
epoch 11. The numbers are in [Measurements](#measurements).

## The problem

hydo's checks of an app's API judge one thing at the end of a run: that every acknowledged write
is still there. The `messages` check's claim `acked_outcome` judges each write by a read-back after
the faults heal. The promise mining of Milestones 560 and 562 judges rules over the tables, and
the retry tester of Milestone 566 judges a request that a client sends again.

None of them judges the order of what the clients saw during the run. These are the anomalies of
that order:

- A stale read: a read returns an older value after a newer one was acknowledged. A cache in front
  of a database, or a read replica, gives it after a restart or while the database is away.
- A read that goes back in time: a client reads a value, and a later read returns an older one.
- A lost update: two clients read the same version and both updates succeed, so one overwrites the
  other. An API that claims versions (an `ETag` and `If-Match`) promises to refuse the second.
- A deleted object that comes back: a cache or a search index still holds it after the delete was
  acknowledged.
- A list that disagrees with the reads of single objects after the faults heal: a search index or
  a cached list that missed a change for good.

Caches (Redis in front of a database), read replicas, search indexes, and background workers cause
these anomalies. The onboarded apps have all four in their stacks.

## The workload

`hydo-drive api` is one session of an HTTP resource of hydo-drive's plan
(`/hydo/workload/helper_drive.conf`). The session works in these steps:

1. Its process `<entry>.0` creates the plan's objects (`objects`, default 3) with the plan's
   `write` line.
2. It adds up to `objects` of the newest objects that earlier sessions made and did not delete.
   Other clients of an app read and change what others made, and a later session reads the
   objects of a session that ran during a fault.
3. It starts `clients` threads (default 3). Each sends `operations` requests (default 12) with a
   pause of `pause ms` between (default 150). A request is one of these:
   - a read of one object (the plan's first `read` line), 40 in 100;
   - an update (`update`), 32 in 100;
   - a read of the list (`list`), 12 in 100;
   - a create of a new object, 8 in 100, up to three times the first number;
   - a delete (`delete`), 8 in 100, at most half of the objects.

Each value is unique: `hydo-<object>-e<session>c<client>w<n>`, so a read names the write that it
saw. When the plan has a `version` line, the app claims versions. Each update then reads the object
first and names the version that it read: as `If-Match` for `version header <Name>`, and as `{ver}`
in the update's path or body.

Each request is two records of the history `api.<resource>`. The first is written before the
request leaves, and the second when its answer comes, each with one `write()` to the console. The
host orders the records by their position, so it knows which requests overlapped. The records are
these:

```text
create <object> <value>            ok: create <object> <value>[@<version>]
update <object> <value> [if=<v>]   ok: update <object> <value>[@<version>] [if=<v>]
get <object>                       ok: get <object> <value>[@<version>] | nil
delete <object>                    ok: delete <object>
list                               ok: list <object>=<value> ... (the session's objects)
```

An answer `2xx` is `ok`. A refusal (`4xx`) is `fail`: it had no effect. A read's `404` or `410` is
`ok ... nil`. Any other answer is `info`, an unknown outcome: a `5xx`, a timeout, or an answer
whose value cannot be read.

A delete is recorded under a lock that every update of the same object takes, and the session
sends no update to an object after its delete left. So an app that answers `200` to an update of
a deleted row is never judged as losing that update. A later session leaves out the objects whose
delete was sent: the delete adds `&<object>~<id> apidel` to `$HYDO_OUTCOMES`.

`hydo-drive api-final` is the check's `final:` command. It runs after the faults heal, and in the
recovery boot after a power cut. It reads every object that a session made, as the process
`final`. An object whose read gets no answer is read again every 2 seconds until the plan's
`settle` passes. Then it reads the list until the list agrees with those reads, or until `settle`
passes, and records only that last read of the list. The objects come from `$HYDO_OUTCOMES`
(`&<object>~<id> api`), which a power cut carries into the recovery boot.

## The check

`type: api-consistency` judges each object on its own, with direct rules over the positions of
the records. There is no search over the orders of the operations. A write that took effect
earlier than another in real time is older. A read can see neither a value older than what was
acknowledged before it began, nor a value older than what an earlier read saw. An unknown outcome
may take effect at any later time or never, so it makes no finding.

The check reports five properties, each as `<id>.<property>`:

| property | the finding |
|---|---|
| `fresh-reads` | a read returned the value of write A. A write B began after A was acknowledged, and B was acknowledged before the read began. Or a read found no object after an acknowledged create or update |
| `monotonic-reads` | a read returned the value of a write that was acknowledged before the write whose value an earlier read had returned |
| `deletes-stay` | either rule of the two rows before, where the newer write is an acknowledged delete and the read returned a value |
| `no-lost-updates` | two acknowledged updates of one object that named the same version |
| `list-agrees` | after the faults heal, the list misses an object that its read finds, shows another value, or shows an object that its read does not find |

The rules are exact for an API whose objects each behave as one copy (a linearizable register).
Under that claim each rule names a pair of requests that no order can explain, so a finding is
never a false alarm. They do not find every anomaly that a full search would find. For example, two
reads that each overlap two writes can still disagree in a way that only a search over orders shows.

Two cases are not judged:

- `no-lost-updates` judges nothing when the app claims no versions. Two updates of the same object
  that both succeed are then the app's documented last-writer-wins.
- `list-agrees` judges nothing when the final list shows none of the objects that their reads
  find. A list then has a page or a filter that the plan's `list` line does not reach.

The cost is small. Each object has a few dozen operations. The rules compare pairs of the object's
reads and writes, so a history of 1,000 operations is judged in milliseconds.

## What a finding says

A finding names the requests with their times and values: the write whose value the read
returned, the newer write that the read missed, and the read. This is the explanation of a stale
read of the planted example, under the minimal schedule `K=db@3+1` (`hydo check-history` on the
saved console):

```text
a stale read of r0-1o2: a read returned hydo-r0-1o2-c0w0, but hydo-r0-1o2-e1c2w2 was acknowledged before the read began (5 findings of this kind)
  create of r0-1o2 to hydo-r0-1o2-c0w0, answered with version 1 by client 1.0 (t=1.93-1.97s, ok)
  update of r0-1o2 to hydo-r0-1o2-e1c2w2 naming version 1, answered with version 2 by client 1.2 (t=2.30-2.31s, ok)
  read of r0-1o2 returned hydo-r0-1o2-c0w0 (version 1) by client 1.2 (t=2.46-2.46s, ok)
4 more of this kind, the next:
- a stale read of r0-1o2: ... (read of r0-1o2 returned hydo-r0-1o2-c0w0 (version 1) by client 1.2 (t=2.93-2.94s, ok))
```

The explorer shrinks a failing schedule as it shrinks any other: it keeps the property's id
(`api.r0.fresh-reads`) and removes faults and commands while the property still fails. Every
minimal schedule is run twice, and its two fingerprints must agree.

## The plan's lines

The new lines of an HTTP resource of hydo-drive's plan are these:

```text
resource r0 http 127.0.0.1:8080
  write POST /notes {"title":"{v}"}         the create (the plan's write)
  sid json id
  read /notes/{sid}                         the read of one object
  list /notes                               the list
  update PUT /notes/{sid} {"title":"{v}"}   an update: {sid}, {v}, {ver}
  delete DELETE /notes/{sid}                a delete (`delete /notes/{sid}` sends DELETE)
  field title                               the answer's field that holds the value
  version header ETag                       the app claims versions: json <path> | header <Name>
  consistency 3 12 3 150                    clients, operations, objects, pause in ms
```

Without `field`, the value is the one `hydo-<object>-...` that the answer's text holds. A list's
object is shown with its value, or with `?` when the list shows the object's id but not one value.

`hydo onboard --auto --consistency` writes these lines for each HTTP resource whose write creates
and whose read takes the item's id. The update and the delete come from the OpenAPI description
(a `PUT` or `PATCH`, and a `DELETE`, of the read's path), else from the write routes of the code.
The update's body is the write's body, and `field` is the write body's field that holds `{v}`. An
update with an `If-Match` header parameter, or a `412` answer, gets `version header ETag`. The
command `workload/parallel_driver_api_<resource>` and the check `api.<resource>` come with them.

## Measurements

The planted example is `hydo/onboard/examples/api-consistency`. A notes API keeps a cache in front
of a durable store, and the param `bug` chooses the variant. Every exploration ran on hvx on the
bare-metal machine with one worker.

| variant | the planted bug | seeds | failed | the minimal schedule |
|---|---|---|---|---|
| `bug: stale` | while the store restarts, the API answers its last copy of a note and caches it | 1 to 20 | 2 | `K=db@3+1` with two sessions, and `N=db@1-3:loss,49%`: `fresh-reads` |
| `bug: lostupdate` | an update with `If-Match` checks the version, then writes without a condition | 1 to 20 | 16 | no fault, one or two sessions: `no-lost-updates` |
| the fix | none | 1 to 300, `--new-faults` | 0 | |

Each minimal schedule ran twice with one fingerprint: `ba7813d91c202191` for `K=db@3+1` and
`dbf585d9379aaf5f` for the lost update of one session.

The first fix of the example was wrong, and the check said so. It dropped the cache's copy of a
note only after a write with an answer. A write whose answer was lost under a pause of the store
still took effect, and the cache kept the old copy for good. Two of 40 schedules failed
`list-agrees`, and so did 1 of the next 200 (`N=db@0-2:loss,51%,delay,121ms`): a delete without
an answer took effect in the store after the API had refilled its cache. The fix that the table
measures never caches a note again after a write without an answer.

Four onboarded apps ran the workload on hvx, each from its example's services with a folder
`consistency/hydo` beside its own `hydo/`. Each ran twice without faults with one fingerprint, then
`hydo explore --seeds 1-20` with the default strategy. The 20 schedules drew kills (12), pauses
(9), network faults (9), clock steps (6), power cuts (5), disk faults (5) and graceful stops (4).

| app | what may break the order | objects and list | without faults | seeds 1 to 20 |
|---|---|---|---|---|
| Mastodon 5.0.2 | statuses cached in Redis, Sidekiq | statuses; no list (open item 329) | OK, `a912243e6063260d`, 112 reads judged | 0 failures |
| NocoDB 2026.11.0 | a cache in Redis, a worker | rows of a table; the table's rows | OK, `1653de90610111af`, 96 reads | 0 failures |
| Plane | a cache in Redis, Celery workers | work items; the project's work items | OK, `8431d73c7800d371`, 96 reads | 0 failures |
| Karakeep 0.36.0 | Meilisearch, background workers | bookmarks; the search for `hydo` | OK, `6ab9add6551fe879`, 96 reads | 9 failures, one of the check (below) |

No app claims versions in its plan, so `no-lost-updates` judged nothing there. Karakeep's
failures were these:

- One `list-agrees` violation. Its shrink kept `K=web@3+2 T=16:-675`, and its two runs gave
  `74a2805fa835a3b4`. A bookmark made just before the kill was missing from the search for the
  120 s of the read-back's `settle`. With a `settle` of 900 s the same schedule passed, and the
  search showed the bookmark 690 s after the heal. So the index job came late by the clock's step
  back of 675 s, and nothing was lost. The check's finding is true for its 120 s.
- Five ERRORs of the read-back after a power cut or on a lying disk. The plan signs in with an API
  key of a fixed name, and Karakeep refuses a second key of that name. The recovery boot has no
  saved session, so its read-back could not sign in. This is a limit of the plan, not a finding.
- Three ERRORs of a service that did not start again on a disk that returns I/O errors.

So the check made no false alarm in 300 schedules of the planted fix and 60 schedules of
Mastodon, NocoDB, and Plane. A stale cache, a lost update, and a late search index were each found,
shrunk, and replayed with the same fingerprint.

## What stays open

Open item 329 (tentative number) lists the parts that are not built:

- The checker claims one copy per object. An app that documents a lag of its read replicas has no
  `lag` setting yet, so each read after the lag would be reported.
- The list is one page. `list-agrees` cannot tell a page that leaves an object out from a lost
  object, so the plan's `list` line must ask for a page that holds every object.
- Karakeep's plan signs in with an API key of a fixed name, so a recovery boot cannot sign in
  again, and the run is an ERROR.
- The consistency workload is opt-in. Its records fill hvx's 64 KiB console after about six
  sessions, so a default on every `--auto` folder waits for a shorter record or a larger buffer.
