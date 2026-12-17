# Firefly III under hydo: personal finance on MariaDB

Firefly III (github.com/firefly-iii/firefly-iii) is a personal finance manager in PHP (Laravel).
It keeps a double-entry ledger in a database: each transaction is a journal with two legs, one
that takes money from an account and one that gives it to another, and the two legs sum to zero.
An account's balance is the sum of its legs. This example runs Firefly III as its Docker guide
deploys it, with MariaDB, in one guest of hvx on the bare-metal machine, and looks for bugs that
nobody reported.

## The short answers

- **What was found?** One candidate, not posted: a kill during a delete leaves the transfer's
  journal and group without legs, which no page shows (section "What was found").
- **What held?** Every acknowledged transfer, change of an amount and delete, and the balance
  of the ledger, under the explorations' faults (section "The explorations").
- **How far did `hydo onboard --auto` get?** Step 4 of 5 three times, then step 5 after three fixes by
  hand. Its plan wrote only to MariaDB, because the route scan found no route of Firefly III
  (section "How far `hydo onboard --auto` got").
- **What did hydo lack?** A reader of Laravel's routes, an image whose supervisor must be process
  1, and a program that opens its own standard error as another user (section "What hydo
  lacked").

## The version

Firefly III 6.7.21, the newest release, from the image `fireflyiii/core:latest` (linux/amd64
`sha256:500265b5f9e5ee887dac4c06fabab46ae33436aa4abf0031ba591b9b387107f1`; its label
`org.opencontainers.image.version` says v6.7.21, and its revision is `b9a5f2f`). The source was
read at the tag `v6.7.21` (`b9a5f2f`), which was also the head of `main` on 2026-12-17. The
Compose file comes from the repository firefly-iii/docker (`45e9b2c`).

## The setup

The guide's steps: `docker-compose.yml` from firefly-iii/docker, `.env` from Firefly III's
`.env.example`, and `.db.env` from the docker repository's `database.env`, with `APP_KEY` and
`STATIC_CRON_TOKEN` set to 32 characters. The example changes four things:

- The image's `/init` is s6-overlay's supervisor, which must be process 1. The service runs the
  image's entrypoint, which runs Firefly III's setup scripts, and then php-fpm in the foreground
  and nginx: the two programs that s6 would start.
- php-fpm runs as `www-data` and opens `/proc/self/fd/2` for its error log. The service's
  `setup:` makes the service's log writable for every user.
- The app's root is `writable: overlay`, the layer that Docker gives a container: the entrypoint
  writes `/etc/nginx/nginx.conf`, and Laravel's `storage/` holds the keys of the access tokens and the sessions.
- No service `cron`: its command runs `apk add tzdata`, which needs the network, and its one job
  is a request at 03:00.

## The promises

- A transfer that the API acknowledged stays, with its last acknowledged amount, and an
  acknowledged delete stays.
- Every journal keeps two legs that sum to zero. So the two accounts of the workload, which only
  move money between them, hold together the 2,000.00 that they opened with.

## The workload

The test client `ffc` (`client/`, Go, standard library only) speaks Firefly III's JSON API with a
personal access token. `first_init` registers the first user on the page `/register`, opens the
profile's token page, makes a personal access token there, and opens two asset accounts with
1,000.00 each. Each command `parallel_driver_transfer` makes one transfer of 1.00 to 99.99
between the two accounts (`POST /api/v1/transactions`), and in some commands changes its amount
(`PUT`) or deletes it.

## The checks

- `writes` (a messages check with `acked_outcome`): `ffc readback` reads the run's journals and
  their legs from MariaDB and judges each write by the journal's amount.
- `final_ledger`: no journal has other than two legs or legs that do not sum to zero, and the
  balances of the two accounts (`GET /api/v1/accounts/<id>`) sum to 2,000.00.
- `eventually_serves`: within 300 s of the heal, Firefly III takes a transfer and shows it.

## Without faults

`disk=none | run` passed: 46 commands, 68 acknowledged writes read back, and the ledger
balanced (`fp=e147aefd7aa830fa`). The same schedule with a kill of the app, `K=app@10+2`,
passed too: 66 writes judged, 4 of them with an unknown outcome (`fp=9d86f37ebd6e150e`).

## What was found

### 1. New: a delete that is interrupted leaves the transfer's journal without its legs

A delete of a transfer (`DELETE /api/v1/transactions/<group>`) is a sequence of statements
without a database transaction. The journal's `deleting` observer soft-deletes each leg, then the
links, budgets, categories, tags, attachments, meta, locations, notes and audit entries, each with
a statement of its own (`app/Handlers/Observer/DeletedTransactionJournalObserver.php:38-80`).
Only then does `JournalDestroyService` delete the journal (`:48`) and
`TransactionGroupDestroyService` the group (`:49`), at the tag `v6.7.21` and on `main` (the same
commit `b9a5f2f`). A process that dies in between leaves the journal and its group with no legs.

| schedule | verdict | fingerprint |
|---|---|---|
| `disk=none \| run A=ff.delete_sent+60:kill-now-app` | VIOLATION `ledger`: journal 3 (`hydo-0-t1`) has 0 legs | `6b06aaf06f106fdf` (three times) |
| `... A=ff.delete_sent+70:kill-now-app` | VIOLATION `ledger`, the same journal | `c7064ea28ee7ad8e` |
| the same kill at 50 ms and at 80 ms | OK | `368aadde11dd01af`, `6bde342a80d2d2fc` |
| `disk=none \| run A=ff.delete_sent+60:term-app` | OK | `4c1b009d01573f12` |

The window depends on the client's bytes, which move the guest's timing. With the client before
its last two changes (the TLS and the balance's date of the final check), the window was 125 to
149 ms, in steps of 2 ms (`A=ff.delete_sent+135:kill-now-app` gave `c2df66a29b43823a` five
times), and 124 ms and 150 ms passed.

The blind exploration found it first: a pause of MariaDB made a delete run past PHP's
`max_execution_time` of 300 s, which ended it the same way. For a user of the API the delete
happened. In the earlier client's run with the kill at 135 ms, `GET /api/v1/transactions/4`
answered `404`, a search does not find the transfer, and
the two balances still sum to 2,000.00. So the harm is rows that no page shows. Firefly III's
repair at each start (`correction:empty-journals`,
`app/Console/Commands/Correction/RemovesEmptyJournals.php:57-60`) looks for journals without
any row in `transactions`, and the soft-deleted legs are such rows, so it keeps this journal. No kill at a
millisecond step left one leg of two. `regressions/delete-kill-leaves-journal-without-legs.schedule`
replays it with this folder's client.

## The explorations

- The first blind exploration (the process strategy, one worker, about 2 minutes a run) was
  stopped after 8 seeds. Seed 2 found finding 1. Seeds 3, 4, 5 and 7 failed after a step of the
  clock back by 1 or 30 days: the personal access token, a JWT, was then issued in the future,
  and Firefly III answered `401` to every request. The client now signs in on `/login` and makes
  a new token after a `401`, as a script's user would. Seeds 1, 6 and 8 passed.
- Aimed grids killed the app 0 to 300 ms after the first create, the first change of an amount,
  and the first delete, in steps of 15 ms (21 schedules each), with the earlier client. Only the
  delete's grid failed, at 135 ms; a grid in steps of 2 ms from 121 to 149 ms gave that client's
  window of finding 1. With the final client, a grid in steps of 10 ms (stopped after 14 of its
  31 schedules, at 130 ms) failed at 60 and 70 ms. The create and
  the change of an amount are sequences of statements too (`TransactionJournalFactory.php:308`,
  `333`, `365`; `JournalUpdateService.php:532-533`), but no step hit a moment between them.
- The second blind exploration (12 seeds, 11 minutes, with the client that makes a new token)
  failed 5 schedules, all after a step of the clock back, and all in the client. In three, the
  client of MariaDB refused the server's own TLS certificate as `not yet valid`; the client now
  connects without TLS (`--skip-ssl`). In two, the balance of "now" was 0.00, because the
  transfers are dated 2026-12-17; the check now reads the balance at a later date. With these changes all five schedules
  pass (`4836c75d7f09a04d`, `e60333f0ad106c08`, `39a2ef923754b4c6`, `c0963704a4d78be0`,
  `021c8783ef9b7225`).
  The 12 schedules drew 5 power cuts, 5 kills, 3 graceful stops, pauses and network faults, and
  the 7 others passed.

## How far `hydo onboard --auto` got

`hydo onboard --auto` ran in a copy of the tag `v6.7.21` with the docker repository's
`docker-compose.yml`. Without the guide's `.env` the import stopped 1 second after the start
(`env file .env does not exist`). With the guide's `.env` and `.db.env`, each run stopped at a
new problem, and the next run had the smallest fix:

| run | what happened | time from the start |
|---|---|---|
| 1 | Step 1: `db` got `hydo-sql`'s workloads; `app` and `cron` got no resource. Step 3 built a root of 1,600 MiB, after `--auto` gave the app tmpfs mounts at `/var/www`, `/composer` and `/var/cache/nginx`. Step 4: the entrypoint could not write `/etc/nginx/nginx.conf` on the read-only root. `--auto` printed the tmpfs to add. | 4 min 50 s |
| 2 | With that tmpfs, step 4: `s6-overlay-suexec: fatal: can only run as pid 1`. Firefly III's setup had run. | 10 min 22 s |
| 3 | With the image's entrypoint, php-fpm and nginx as the command, and a writable log, step 4 passed (33 commands of `hydo-sql`). Step 5 ran 4 schedules in 8 minutes: 2 ended in `ERROR restart after the faults (app)` after a kill of the app, and every run logged that nginx could not open `/var/log/nginx/error.log`. The exploration was stopped there. | 4 min 22 s to step 5 |

The third run's command started php-fpm with `--daemonize`, and after a kill of the app its
restart failed. The example starts php-fpm in the foreground as a child of the service's
process, and the run with `K=app@10+2` in "Without faults" passed with it.

## What hydo lacked

- The route scan reads no Laravel route. Firefly III declares its API in route groups with
  arrays (`Route::post('transactions', ['uses' => ...])` in `routes/api.php`), and its OpenAPI
  description is in another repository. So the plan drove only MariaDB.
- The image's supervisor, s6-overlay's `/init`, must be process 1 (open item 18 and `hydo guide
  services`). `--auto` does not know such an image.
- php-fpm, as `www-data`, cannot open `/proc/self/fd/2`, because a service's log is a file of
  root's; Docker gives a pipe.
- The import gives the home of the service's user a tmpfs with the image's content. The home of
  `www-data` is `/var/www`, which holds all of Firefly III. `--auto` added a second tmpfs there.
  Laravel's `storage/` then lives in RAM, and a power cut empties it, where Docker keeps the
  container's layer.
- The build's check of the folders that the image's user writes did not name `/etc/nginx`,
  where the entrypoint writes `nginx.conf` at each start. The first run without faults found it.
- The service `cron` runs `apk add tzdata` at each start, which needs the network.
- The missing `.env` stopped the import, as for Chatwoot in open item 239.

## Summary

Firefly III 6.7.21 (Milestone 438, tentative number): `hydo/onboard/examples/firefly-iii`
(RESULTS.md). The Docker guide's app and MariaDB, with the image's entrypoint, php-fpm and nginx
in place of s6-overlay's `/init`. A Go client registers, makes a personal access token, and
writes transfers through the API; a final check reads the ledger's legs. One candidate, not
posted:

- New: a kill 60 to 70 ms after a delete leaves the journal and its group without legs,
  because Firefly III runs no write in a database transaction. The API shows the transfer as
  deleted, and the startup's repair misses the journal.

Open item 240 has what `hydo onboard --auto` lacked.
