# Onboarding without a client: `hydo onboard --auto`

This page says why hydo writes a first client by itself, what that client does, and what it
reached on four systems. The reference of the plan file is the section "A client without code"
of `hydo/onboard/MANIFEST.md`, and the how-to is `hydo guide workflow`, "Onboarding without a
client". The work is Milestone 402 (tentative number).

## The evidence

`docs/design/time-to-first-bug.md` (Milestone 385) timed 47 onboardings:

- An agent wrote a client of about 1,200 lines (median 1,229) for each project.
- The first clean run came after a median of 23 minutes in 9 records that time it from the
  start, and 68 minutes in 16 phase tables.
- The import, the build and the runs took seconds to minutes. The client, the read-back and the
  checks' own mistakes took the rest.

The same page sorted the 61 bugs that the generic checks of `docs/design/findings-ledger.md`
catch by the workload that each bug needed. 18 of the 105 bugs need only plain HTTP writes, and
37 need plain writes through HTTP or a common protocol. The generic checks are these:

- a read-back of every acknowledged write with its final outcome (`acked_outcome`);
- every replica compared with its primary after the heal;
- an `eventually_` check that the system serves writes after the heal;
- the error-log scan.

So the client that `--auto` writes does four things:

- It writes items of its own, each with a new id.
- It records each write and its outcome.
- It reads every acknowledged item back at the end, also after a power cut.
- It compares replicas with their primary.

It needs no business rule. It takes the acknowledgement that the system documents. A store that
syncs each write acknowledges with the write's answer, and a store whose promise is a snapshot
acknowledges with the answer of `SAVE`.

## The parts

- `hydo-drive` (`hydo/crates/hydo-drive`): one static guest program, without dependencies
  outside the standard library, driven by the plan `hydo/workload/helper_drive.conf`. It speaks
  RESP and HTTP/1.1. It writes each item as a `send` of the messages history `drive`, and its
  read-back writes `status` records, so the claim `acked_outcome: {effect: recorded}` judges
  each item. `hydo-build` stages it only into an image whose commands name it.
- The generator (`hydo/crates/hydo-cli/src/autogen.rs`) chooses a resource of the plan for each
  service. The sources are the image (a Redis-compatible store or Meilisearch), the
  repository's OpenAPI description, and the routes that `hydo rules scan --kind writes` lists.
  It writes the composer's commands and checks, and replaces the import's placeholders in
  `hydo.yaml`.
- Milestone 427 (tentative number) added drivers. `hydo-drive` also speaks NATS with
  JetStream, S3 with signature version 4, and Kafka's protocol (Produce v3 and Fetch v4), and its
  HTTP driver signs in, uploads multipart forms, and reads in a chain. A SQL database gets
  `hydo sql-gen`'s workloads `set` and `bank` for `hydo-sql`. The generator knows Directus,
  Paperless-ngx, Immich, n8n and Mattermost by their images, with their sign-in.
- Milestone 429 (tentative number) added the operations that four findings of hand-written
  clients needed, each in a general form:
  - the read of a collection's list and its count (Directus's stale lists);
  - partial updates of a parent while children are written, and the parent's count against its
    children (Mattermost's message counts);
  - jobs that the API answers before they end, followed to their end (n8n's executions);
  - the losses that a system documents for its settings, reported as known findings (Kafka's
    power cut).

  A `keep` line gives a later line the id that a setup request made. MANIFEST.md, "Lists,
  partial updates, jobs, and documented losses", has the lines.
- Milestone 432 (tentative number) reached two web apps whose routes the scan did not read.
  The scan reads Ruby on Rails's routes files, and a Rails route's body holds what its controller
  permits. Mastodon is known by its image: a first command makes a user with the plan's token
  through `rails runner`, and the items are replies to one thread, whose `replies_count` is
  compared with its replies. Strapi is known by its `package.json`: the plan reads its content
  types from the repository and writes through the admin's content manager and upload route.
  `--auto` also adds a tmpfs for a folder that the image's build gives to the service's user.
- Milestone 437 (tentative number) closed the gaps of four apps' own Compose files (open item
  239). The scan reads the prefix of Rocket's `mount`, and it ranks settings, first-start pages,
  credentials and a model's computations after the data routes. A guessed route, or an OpenAPI
  operation that needs a credential, is a comment of the plan when other resources are there,
  because its refused trial write stopped the run of all of them. Vaultwarden is known by its
  image, and `hydo-drive` signs in with a form. The import fills in what each project's guide
  has a person do: the example `.env`, a test secret, a first-start setting, a PostgreSQL
  without a password. A service that waits for another may run its migrations past its
  `ready_timeout` while its output grows, and a run whose service wrote to its read-only root
  gets a tmpfs there and runs once more.
- Milestone 479 (tentative number) made the run without faults pass on apps that `--auto` had
  never seen, by causes that many apps share (open item 277). The import gives a placeholder
  or required secret a test value in its documented form. A failed run gets a tmpfs per
  service, `writable: overlay` after a system write or an exit without a named cause, a secret
  that the log refuses, and more RAM after an out-of-memory error. The plan signs in as the
  Compose file's administrator and reads Swagger 2.0, and the scan reads Next.js and NestJS's
  global prefix.
- Milestone 493 (tentative number) made the app's own API a step of the plan when the app needs
  a first user before any write works (open item 279). The sources are a setup or sign-up
  operation of the description, such a route of the scan, and a default account of the README.
  The plan has one sign-in per source, each after the request that makes its user, and
  `hydo-drive init` keeps the first that works. The bodies come from the code that validates them,
  a NestJS class or a zod object. The trial write prefers a collection whose item the API reads
  back, also by a `POST` with the id in its body.
- Milestone 496 (tentative number) made the first user's request work when it needs a value
  from another request (open item 288). Metabase's setup takes a token of its public settings,
  which the plan reads first and keeps. The trial write takes the collection that looks most
  like the app's main item, by its routes and the README, and makes an item that it names first
  (Docmost's page names its space). A service that switches from root to another user in its
  entrypoint gets its empty data folders given to that user.
- Milestone 501 (tentative number) made the items that live inside other items (open item
  288). A create under another item's path (Vikunja's `PUT /projects/{id}/tasks`) gets its
  parents from `setup` lines with `keep`, and the path takes their ids. A required field that
  names another item does the same. The item that the README names scores higher than the item that
  holds it, so Vikunja's plan writes tasks. The route scan lists `GET` routes on request, so a
  setup body's token is read first without an OpenAPI description. `hydo build --check` follows
  the entrypoint through an init (`tini`) and two levels of scripts to a user switch.
- Milestone 503 (tentative number) found why five of six passing plans of Milestone 499 wrote
  only through their database. The plan now signs in where the app gives a way without a person:
  - an account whose sign-up answers a token that the sign-in takes (Ghostfolio);
  - a first administrator that the Compose file leaves in comments (Planka);
  - a sign-in that asks for a step first, with a pending token (Planka's terms);
  - an OpenAPI description in the code's `@swagger` comments (Planka);
  - NestJS's URI versions (Ghostfolio's `/api/v1`).

  The other causes need a person or a program inside the app: an API key that a web page makes
  (Healthchecks), an administrator and a token that a command makes (Snipe-IT), a sign-up by a
  web form with readings that have no id (Wakapi), and an address that a mail confirms
  (Documenso).
- `hydo onboard --auto` runs the import, the generator, the image fetch, the build, one run
  without faults, and an exploration of 20 seeds of the process strategy without shrinks. Each
  step prints its time, and a step that needs a person stops with one line.

## The proofs

hvx on the bare-metal machine ran every proof, with this branch's `hydo`, `hydo-hvx` and
`hydo-build` over the 0.8.0 Linux release, and `hydo-drive` `26134562…` (the Valkey proof ran
the build before it, `0439bf2b…`, which differs only in the HTTP readiness probe). Each folder
held only the example's own Compose file. The images were built at the fingerprint epoch 7.
Each directed schedule ran twice and gave one fingerprint both times.

| system | first clean run (from the start of `--auto`) | first exploration | known findings reached |
|---|---|---|---|
| Dragonfly 2.1.0, a primary and two replicas | 149 s (build 99 s, run 48 s) | 10 of 20 failed, 4.5 minutes in all | finding 1 and finding 2 |
| Valkey 9.1.3, a primary and two replicas | 59 s (build 24 s, run 34 s) | 1 of 20 failed, 102 s in all | finding 1 |
| Meilisearch v1.57.0 | 140 s (fetch, build 91 s, run 45 s) | 6 of 20 failed, 193 s in all | finding 2 |
| ntfy (a stranger) | 37 s after two edits by hand | 12 of 20 failed; with its cache file, 2 of 20 | a new candidate |

The hand-written clients of the three examples are 1,137 to 1,263 lines of source, besides
their workload commands and checks.

**Dragonfly.** The plan gives the primary `ack save`, because the command line syncs nothing.
The blind exploration's 10 failures were all `writes.acked-outcome`. Seeds 4, 13 and 19 had
no power cut: a backward clock step followed by a kill of the primary lost writes that `SAVE`
had acknowledged. That is the example's finding 1, a restart that loads the snapshot with the
latest file time. The other 7 had a power cut, and that is finding 2, snapshots that `SAVE`
acknowledged and that a power cut loses (dragonfly#8646). Directed runs on the image:

| schedule | verdict | fingerprint |
|---|---|---|
| `disk=none \| run T=8:-18 K=df1@12+1` | 6 of 32 acknowledged writes lost | `0b95a16ac8118d90` |
| `disk=none \| run K=df1@12+1` | OK | `6edcb5f296904841` |
| `disk=cut \| run C=12` | 20 of 20 lost | `2042d241d7486da8` |

`T=8:-18` is the clock step of the example's shrunk regression.

**Valkey.** `appendfsync always` gives `ack reply`. The one blind failure, seed 7 (`P=valkey3@18+2
T=7:-2592000`), broke `drive_replicas`: a replica lacked every item after the heal. That is
finding 1, a backward clock step that delays a full sync by its size. The example's two
regressions on the generated image:

| schedule | verdict | fingerprint |
|---|---|---|
| `disk=none \| run K=valkey3@2+3 T=10:-300` | `drive_replicas` broken: 33 of 33 items missing on a replica after 60 s | `5368cce930a1260b` |
| `disk=none \| run K=valkey3@2+3` | OK | `e2f07c9c0a64b8f9` |

**Meilisearch.** The plan's resource is the documents API, read back by id. The 6 blind
failures all had a power cut and lost acknowledged additions. `disk=cut | run C=20` lost the
last one (`e0ec70fd6ce4803c`), and `K=meilisearch@15+2` passed (`893e3fb9465d0d4a`). A copy of
the folder with a diagnostic check listed the tasks after the cut. The lost addition's task had
`succeeded` with `receivedDocuments: 1` and `indexedDocuments: 0`. That is finding 2, the
payload of an enqueued addition that a power cut empties.

**ntfy, a stranger.** ntfy (binwiederhier/ntfy at `f2a23b1`, 36,000 stars) is a notification
server with an HTTP API and a Compose file of one service. hydo had never onboarded it. `--auto`
stopped twice with one line each:

1. The plan named no resource, because ntfy routes with regular expressions, which the write scan
   does not read. A person added five lines: `resource r0 http 10.89.0.11:80`, `service ntfy`,
   `write PUT /hydo {v}`, `sid json id`, and `read /hydo/json?poll=1&since=all`.
2. The run without faults stopped with the diagnosis `chpst: unknown user/group UID:GID`. The
   Compose file's `user: UID:GID` is a placeholder for the reader, and the import kept it. A person
   deleted the line.

The clean run then passed 37 s after the start. The Compose file sets no cache file, so ntfy keeps
messages in memory, and every kill or power cut of the first exploration lost them: 12 of 20
schedules, as ntfy's documentation says. With `NTFY_CACHE_FILE` set (a third edit, the documented
durable setting), 2 of 20 schedules failed. Both had a power cut, and each lost the last
acknowledged message (seeds 12 and 20). ntfy writes each message into its SQLite cache before it
answers. mattn/go-sqlite3 sets `PRAGMA synchronous = NORMAL` on every connection, and ntfy sets no
journal mode, so the cache runs in SQLite's rollback mode with `NORMAL`. The likely cause is that
the last commit is not on the disk when ntfy answers. This was read from the code, not traced in
a run, and nothing was posted.

**Milestone 429 (tentative number).** With the new operations, `--auto` from the Compose file
alone reached n8n's finding (webhook executions left `running` after a kill of PostgreSQL) about
10 minutes after the start, in 2 of 20 schedules. It reached Mattermost's lost channel counts in
all 20, the first after about 7 minutes; a copy without the header changes held the count in the
same schedules. Kafka's 7 failures were all its documented loss after a power cut, reported as
known. Directus's stale lists were not reached. `docs/HISTORY.md`, Milestone 429, has the
measurement.

## What it did not reach, and why

- Garnet: its Compose file starts the nodes with a script, and the client forms the cluster.
  `hydo-drive` has no cluster commands, so the plan writes to one node, and the example's own
  findings need the cluster. It did not run.
- Meilisearch's findings 1 and 4 need index swaps and index creations and deletions. The client
  only adds documents.
- Finding 3 of Dragonfly and the Lua bugs need `EVAL`. The client sends no script.
- The 11 rows of a domain sequence and the 10 rows of an operator's action in the time-to-first-bug
  page need the project's own workload.
- Protocols without a driver: AMQP, NSQ and etcd. NATS, Kafka, S3 and SQL have drivers since
  Milestone 427 (open item 229 has what they lack).
- Directus's stale lists after Redis starts again from its snapshot, and Kafka's transaction
  left open (open item 231).

## Sources

- `docs/design/time-to-first-bug.md`, "Change A: onboarding without code" and "A generated client
  and the generic checks from the import".
- `docs/design/findings-ledger.md` and `findings-ledger.csv`.
- The examples' RESULTS.md pages of Dragonfly, Valkey and Meilisearch.
- mattn/go-sqlite3, `sqlite3.go`, the default `synchronousMode := "NORMAL"`.
