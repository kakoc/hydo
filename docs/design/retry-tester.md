# The retry tester (design)

Status: built in Milestone 566 (tentative number), opt-in. The authority on the plan lines is
hydo-drive's parser (`hydo/crates/hydo-drive/src/plan.rs`) and its tests
(`hydo/crates/hydo-drive/tests/retries.rs`). The authority on the retries and their judgment is
`hydo/crates/hydo-drive/src/retry.rs`. The authority on what `hydo onboard --auto` writes is
`with_retries` in `hydo/crates/hydo-cli/src/autogen.rs`. This note explains the choices.

## The problem

A client that gets no answer sends its request again. An API that promises safe retries takes a
key with the request: an idempotency key in a header (`Idempotency-Key`, `X-Idempotency-Key`), or a
unique id in the body, such as an event id. The promise is that the request takes effect once,
however many times the client sends it, and that a retry gets an answer.

Four onboardings found bugs that break this promise only when a client retries:

- Pretix (`hydo/onboard/examples/pretix`): a worker that dies while it handles a request leaves
  its key locked for 24 hours. Every retry answers 409, and the order is lost or made twice.
- Svix (`hydo/onboard/examples/svix`): a message that Svix stores while Redis is unreachable is
  never queued. A retry with the same `eventId` answers 409, so the client takes the message as
  sent, and no endpoint gets it.
- Faktory and Dkron (`hydo/onboard/examples/faktory`, `hydo/onboard/examples/dkron`): a write
  that a crash or a leader change cuts is lost, and only a client that sends it again sees that.

Each campaign wrote a client by hand that retries. `hydo onboard --auto` wrote one write per
command and never sent a write again, so it could not find any of them. The promise-mining design (`docs/design/promise-mining.md`, on its branch) names the same gap.
Its open item says that one order per idempotency key needs a workload that retries.

## Where the retries come from

The retry tester is part of hydo-drive, the ready-made client of `hydo onboard --auto`. It adds
four lines to an HTTP resource of the plan (`hydo/workload/helper_drive.conf`):

| line | what it says |
|---|---|
| `idempotency header <Name>` | each write sends the item's id as its key in this header |
| `retry <seconds> [<every>]` | the retry tester is on, with its window in seconds; every `<every>`-th acknowledged write is sent once more (0 or none: no acknowledged write) |
| `dup <status>...` | answers that say "this key's effect is already there" |
| `effects /<path> <json path>` | the read that counts an item's effects: a number at the path, or the length of a list there |

The key is the item's own id (`r0-17`), which hydo-drive already makes unique per write. A
resource without `idempotency header` keeps its key in the body: the write's body holds the
item's id in a field, such as `"eventId":"{id}"`, and a retry sends the same body.

`hydo onboard --auto --retries` writes the lines for each HTTP resource whose write is a `POST`
with a key. It looks for the key in this order:

1. A header that the app reads: a string `Idempotency-Key` or `X-Idempotency-Key` (any case) in
   the app's OpenAPI files or source files, or Django's name of it, `HTTP_X_IDEMPOTENCY_KEY`. The
   spelling that occurs most often wins. Pretix's `src/pretix/api/middleware.py` gives
   `X-Idempotency-Key`, Svix's `core/idempotency.rs` gives `idempotency-key`, and Formance
   Ledger's `internal/api/v1/utils.go` gives `Idempotency-Key`.
2. A field of the write's body that holds the item's id and whose name says it is a key: `id`,
   `uid`, `uuid`, `eventId`, `event_id`, `idempotency_key`, `external_id`, `transaction_id`,
   `reference`, `request_id` or a deduplication id. The generator's Meilisearch resource writes
   `{"id":"{id}"}`, the document's primary key.

A body key also gets `dup 409`. A second create of a unique id conflicts, and HTTP's answer for a
conflict is 409. Svix documents its 409 to an `eventId` that exists in this way, with the body
`{"code":"conflict","detail":"A conflict has occurred"}`.

A `POST` without a key gets no lines, and the generator says so for the resource. Its client
would make a second record on purpose, so a retry would only find what the API never promised.
A `PUT` to a path that names the item is safe to repeat by its method, and gets no lines either.

## When to retry

The retries run at the start of `hydo-drive readback`, the `final:` command of the messages
check. hydo runs it after the faults end, and in the recovery boot after a power cut. That is
the moment when a client that lost an answer sends its request again.

The read-back sends again:

- every write whose outcome is unknown. Its first try got no answer, a timeout, a cut
  connection, or a 5xx. Or its first answer was 408, 425, 429, or a 409 without the word
  `already`.
- every `<every>`-th acknowledged write, chosen by the hash of the item's id, so a replay
  chooses the same items. Such a retry must get the first answer again and make no second effect.

A write of a resource with `retry` is unknown from the moment it starts (hydo-drive writes the
outcome line before the request). A command that its time limit stops is retried too.

Each item gets one send at a time, up to eight items at once. A retry whose answer says "later"
is sent again every two seconds until the window ends. A retry that ends with a 2xx, a
duplicate answer or a refusal is not sent again.

## How to judge

Each item's retries are one `send` record of the messages history `drive`, with the item's own
id. The guide calls this a retry of the same intent (`hydo guide messages`). The record's
completion is `ok` for a 2xx or a duplicate answer, `fail` for a refusal, and `info` for no
final answer. A retry that hydo-drive records as `ok` adds the item to `$HYDO_OUTCOMES` as
acknowledged, so the read-back reads it back like any acknowledged write.

hydo-drive classifies the last answer of each item's retries:

| last answer | what it is | judged |
|---|---|---|
| 2xx | the first answer replayed, or the effect made now | acknowledged; the read-back judges the effect |
| a `dup` status, or a 4xx whose body says "already" or "duplicate" | the effect is already there | acknowledged; the read-back judges the effect |
| another 3xx or 4xx | a refusal | correct only when the item has no effect |
| a 5xx when the window ends | the key fails for good | wrong: no correct answer within the window |
| 408, 409, 425, or 429 when the window ends | still "later" | wrong: no answer within the window |
| no HTTP answer when the window ends | the service does not serve | not judged |

The assertion `drive.<resource>.retry_answers` (type `always_or_unreachable`) holds when every
judged retry is correct. A violation names up to five items with their last answer, for example:

```text
r0-2 (a write without a clear answer) answered 409 {"detail": "Concurrent request with idempotency key."} to each of 3 retries with the same key for 3 s after the faults
```

A 5xx that lasts the whole window is no correct answer either. The first measurement judged it by
the item's effects, as a failure that the key replays. So it missed Svix's keys that answered 500
for 60 s after Redis came back, while new keys worked.

The 409 rule follows the IETF draft on the `Idempotency-Key` header
(draft-ietf-httpapi-idempotency-key-header): 409 means that the first request is still in
progress, and a client sends the request again later. A 409 that still holds when the window
ends is a key that stays locked.

A duplicate answer acknowledges the write only when the read-back can find the item by it: by the
client's id (`sid client`), or by a system id in the answer. Otherwise the item stays unknown, and
the read-back judges it as an unknown write.

## How it composes with the other checks

The retry tester adds one judgment and feeds two existing claims of the messages check
(`hydo guide messages`):

- `acked_outcome` with `effect: recorded` judges every acknowledged write, also the writes that
  a retry acknowledged. A duplicate answer whose effect is missing breaks it. For example, Svix's 409
  says that the message exists, and the message has no delivery attempt.
- `effects: at-most-one` (Milestone 431) judges each id's count of effects, which the read-back
  writes as `f=<count>` for a resource with `retry`. The count comes from the `effects` line, else
  from the item's read: 1 when the read finds the item, 0 when it does not. An API that ignores
  the key and makes a second order breaks it with `f=2`.

`hydo onboard --auto --retries` adds `effects: at-most-one` to the check's claims when the plan
has a `retry` line. Without a `retry` line, nothing changes: the read-back writes `f=1` and `f=0`
as before, and no assertion is added.

## Fingerprints and the epoch

The tester runs only for a resource with a `retry` line, and no recorded plan has one. The
generator writes the lines only with `--retries`. So no recorded fingerprint moves at the epoch 11.

Two changes wait for the next epoch:

- `hydo_image::EpochDefaults::drive_retries` makes the lines the generator's default from the
  epoch 12. A folder that `--auto` writes then has more requests in its runs, so its values move.
- hydo-drive's bytes changed, and the releases pin them (`docs/BUILD-PINS.md`, "hydo-drive"). The
  re-pin moves the values of every image that holds hydo-drive, as each hydo-drive change before
  did.

## The measurement

The variants `hydo/onboard/examples/<app>/retries/hydo` run four examples without their
hand-written clients. hydo-drive writes through each app's API with the retry lines:

- Pretix: orders with `X-Idempotency-Key`, counted by the orders of the item's email address.
- Svix: messages with their `eventId` and `idempotency-key`, read by their delivery attempts.
- Formance Ledger: transactions with `Idempotency-Key`, counted by the input volume of the
  item's own account. Its idempotency keys have a unique index per ledger in its log table
  (`internal/storage/bucket/migrations/8-ik-ledger-unique-index/up.sql`).
- Meilisearch: documents whose primary key is the item's id, as `--auto` writes the plan.

Pretix and Svix have the bugs that the first section names. Formance Ledger and Meilisearch
handle retries correctly, and measure the false alarms.

All runs used GitHub's KVM runners (Intel Xeon Platinum 8573C, 4 vCPUs), with hydo and hydo-drive
built from the branch (workflow run 52710493197). Each job ran its schedules twice, then the
base: the same plan without the retry lines, built again. An exploration ran 40 seeds of the
process strategy without shrinks, on 2 workers.

| app | finds with the tester | the same schedules without it | false alarms | exploration of 40 seeds |
|---|---|---|---|---|
| Pretix | 2 of 5 schedules with faults, among them the example's minimal one: keys that answer 409 to 31 retries for 60 s, without their order | all 4 OK | none | 10 failed, each `retry_answers`: keys that answer 409 "Concurrent request with idempotency key." to 30 or 31 retries for 60 s |
| Svix | 4 of 4 schedules with faults: keys that answer 500 to every retry for 60 s, while new keys work | all 3 OK | none | 26 failed: 19 `retry_answers` (keys that answer 500), 12 `acked-outcome` (some runs have both) |
| Formance Ledger | none: every retry answered 200, also the 11 unknown writes of the pause and the network loss | all 3 OK | none in 6 schedules | 0 failed |
| Meilisearch | none: every retry answered 202 | all 3 OK | none in 5 schedules | 0 failed |

Pretix's exploration reproduces the bug of its example without the example's client. In 4 of
the 10 failed runs no power cut came. Some keys have their order (1 effect), and some have none
(0 effects), as `native/probe.sh` showed with curl. Without the tester, the plan sends each order
once, and no check asks the key again.

Svix's keys that answer 500 match its example's `native/probe.sh`: after Redis came back, the
same key answered 500. The exploration's 12 failures of `acked-outcome` come from the plan's read
of the delivery attempts, not from the retries. Each of them had a clock step of a day or more,
back or forward, or a power cut. Svix schedules its attempts by the wall clock, and its example
names the power cuts that break Redis's append-only file.

Replays: every schedule gave the same fingerprint both times (6 of Pretix's, 5 of Svix's, 6 of
Formance Ledger's and 5 of Meilisearch's). Each failure of an exploration that the explorer ran
again failed the same way: 4 of Pretix's and 8 of Svix's.

The cost of a run in the host's seconds and in the client's requests. Each cell gives the value
without the tester first, then with it:

| app, schedule | seconds | requests |
|---|---|---|
| Meilisearch, no fault | 3.4 and 3.6 | 46 and 57 |
| Formance Ledger, no fault | 5.8 and 7.0 | 58 and 72 |
| Formance Ledger, a kill of the ledger | 6.6 and 7.4 | 58 and 72 |
| Svix, no fault | 6.7 and 6.6 | 20 and 25 |
| Svix, a pause of Redis | 11.2 and 14.6 | 20 and 26 |
| Svix, a kill of Redis | 16.6 and 20.1 | 20 and 36 |

The retries of every fourth acknowledged write add about a quarter of the requests. A key that never
answers adds the 60 s window of guest time to the read-back.

`hydo onboard --auto --retries` in a fresh clone of Meilisearch v1.57.0 wrote the plan of
`examples/meilisearch/retries` and the claim, and its run without faults passed: 33 writes, 8
retries, `one-effect` held for 33 ids. In a fresh clone of Pretix v2026.10.2 it wrote no resource
for Pretix's API: its route scan guessed `POST /cart/add` of the shop's pages, which the plan
leaves out. So Pretix's variant has its resource written by hand.


## What stays open

Open item 325 of `docs/OPEN-ITEMS.md` has the list. In short:

- `--auto` reaches neither Pretix's nor Svix's API by itself, so their variants have resources
  written by hand.
- The generator writes no `effects` line, so a second record of a key whose read goes by the
  system id is not counted.
- An API that replays a 5xx for a key by design is reported as a key that fails for good.
- The tester sends its retries after the faults only, with the same key. A client that retries
  during the faults, or with a new key, is not modelled.
- The default at the epoch 12 and hydo-drive's re-pin wait for the lead's pass.
