# Promise mining: checks that hydo proposes from an app's own declarations

Status: second version (Milestone 562, tentative number). Milestone 560 built `hydo rules
propose` and its part of `hydo onboard --auto`. Milestone 562 added two rules of a limit
through a second table and one of counts in an array. It also added eleven more front ends, the
checks of a SQLite file, and a planted change for every rule. The measurements are below and in
the sections of Milestones 560 and 562 of `docs/HISTORY.md`.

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
| Django and SQLAlchemy models | fields, foreign keys, `unique_together`, `UniqueConstraint`, `Index(..., unique=True, postgresql_where=...)`, `__table_args__` schemas; Django's abstract models, the tables of `ManyToManyField`, and the codes of a status (`STATUS_CANCELED = "c"`) | Pretix (Django), Indico and Mealie (SQLAlchemy) |
| CodeIgniter migrations | `$this->dbforge`: `add_field` arrays, `add_key`, `create_table`, `add_column`, `modify_column` (with a rename), `drop_column`, `rename_table`; the tables get the prefix | `Easy!Appointments` |
| Rails | `db/schema.rb` and `db/migrate/`: `create_table` blocks, `add_column`, `rename_column`, `add_index ... unique: true, where:`, `add_reference`, `add_foreign_key` | Chatwoot, Mastodon, Lago |
| Knex, Kysely, Sequelize, TypeORM migrations | `createTable` with a callback (Knex), a chain of `addColumn` (Kysely), an object of columns (Sequelize), or `new Table({...})` (TypeORM); `alterTable`, `addColumn`, `renameColumn`, unique indexes | Directus, Kutt, Docmost, Outline |
| TypeORM and Doctrine entities | `@Entity` classes with `@Column`, `@PrimaryColumn`, `@ManyToOne`, and `@Index`; `#[ORM\Entity]` classes with `ORM\Column`, `ORM\JoinColumn`, and `ORM\UniqueConstraint` (attributes or annotations) | Grist, Twenty; Kimai, Wallabag |
| Prisma and Drizzle | `model` blocks with `@id`, `@unique`, `@@unique`, `@map`, `@@map` and `@relation(fields:)`; `pgTable`, `mysqlTable` and `sqliteTable` with their column builders, `.references()`, `uniqueIndex().on()` | Umami; Karakeep, Zipline |
| Go structs | the fields of structs with `gorm:` or `xorm:` tags, or `gorm.Model`: `column:`, `primaryKey`, `uniqueIndex:`, `pk`, `unique(...)`; a table's name from its `TableName()` method | Gotify, PhotoPrism; Gitea, Vikunja |
| Ecto migrations | `create table(:t) do add ... end`, `alter table`, `create unique_index(..., where:)`, `rename`, `drop` | Plausible |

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
| `group_limit` | a capacity on a table of a group (`quota.size`), a table of pairs that lists the group's things (`quota_items`), and the rows of an order that refer to those things (`orderposition`) | the groups whose live rows, or their quantities, pass the capacity |
| `pool_limit` | a booking table whose resource table (`room_information`) shares a group column with it (`id_product`, a room type) | the bookings at whose start the group holds more bookings than it has resources |
| `array_count` | an array or JSON column of counts (`votes`) and a table of the rows that it counts (each row has a choice and an owner) | the rows whose counts add up to more than their rows, or, where a single-choice flag is off, to more than their owners |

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
- A table of pairs (`product_capacity_assignments`: a capacity and a product) holds no rows that a
  limit counts. Rule `child_limit` passes over it, and rule `group_limit` counts through it.
- A row of a booking table whose flag says that it blocks the resource (`is_unavailability`,
  `blocked`, `absence`) is no booking.
- A booking of a thing whose capacity is more than 1 (`services.attendants_number`, `capacity`) may
  overlap others, so rule `no_overlap` judges only the bookings of things with a capacity of 1.
- A limit of a group counts the rows of an order whose status is not cancelled. A group scoped to
  a table (`quota.subevent_id`) counts only the rows of the same scope. A group that also lists
  some variations of its things counts a row with a variation only when the group lists it.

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
4. Else, when the app's code names SQLite in at least two files, a SQLite file in an app
   service's folders on the data disk. The check finds the files that start with `SQLite format
   3`, and it runs the query in that service through `hydo-oci` with the first reader that the
   service's image has: `sqlite3`, `python3`, or `node` (its `node:sqlite`). It passes over a
   file without the query's table. The SQL then uses SQLite's casts and `||`.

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
  (`docs/design/rule-suggestion.md`). Each proposal has a planted change of the data that must
  break it:

  | rule | the planted change |
  |---|---|
  | `not_negative` | the first live row's quantity set to -1 |
  | `child_limit`, `group_limit` | the limit set to 1 where 2 rows count against it |
  | `row_limit` | the counter set to its maximum plus 1 |
  | `no_overlap` | a copy of the first live booking (the same resource and time) |
  | `pool_limit` | the resources of the first booked group moved to another group |
  | `single_choice` | a copy of a vote of a single-choice parent, with another choice |
  | `open_limit` | copies of the first row with no end, one more than the default allows |
  | `idempotency_lock` | the first record locked |
  | `file_size` | one byte more in the first file that a row names |
  | `array_count` | the first count of the first row raised by 1000 |

  A copy of a row gives its key a new value (a new uuid, the text with `h`, the number past the
  largest) and leaves an auto-increment key to the database. A change of a SQLite file opens the
  file for writing. A change of a database inside a service runs through its client.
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

### Recall on the ten examples

The nine examples of Milestone 560 have 13 hand-written checks of a promise in the app's data.
`Easy!Appointments` adds one more, a slot that holds one appointment. The checks that an
acknowledged write reads back are left out, because `--auto` already writes them. Milestone 560
proposed 9 of the 13. Milestone 562 proposes 13 of the 14 (93%):

| example | hand-written check | proposed as | confidence | since |
|---|---|---|---|---|
| EverShop | the stock never goes below zero, so no more orders than the stock | `not_negative` of `product_inventory.qty`, where `manage_stock` is on | medium | M560 |
| Kimai | at most `hard_limit` running timers per user | `open_limit` of `kimai2_timesheet`, with the setting's default 1 | high | M560 |
| QloApps | a room is booked once for a night | `no_overlap` of `htl_booking_detail.id_room`, without back orders | medium | M560 |
| QloApps | a night holds no more bookings than the room type has rooms | `pool_limit` of `htl_booking_detail.id_product` against the rooms of `htl_room_information` | medium | M562 |
| Indico | no more registrations than the form's limit | `child_limit` of `forms.registration_limit`, with the partial index's predicate | medium | M560 |
| OpnForm | no more submissions than the form's limit | `child_limit` of `forms.max_submissions_count`, without partial submissions | medium | M560 |
| Misskey | one vote per user in a single-choice poll | `single_choice` of `poll_vote` and `poll.multiple` | medium | M560 |
| Misskey | a poll counts no more votes than voters | `array_count` of `poll.votes` against `poll_vote` and its users | medium | M562 |
| Zipline | an uploaded file has the size that its row says | `file_size` of `File.size` and `File.name` | medium | M560 |
| Papra | an uploaded document has the size that its row says | `file_size` of `documents.original_size`, read from the SQLite file | medium | M562 (listed in M560, not run) |
| Pretix | the quota is not oversold | `group_limit` of `quota.size` through `quota_items`, the order positions of orders that are not cancelled (codes `c` and `e`) | medium | M562 |
| Pretix | one key makes one order | not proposed | | |
| Pretix | no key stays locked after the faults | `idempotency_lock` of `pretixapi_apicall.locked` | medium | M560 |
| `Easy!Appointments` | a slot of a one-attendant service holds one appointment | `no_overlap` of `appointments.id_users_provider`, of the services whose `attendants_number` is 1, without the rows that block the provider | medium | M562 (CodeIgniter) |

Each closed miss had a general cause:

- QloApps' and Pretix's quotas count rows through a second table. Rule `pool_limit` counts the
  bookings of a group against the resources of that group. Rule `group_limit` counts through a
  table of pairs. Pretix's models needed three more readings of Django: the fields of abstract
  models (`OrderPosition` extends `AbstractPosition`), the tables that `ManyToManyField` makes,
  and the codes of a status (`STATUS_CANCELED = "c"`).
- Misskey keeps its counts in an array column. The SQL front end now reads `integer array` and
  `integer[]`, and rule `array_count` sums them.
- `Easy!Appointments`' tables are arrays of CodeIgniter's `dbforge`, which the CodeIgniter front
  end reads.
- Papra's database is a SQLite file, which a check now reads through the app's own image.

The one miss left needs a workload that retries a request with the same key, not a check alone.

### The front ends by reach

A survey of the 113 examples whose app has a public repository named each one's schema
framework by its files and dependencies. The new front ends read tables in these examples:

| front end | examples whose tables it reads |
|---|---|
| Knex, Kysely, Sequelize, and TypeORM migrations | Directus, Docmost, Grist, Kutt, NocoDB, Outline, Strapi, Uptime Kuma |
| TypeORM entities | Grist, Misskey, n8n, Twenty |
| Go structs (GORM, xorm) | Gitea, Gotify, PhotoPrism, Vikunja |
| Rails | Chatwoot, Lago, Mastodon |
| Drizzle | Karakeep, Papra, Zipline |
| Doctrine entities | Kimai, Wallabag |
| CodeIgniter | `Easy!Appointments` |
| Prisma | Umami |
| Ecto | Plausible |

Ten examples use Django, SQLAlchemy or Laravel, which Milestone 560 read. Many others keep their
schema in SQL files that both milestones read (Synapse, Mattermost, Windmill, Vaultwarden).

### The checks on the examples' failing schedules and their contrasts

Each example's folder ran on GitHub's KVM runners with the published hydo 0.16.0, with only the
proposed checks in `hydo/checks/` (`hydo rules propose --write --all`). The contrast is the
example's own one: its `serial/` variant, its `durable/` variant, or the run without faults.
For `Easy!Appointments` the contrast lets one customer book at a time.

| example | schedule | the proposed checks | fingerprint |
|---|---|---|---|
| EverShop | `disk=none dseed=1 \| run` | VIOLATION, product 1 at -2 | `d845dd970c9a20ae` |
| EverShop, `serial/` | `disk=none dseed=1 \| run` | OK | `1fa0f803a7e89ce5` |
| Kimai | `disk=none dseed=0 \| run N=sqldb-kimai@10-11:delay,20ms,reorder,18% W=ca251a75,p3,q3,r150` | VIOLATION, user 1 with 3 running timers | `d15f16aa7eeaf402` |
| Kimai | `disk=none dseed=1 \| run` | OK | `bfac3ad086faf53f` |
| Kimai, `serial/` | `disk=none dseed=0 \| run` | OK | `4fca3693d96a5bbb` |
| QloApps | `disk=none dseed=1 \| run` | VIOLATION: `no_overlap` 248 pairs, `pool_limit` 120 bookings at whose night the type holds 6 bookings for 5 rooms | `0cdda90164568fa1` |
| QloApps, `serial/` | `disk=none dseed=1 \| run` | OK | `23dbc15f77c9f920` |
| Indico | `disk=none dseed=1 \| run` | VIOLATION, 20 forms over their limit | `fff33073611d8922` |
| Indico, `serial/` | `disk=none dseed=1 \| run` | OK | `c488da598f25aeff` |
| OpnForm | `disk=none dseed=1 \| run` | VIOLATION, form 1 with 24 submissions for a limit of 10 | `702d915383f52d6b` |
| OpnForm, `durable/` | `disk=none dseed=1 \| run` | OK | `7e8a2c26cf733ddb` |
| Misskey | `disk=none dseed=1 \| run` | VIOLATION: `array_count` 20 polls (8 votes counted for 4 voters), `single_choice` 51 pairs | `48ba19018c45438c` |
| Misskey, `serial/` | `disk=none dseed=1 \| run` | OK | `6d1d068bee557fd2` |
| Zipline | `disk=cut \| run C=9` | VIOLATION, 15 of 16 files with 0 bytes | `caac5ab61d862d12` |
| Zipline | `disk=none \| run` | OK | `dd5c7b9d0af1aa4d` |
| Papra (SQLite) | `disk=cut \| run C=8` | VIOLATION, 12 of 13 documents' files with 0 bytes; the check of acknowledged writes held | `c8f4299ba6e0e914` |
| Papra | `disk=cut \| run C=12` and `C=14` | VIOLATION, 6 of 20 and 8 of 22 files with 0 bytes | `14bcfb91862fc448`, `f52891ad2654d59e` |
| Papra | `disk=cut \| run C=6, 9, 10, 11, 13, 15` | OK, every file with its size | `078ee082e4cb616f` (C=10) |
| Pretix | `disk=none dseed=0 \| run N=pretix-*@17-20:loss,57% W=5764a73c,p1,q2,r300` | VIOLATION, 1 key locked; the quota's check held | `c601570d2524a87e` |
| Pretix | `disk=none dseed=1 \| run` | OK | `deaf87afbe6d3cf0` |
| `Easy!Appointments` | `disk=none dseed=1 \| run` | VIOLATION, two overlapping appointments of one provider | `697b3afc9f31c915` |
| `Easy!Appointments`, one booking at a time | `disk=none dseed=1 \| run` | OK | `7331ec3ee920d687` |
| Kanboard (passed its campaign) | `disk=none dseed=1 \| run` | OK, its 3 proposals held | `a7a03f79b95e210e` |
| Hi Events (passed its campaign) | `disk=none dseed=1 \| run` | OK, its 3 proposals held | `b52c5542122da405` |

Every runnable hit failed the run with a VIOLATION of its own check on the example's failing
schedule, and held on the contrast. Papra's power cuts at the steps 8, 12, and 14 left documents
whose files have 0 bytes while their rows keep the sizes. The check of acknowledged writes held
in those runs. Each fingerprint is of one run. A fingerprint differs from the example's recorded
one, because the image holds other checks.

### The planted changes

`hydo rules check hydo/promises.yaml --mutate --runs 1` ran on the image of each contrast, with
hydo built from the branch of Milestone 562:

| example | holds, and its planted change is caught | vacuous (no case in the run) | blind |
|---|---|---|---|
| EverShop, `serial/` | `not_negative` | | |
| Kimai, `serial/` | `open_limit` | | |
| QloApps, `serial/` | `no_overlap`, `pool_limit`, `not_negative` of `product` | `not_negative` of `product_attribute` | |
| Indico, `serial/` | `child_limit` of forms | `child_limit` of surveys | |
| OpnForm, `durable/` | `child_limit` | | |
| Misskey, `serial/` | `single_choice`, `array_count` | | |
| Zipline | `file_size` | 3 `row_limit` | |
| Papra | `file_size` (in the SQLite file) | | |
| Pretix | `idempotency_lock`, `group_limit` | | |
| `Easy!Appointments`, one at a time | `no_overlap` | | |
| Kanboard | | 3 | |
| Hi Events | | 3 | |
| Navidrome | | | `file_size` (the files live elsewhere) |

Of 26 rules, 14 hold and catch their change, and 11 judge no case because the workload does
not reach them. One is blind, because Navidrome's music files live outside the app's folders.
Its file check finds none of them and holds with a message. None failed without faults.

### Precision

On the ten examples the scan makes 19 proposals. 13 are the hits of the table. 4 are plausible:
the app makes the promise in its code, but the example does not exercise it. These are Indico's
survey submission limit and Zipline's three counters of views and uses beside their maximums. 1
is noise: a hotel never sells from the `product_attribute.quantity` of QloApps. 1 is wrong:
the `product.quantity` of QloApps may go below zero when the product allows orders out of stock, and
it is the one proposal of confidence `low`. Of the 18 proposals of confidence `medium` and
`high`, which `--auto` writes as checks, 17 state a promise of the app.

### False alarms on apps that passed their campaigns

The scan ran on the nine apps of Milestone 560 whose campaigns found no bug in their data:

| app | tables read | proposals |
|---|---|---|
| Etherpad | 0 (its key-value store lives in a library) | 0 |
| Synapse | 181 | 0 |
| pg-boss | 10 | 0 |
| KurrentDB, LavinMQ | 0 (no SQL database) | 0 |
| Listmonk | 16 | 0 |
| Mealie | 57 | 0 |
| Kanboard | 48 | 3, as in Milestone 560: `file_size` of `task_has_files` and `project_has_files` (plausible), and `child_limit` of `columns.task_limit` (low; wrong: the limit of a column is a warning on the board) |
| Hi Events | 101 | 3: `group_limit` of `capacity_assignments.capacity` (plausible). It counts the quantities of the order items of its products. And `not_negative` of `quantity_available` of `product_prices` and of a price override (noise: the app counts sales against it, and never decrements it) |

Milestone 560's wrong `child_limit` of Hi Events is gone: `product_capacity_assignments` is a
table of pairs, which no limit counts. Hi Events' scan now reads its first migration's
`schema.sql` before the later migrations, because that migration loads it. Before, the file was
read last and brought back the table `tickets` that a later migration renamed.

### Apps without hand-written promise checks

The scan ran on 31 more examples whose checks only read writes back. The proposals:

| app | proposal | judged |
|---|---|---|
| Karakeep | `child_limit` of `user.bookmarkQuota` over `bookmarks`; `file_size` of `assets` | plausible: the code compares the quota with a count |
| Mastodon | `row_limit` of `invites.uses` and `max_uses` | plausible |
| Vaultwarden | `row_limit` of `sends.access_count` and `max_access_count`; `file_size` of `attachments` | plausible |
| Vikunja | `row_limit` of `user_invite_links.uses`; `file_size` of `files` | plausible |
| Lago | `row_limit` of `cached_aggregations.current_aggregation`; `file_size` of `active_storage_blobs`; 4 `low` limits of `organizations.max_wallets` | the first is wrong (an aggregation's value is no use), the file plausible, the `low` ones noise |
| Chatwoot, Docmost, Firefly III, Navidrome | `file_size` of their attachment or media tables | plausible |
| 20 more | none | |

Seven of these examples ran on KVM without faults and in an exploration of seeds 1 to 6. No
promise check failed a run after three general fixes. A check without a SQLite reader in its image
(Vaultwarden) and a file check that finds no file of any row (Navidrome's music) now say so and
hold. The checks also query the database that an app's service names (Mastodon). No exploration
found a new bug through a promise check.

## What stays open

Open items 322 and 323 of `docs/OPEN-ITEMS.md` have the list. In short:

- One order per idempotency key needs a workload that retries with the key.
- A limit that the app shows but does not enforce (Kanboard's limit of tasks in a column) looks
  like one that it enforces. Such a proposal stays `low` only when no code compares it.
- A counter beside a maximum that is no use of it (Lago's `current_aggregation` beside
  `max_aggregation`) reads as a use.
- A count kept in a JSON object, not an array, is not read. Counts in MySQL's JSON are not read.
- A front end reads the common forms of its framework, not every form. A table that a
  framework's own code builds at run time (n8n's migrations' own builder, Payload's collections)
  is not read.
- A SQLite check needs a reader in the service's image (`sqlite3`, `python3`, or `node`). The check
  of an image without one (a static Go binary's) says so and holds.
