# FreshRSS under hydo: the feed reader with SQLite, from the LinuxServer image

FreshRSS (github.com/FreshRSS/FreshRSS) is a feed reader written in PHP. It fetches the
articles of the feeds that a person follows, and keeps for each article whether it was read and
whether it is starred. Mobile apps read and change that state through FreshRSS's Google Reader
API. This example runs FreshRSS as the LinuxServer image `lscr.io/linuxserver/freshrss` deploys
it, in one guest of the Mac engine, and looks for bugs that nobody reported. The image starts
s6-overlay's `/init`, which Milestone 443 made runnable.

## The short answers

- **What was found?** No candidate. Every acknowledged mark held, and every feed's unread count
  was right, in 16 schedules of the process strategy, in the parallel-writes composition, and with
  a power cut in it (section "The explorations").

- **How far did `hydo onboard --auto` get?** Step 1 of 5, in 2 seconds. The route scan found no
  route of FreshRSS (section "How far `hydo onboard --auto` got").
- **What did hydo lack?** A reader of FreshRSS's routes and of its Google Reader API, a feed
  server, and the installation with the app's command-line tools (section "What hydo lacked").

## The version

FreshRSS 1.31.0, the newest release, from the image `lscr.io/linuxserver/freshrss:latest`
(linux/arm64 `sha256:c237f52b8658c7fa8dfea204eda5c8ed2c45b18d77978909a83d1f35167290dd`, the
LinuxServer build `1.31.0-ls336`). The source was read at the tag `1.31.0` (`09f4b07`) and on
`edge` at `e5cf072` (2026-12-17).

## The rules of the project

`CONTRIBUTING.md` points to the contributor guidelines on freshrss.github.io, which have no rule
against AI tools. `AGENTS.md` gives the coding conventions to AI agents and people alike. A bug
goes through the form `bug_report_form.yaml`: the bug, the steps, the expected behaviour, the
version and the system.

## The promises

- A mark that the Google Reader API answered `OK` (read, unread, starred, unstarred) is the
  article's state from then on, until a later mark changes it.
- The unread count of each feed (`/reader/api/0/unread-count`), which the apps show, is the
  number of its unread articles.
- A feed's articles are each stored once.

## The setup and the workload

FreshRSS fetches its feeds from a fake feed server in the guest (`fakes:` in `hydo.yaml`, served
by `hydo-world` at `10.89.0.1:9001`): three RSS feeds of 20 articles each. FreshRSS refuses to
fetch from internal addresses unless `INTERNAL_HOST_ALLOWLIST` names them, as its own Compose
file documents.

The test client `frc` (`client/`, Go, standard library only) installs FreshRSS with its command-line tools in the
service, as the documentation does it with `docker exec`:
`hydo-oci freshrss /.hydo/busybox chpst -u abc php /app/www/cli/do-install.php ...` and
`cli/create-user.php` with an API password. It then signs in to the API (`ClientLogin`) and
subscribes to the three feeds (`subscription/quickadd`). Two commands run, several at once:

- `parallel_driver_mark` marks two articles of its own two to four times each, one id at a time
  (`edit-tag`).
- `parallel_driver_bulk` marks 6 to 9 articles of the third feed read or unread in one request,
  which takes FreshRSS's path for many ids.

## The checks

- `writes` (a messages check with `acked_outcome`): `frc readback` reads the streams of read and
  starred articles. The last acknowledged mark of each article must hold, unless a later mark of
  unknown outcome changed it.
- `final_counts`: each feed has its 20 articles, and its unread count is the number of its unread
  articles.
- `eventually_serves`: within 300 s of the heal, a star is taken and shown.

## Without faults

`disk=none | run` passed: 46 commands, 146 acknowledged marks read back, and the counts of the
three feeds right (`fp=b3585aa7551b86bf`).

## The explorations

`hydo explore --seeds 1-16 --strategy process --no-shrink --workers 1` ran all 16 schedules in 71
seconds, and all passed. They had kills, graceful stops, pauses of up to 13 rounds, network loss
and delay, steps of the clock of up to 30 days back, and 5 power cuts on a disk with a volatile
write cache. FreshRSS opens SQLite with its default journal, which syncs each commit.

### Parallel marks

The composition in `regressions/parallel-marks-and-power-cut.schedule` runs 30 commands, three
at once, of both drivers. The bulk marks of the third feed take FreshRSS's path for many ids,
which updates the articles and then counts the feeds' unread articles again in a second statement
(`app/Models/EntryDAO.php:518-541`):

| schedule | verdict | fingerprint |
|---|---|---|
| the composition | OK | `0e1e423b9584961f` |
| the same with `C=8` on `disk=cut` | OK: 57 acknowledged marks after the cut | `6c9adbedff6e5b88` |

### Disk errors

The answer of `edit-tag` is `OK` whatever `markRead` and `markFavorite` return
(`p/api/greader.php:916-996`). Three runs with `disk=ioerr:20`, `:200` and `:2000` looked for a
mark that FreshRSS answered `OK` but did not store. FreshRSS answered `500` to the marks that the
errors reached. Each run then failed `eventually_serves`, because the client's own list of
articles is on the same data disk and could not be read.

## How far `hydo onboard --auto` got

`hydo onboard --auto --seeds 1-10 --workers 1` ran in a copy of the tag `1.31.0` with the
LinuxServer README's Compose file as `compose.yaml`. The import wrote `pid_namespace: true`. Step
1 found no resource for the service and stopped after 2 seconds: FreshRSS's routes are PHP
controllers of its own framework (`/i/?c=entry&a=read`) and the Google Reader API's paths are
parsed in `p/api/greader.php`, and the scan reads neither.

## What hydo lacked

- The scan reads no route of FreshRSS's framework (`?c=<controller>&a=<action>`) and no path that
  a PHP script parses itself, as `p/api/greader.php` does.
- A feed reader needs feeds. `--auto` makes no fake server for the URLs that the app fetches.
- The installation runs the app's command-line tools in its container (`cli/do-install.php`,
  `cli/create-user.php`). `--auto` runs no such step.
