# Promise mining: checks that hydo proposes from an app's own declarations

Status: first version (Milestone 560, tentative number). `hydo rules propose` and its part of
`hydo onboard --auto` are built. The measurements are below and in `docs/HISTORY.md`,
Milestone 560.

## The problem

A check is a statement about the system's state that must hold after every run. In every bug
campaign since campaign Y, the checks that found real bugs were written by hand:

- EverShop: the stock never goes below zero, and the store accepts no more orders than its stock.
- Kimai: a user has at most as many running timers as the setting `hard_limit` allows.
- QloApps: a room is booked once for a night.
- Indico and OpnForm: a form takes no more registrations or submissions than its limit.
- Misskey: a user has one vote in a single-choice poll.
- Zipline and Papra: an uploaded file has the size that its row says.
- Pretix: a retry with the same idempotency key gets the first answer.

`hydo onboard --auto` checked only that acknowledged writes read back. None of these bugs breaks
that check, so `--auto` found none of them.

Each of these promises is visible in the app's own declarations. The table has a column named
`qty`, `registration_limit` or `max_submissions_count`. A unique key allows one vote per choice
beside a flag named `multiple`. A setting is named `timesheet.active_entries.hard_limit` with a
default of 1. The app keeps the promise in its code, so a concurrent request or a fault can
break it. The database does not keep it, because no constraint states it.

## The method

Promise mining has three steps: read the declarations, apply rules, and write checks.

### Read the declarations into one schema model

The model holds tables, columns (type, nullability, default, `UNSIGNED`), primary keys, unique
keys with the predicate of a partial index, foreign keys, and `CHECK` constraints. Four front
ends fill it, each from text, without running the app:

| source | what it reads | example |
|---|---|---|
| SQL files | `CREATE TABLE`, `ALTER TABLE` (add, drop, rename, change, modify), `CREATE UNIQUE INDEX ... WHERE`, `DROP TABLE`, `RENAME TABLE` | Zipline's `drizzle/*/migration.sql`, Synapse's schema files |
| SQL inside code | the same statements inside the strings of migrations in any language, with a table prefix that the code adds (`"._DB_PREFIX_."orders`) | EverShop's and Misskey's JavaScript, Kimai's Doctrine migrations, QloApps' PHP |
| Laravel migrations | `Schema::create` and `Schema::table` with a `Blueprint`, only in `up()` | OpnForm, Hi Events |
| Django and SQLAlchemy models | fields, foreign keys, `unique_together`, `UniqueConstraint`, `Index(..., unique=True, postgresql_where=...)`, `__table_args__` schemas | Pretix (Django), Indico and Mealie (SQLAlchemy) |

The scan reads files in the order of their names, with numbers compared by value, so
`Version-1.0.10` comes after `Version-1.0.9`. A migration's `down()` part is left out, because a
fresh install never runs it. The scan skips tests, examples, fixtures, seeds, and documentation.
It also skips folders named `upgrade`, whose scripts bring an old install up to date: a fresh
install's statements already hold the current tables. Two more rules keep the order right:

- A file of another dialect's schema than the database's is left out, such as
  `Schema/Mssql.php` beside `Schema/Postgres.php`.
- A file of versions written as functions, newest first (`function version_119` down to
  `function version_1`), is read in the order of the versions. A rename then comes after the
  table's creation.

Two more sources feed the rules:

- The app's code lines that compare a column with a value or a count, for example OpnForm's
  `$this->max_submissions_count <= $this->submissions_count`. A camelCase property counts as the
  same column. A line of a template, a view or a front-end component does not count, because it
  shows a value and enforces nothing.
- The settings that limit open rows, with their defaults: a key that holds a word such as
  `active` or `running` and a word such as `limit` or `max`. Its default comes from the lines
  near its last part, for example Kimai's `->integerNode('hard_limit')->defaultValue(1)`.

### Apply rules that know no domain

Each rule reads the shape of the tables, not the domain of the app:

| rule | the shape | the check's query returns |
|---|---|---|
| `not_negative` | an integer column named as stock (`stock`, `qty`, `quantity`, `available`, `remaining`, `seats_left`), in a table of a thing that is sold or booked | the rows below zero |
| `child_limit` | an integer column named as a limit of something (`max_<rows>`, `<rows>_limit`), and a table of those rows that refers to it | the parents with more live rows than their limit |
| `row_limit` | a counter (`views`, `uses`, `redeemed`, `sold`) beside its maximum (`max_views`, `max_usages`) in one row | the rows past their maximum |
| `no_overlap` | a time range (`date_from`/`date_to`, `check_in`/`check_out`, `starts_at`/`ends_at`), a bookable resource (`id_room`, `seat_id`, `provider_id`), and a party (an order, a customer, a user) | two live bookings of one resource whose ranges overlap |
| `single_choice` | a unique key `(owner, parent, choice)` and the parent's boolean flag `multiple` | the owners with two rows for one parent whose flag is off |
| `open_limit` | a start, a nullable end, an owner, and a setting that limits open rows | the owners with more open rows than the setting |
| `file_size` | a size column and a key or path column of a table of files, and an app service with a folder on the data disk | the rows whose file has another size, or no file |
| `idempotency_lock` | an idempotency key column and a nullable lock column | the records that stay locked |

A check counts only the live rows of a table. The rule takes the predicate of the app's own
partial unique index when the table has one. For Indico it is `NOT is_deleted AND (state NOT IN
(3, 4))`, which leaves out rejected and withdrawn registrations. Otherwise the rule leaves out these
rows:

- a row with a `deleted_at` or `cancelled_at` value;
- a row whose flag says `is_deleted`, `is_cancelled`, `is_refunded`, or `is_back_order`;
- a row whose text status says draft, partial, cancelled, rejected, withdrawn, refunded,
  deleted, expired, failed, or void.

### Avoid proposals that the app does not make

A wrong proposal costs a person's time, and in `--auto` it fails a run. These guards keep them
out:

- A promise that the database enforces is not proposed: a `CHECK` on the column, an `UNSIGNED`
  column, or a unique key that already covers it. Checking it finds only storage corruption,
  which hydo's disk faults already show as failed recoveries.
- A quantity in a table of movements, logs, history, adjustments, or statistics may be
  negative, and is left out. So is a `qty` of an order line or a cart, which no sale takes from.
- A table with a column about back orders or overselling (`out_of_stock`, `allow_backorder`)
  may sell below zero, so its quantity stays a `low` proposal.
- A limit that does not say what it counts (`capacity`, `limit`, `max` alone) stays `low`. A
  limit of a length, a size, a time, a price, or a rate (`max_length`, `max_per_order`) is no
  count of rows.
- A column of who changed a row (`deleted_by`, `updated_by`) is no owner of it.
- A booking table of carts, drafts, holds, quotes, prices, rules, or dates of closed rooms is no
  booking.
- The folders of a database, a cache, or a broker hold no file that an app's row names.

Each proposal has a confidence. `high` means that a setting states the limit and its default.
`medium` means that the app's code compares the column, or that the shape states the promise by
itself (`single_choice`, `file_size`, `idempotency_lock`). `low` means that only the names
suggest it.

A check whose table or column is not in the database does not fit the app. The check then says
so and holds, so that a wrong proposal is no failure of the app. It names the command that
drops it.

### Write the checks

The checks connect as the folder's `hydo.yaml` says:

1. The endpoint of `workload/helper_sql.conf`, when the folder has one.
2. Else the database service of `hydo.yaml`, through hydo-sql. The command then writes a
   `helper_sql.conf` without workloads, which names only the endpoint.
3. Else a database inside an app's service (QloApps runs MySQL in its app container). The check
   runs the database's own client in that service through `hydo-oci`.

A table prefix that the code adds comes from `--table-prefix`, a service's variable whose name
holds `PREFIX`, or the default that the code assigns to a name with `prefix` (QloApps' `qlo_`).

Each check is an `eventually_` check of `hydo/checks/` with `within=120 after=commands`. It may
take 120 s after the faults to come true. A database that a fault left recovering answers within
that time. A request that still ends releases its lock. A broken promise holds for the whole
time, so the check reports it.

hydo-sql is not changed: its bytes are in the recorded images of the SQL examples. The checks use
its `none` and `read sql` commands and the guest's busybox.

### How a person sees, accepts, and drops a proposal

- `hydo rules propose [DIR]` prints each proposal: its plain statement, its confidence, its
  evidence with file and line, the rows it counts, and its query.
- `--write` writes `hydo/promises.yaml`, every proposal in the candidates format of
  `hydo rules check`. It also writes the checks of confidence `medium` and `high` (`--all`
  writes the `low` ones too).
- `hydo rules check hydo/promises.yaml --mutate` validates the proposals on runs without faults
  (`docs/design/rule-suggestion.md`). Each proposal of `not_negative`, `child_limit`, and
  `row_limit` has a planted change of the data that must break it.
- `hydo rules propose --drop <id>` drops a proposal for good. It lists the id under `dropped:` in
  `hydo/promises.yaml` and deletes its check, and later runs of the command do not propose it
  again.
- `hydo onboard --auto` writes the same files with its plan and names each check in one line.

## The measurements

The scan ran on the source of each app at the tag of its example. Each proposal was then judged
by reading the app's code. A proposal is a hit when it states a hand-written check of the
example. It is plausible when the app makes that promise but the example did not check it. It is
noise when it is true but says nothing about the app's behaviour, and wrong when the app does not
make it.

### Recall on the nine examples

The nine examples have 13 hand-written checks of a promise in the app's data. The checks that
an acknowledged write reads back are left out, because `--auto` already writes them. Promise
mining proposed 9 of the 13 (69%):

| example | hand-written check | proposed as | confidence |
|---|---|---|---|
| EverShop | the stock never goes below zero, so no more orders than the stock | `not_negative` of `product_inventory.qty`, where `manage_stock` is on | medium |
| Kimai | at most `hard_limit` running timers per user | `open_limit` of `kimai2_timesheet`, with the setting's default 1 | high |
| QloApps | a room is booked once for a night | `no_overlap` of `htl_booking_detail.id_room`, without back orders | medium |
| QloApps | a night holds no more bookings than the room type has rooms | not proposed | |
| Indico | no more registrations than the form's limit | `child_limit` of `forms.registration_limit`, with the partial index's predicate | medium |
| OpnForm | no more submissions than the form's limit | `child_limit` of `forms.max_submissions_count`, without partial submissions | medium |
| Misskey | one vote per user in a single-choice poll | `single_choice` of `poll_vote` and `poll.multiple` | medium |
| Misskey | a poll counts no more votes than voters | not proposed | |
| Zipline | an uploaded file has the size that its row says | `file_size` of `File.size` and `File.name` | medium |
| Papra | an uploaded document has the size that its row says | `file_size` of `documents.original_size`, not run: the database is a SQLite file | medium |
| Pretix | the quota is not oversold | not proposed | |
| Pretix | one key makes one order | not proposed | |
| Pretix | no key stays locked after the faults | `idempotency_lock` of `pretixapi_apicall.locked` | medium |

The four misses have one cause each:

- The QloApps and Pretix quotas count rows through a second table (the rooms of a room type,
  the items of a quota). The rules join only a row with the rows that refer to it.
- Misskey keeps its counts in an array column (`poll.votes`), which no rule reads.
- One order per key needs a workload that retries with the same key, not a check alone.

### The checks on the examples' failing schedules and their contrasts

Each example's folder ran on GitHub's KVM runners with the published hydo 0.16.0, with only
the proposed checks in `hydo/checks/` (`hydo rules propose --write --all`). The contrast is the
example's own one: its `serial/` variant, its `durable/` variant, or the run without faults.

| example | schedule | the proposed check | fingerprint |
|---|---|---|---|
| EverShop | `disk=none dseed=1 \| run` | VIOLATION, 1 product below zero | `678ea29c2e9f3e86` |
| EverShop, `serial/` | `disk=none dseed=1 \| run` | OK | `7362b3875b03936c` |
| Kimai | `disk=none dseed=0 \| run N=sqldb-kimai@10-11:delay,20ms,reorder,18% W=ca251a75,p3,q3,r150` | VIOLATION, 1 user over the limit | `d15f16aa7eeaf402` |
| Kimai | `disk=none dseed=1 \| run` | OK | `bfac3ad086faf53f` |
| Kimai, `serial/` | `disk=none dseed=0 \| run` | OK | `4fca3693d96a5bbb` |
| QloApps | `disk=none dseed=1 \| run` | VIOLATION, 248 pairs of overlapping bookings of one room | `057e737a638fce5e` |
| QloApps, `serial/` | `disk=none dseed=1 \| run` | OK | `ef0b7dd894820746` |
| Indico | `disk=none dseed=1 \| run` | VIOLATION, 20 forms over their limit | `fff33073611d8922` |
| Indico, `serial/` | `disk=none dseed=1 \| run` | OK | `c488da598f25aeff` |
| OpnForm | `disk=none dseed=1 \| run` | VIOLATION, 1 form over its limit | `7e3e39edca0a5caa` |
| OpnForm, `durable/` | `disk=none dseed=1 \| run` | OK | `5f9250e3470c29d0` |
| Misskey | `disk=none dseed=1 \| run` | VIOLATION, 51 pairs of a user and a single-choice poll with two votes | `2902cee40386601d` |
| Misskey, `serial/` | `disk=none dseed=1 \| run` | OK | `442e5532427a4b1a` |
| Zipline | `disk=cut \| run C=9` | VIOLATION, 15 of 16 files with 0 bytes | `a8dd98689af24b29` |
| Zipline | `disk=none \| run` | OK | `43b31863cd2818b2` |
| Pretix | `disk=none dseed=0 \| run N=pretix-*@17-20:loss,57% W=5764a73c,p1,q2,r300` | VIOLATION, 1 key locked | `4c71f95b99f076e1` |
| Pretix | `disk=none dseed=1 \| run` | OK | `89d781b946619ac9` |
| Hi Events (passed its campaign) | `disk=none dseed=1 \| run` | OK, both proposals held | `a0110d2906ac327b` |
| Kanboard (passed its campaign) | `disk=none dseed=1 \| run` | OK, its 3 proposals held; the file checks found 0 rows, because the workload uploads no file | `a7a03f79b95e210e` |

Every runnable hit failed the run with a VIOLATION of its own check on the example's failing
schedule, and held on the contrast. Each fingerprint is of one run. A fingerprint differs from the
example's recorded one, because the image holds other checks.

### Precision

On the nine examples the scan made 15 proposals. 9 are the hits of the table. 4 are plausible: the
app makes the promise in its code, but the example does not exercise it. These are Indico's
survey submission limit and Zipline's three counters of views and uses beside their maximums. 1
is noise: a hotel never sells from the `product_attribute.quantity` of QloApps. 1 is wrong:
the `product.quantity` of QloApps may go below zero when the product allows orders out of stock, and
it is the one proposal of confidence `low`. Of the 14 proposals of confidence `medium` and
`high`, which `--auto` writes as checks, 13 state a promise of the app.

### False alarms on apps that passed their campaigns

The scan ran on nine apps whose campaigns found no bug in their data, and on `Easy!Appointments`:

| app | tables read | proposals |
|---|---|---|
| Etherpad | 0 (its key-value store lives in a library) | 0 |
| Synapse | 181 | 0 |
| pg-boss | 10 | 0 |
| KurrentDB, LavinMQ | 0 (no SQL database) | 0 |
| Listmonk | 16 | 0 |
| Mealie | 57 | 0 |
| `Easy!Appointments` | 0 (its CodeIgniter migrations are arrays, which the scan does not read) | 0, so the double booking that its campaign found is a miss |
| Kanboard | 48 | 3: `file_size` of `task_has_files` and `project_has_files` (plausible), and `child_limit` of `columns.task_limit` (low; wrong: the limit of a column is a warning on the board) |
| Hi Events | 105 | 2: `not_negative` of a price override's `quantity_available`, which the app never decrements (noise), and `child_limit` of `capacity_assignments.capacity` (low; wrong: a capacity counts tickets sold, not the products linked to it) |

None of these proposals failed a run. Hi Events' and Kanboard's checks ran without faults on KVM
with `--all` and held (the table of the runs). A wrong proposal fails only a run whose workload
reaches what it judges. Kanboard's limit of a column fails only when a workload puts more tasks
into a column than its limit.

The scan of one repository took 0.2 s to 69 s in a debug build on the bare-metal machine.
QloApps, with 321 tables, took the longest.

## What stays open

Open item 320 of `docs/OPEN-ITEMS.md` has the list. In short:

- A promise across a second table is not proposed (a quota of a room type, of a ticket's
  items), nor a count kept in an array column.
- One order per idempotency key needs a workload that retries with the key.
- The scan does not read Doctrine attributes, TypeORM, Drizzle, or Prisma schemas without SQL
  migrations, Rails' `schema.rb`, CodeIgniter's arrays, GORM's struct tags, or Ecto.
- A limit that the app shows but does not enforce (Kanboard's limit of tasks in a column) looks
  like one that it enforces. Such a proposal stays `low` only when no code compares it.
- A SQLite file is no database that hydo-sql reaches, so Papra's proposal is not written as a
  check.
- `hydo rules check --mutate` did not run on the proposals in this milestone.
