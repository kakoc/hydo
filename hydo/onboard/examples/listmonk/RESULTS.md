# Listmonk under hydo: newsletters on PostgreSQL

Listmonk (github.com/knadh/listmonk) is a newsletter and mailing list manager in Go. It keeps
subscribers, lists and campaigns in PostgreSQL. A campaign is one email to every subscriber of
its lists: Listmonk sends it through an SMTP server and counts the emails that it sent. This
example runs Listmonk as its `docker-compose.yml` deploys it, in one guest of hvx on the
bare-metal machine, and looks for bugs that nobody reported.

## The short answers

- **What was found?** No new bug. A kill between a fetch of subscribers and their emails
  skips them in 6.2.0, which issue #3022 reports and the beta of 7.0.0 changes; the aimed kills did
  not hit that moment (section "The explorations").
- **What held?** Every acknowledged subscriber write, and every finished campaign's count,
  under kills, pauses, network faults, power cuts and clock steps.
- **How far did `hydo onboard --auto` get?** Step 4 of 5, in 2 minutes 46 seconds: the trial
  write of a guessed route got `403 invalid session` (section "How far `hydo onboard --auto`
  got").
- **What did hydo lack?** The administrator that the Compose file leaves to a person, and a sign-in with
  a form (section "What hydo lacked").

## The version

Listmonk 6.2.0, the newest stable release, from the image `listmonk/listmonk:latest` (linux/amd64
`sha256:3089042a786beddb096410da3818b98ce9fe35bdc0a4ad4550f92be674b17291`; its label
`org.opencontainers.image.version` says 6.2.0). Version 7.0.0 is in beta (`v7.0.0-beta.3`). The
source was read at the tag `v6.2.0` (`ef0a758`), at `v7.0.0-beta.3` (`1d60548`) and on `master`
at `98616e2`.

## The promises

- A subscriber that the API acknowledged stays, with its last acknowledged name, and an
  acknowledged delete stays.
- A campaign that Listmonk marks finished reached each subscriber of its list once, and its count
  `sent` says how many emails went out.

## The workload

The test client `lmc` (`client/`, Go, standard library only) speaks Listmonk's JSON API with the
administrator's session, as the administrator's browser does. The Compose file's `LISTMONK_ADMIN_USER` and
`LISTMONK_ADMIN_PASSWORD` are set, so the first start creates the administrator. The service `smtp` is
the client's own SMTP server (`lmc smtp`): it keeps a line for each email, the recipient and the
subject, and syncs it before it answers `250`.

- `first_init` points Listmonk's SMTP settings at the service `smtp`, makes the lists `hydo-sub`
  and `hydo-camp`, and adds 40 subscribers to `hydo-camp`.
- Each command `parallel_driver_subscriber` adds one subscriber to `hydo-sub`, and in some
  commands renames it or deletes it.
- Each command `serial_driver_campaign` makes one campaign to `hydo-camp`, starts it, and waits
  up to 150 s for its end.

## The checks

- `writes` (a messages check with `acked_outcome`): `lmc readback` reads the run's subscribers
  from PostgreSQL and judges each write.
- `final_campaigns`: it waits up to 300 s for running campaigns to end. Then each finished
  campaign must have one email for each of the 40 subscribers, and its `sent` must be 40.
- `eventually_serves`: within 300 s of the heal, Listmonk takes a subscriber and shows it.

## Without faults

`disk=none | run` passed: 43 commands, 54 acknowledged subscriber writes read back, and 8
campaigns finished, each with 40 emails (`fp=a94e4e62373a2fe2`).

## The explorations

The first blind exploration (20 seeds of the process strategy, one worker) failed 7 schedules:

- Six ended with a finished campaign that some subscribers never got. Each had a fault on the
  service `smtp`: a kill, a graceful stop, a pause, or lost packets between it and the app. In
  each, the campaign's `sent` was the number of emails that the SMTP server took (for example,
  `sent 31` with 9 subscribers missing). Listmonk counts an email that the server refused as not
  sent, and it finishes a campaign whose errors stay below its limit (`app.max_send_errors`,
  1000). So the check was too strict for a fault of the SMTP server. It now fails when a
  finished campaign misses a subscriber while the SMTP server had no fault (`$HYDO_FAULTS` names
  neither `smtp` nor a link to every service), and when `sent` is larger than the number of
  emails that the SMTP server took.
- One listed six new kinds of error line, all PostgreSQL's: the image's first start and stop, a
  start after a power cut, the install's question for the table `settings`, and an
  authentication timeout behind a network fault. They are in `hydo/known-errors.yaml`.

An aimed grid killed the app 0 to 2,400 ms after a campaign started (`hydo explore --reactive-at
lm.campaign_started --react-delays 0..2400/200 --react-actions kill-now-app`, 13 schedules), and
all passed. Listmonk's manager looks for running campaigns every 5 s (`cmd/init.go:615`), so
most of these kills came before it took the campaign.

Two more grids killed the app 2,500 to 9,500 ms after a campaign started, in steps of 500 ms
(15 schedules each), with the first check and with the strict one. All passed. Listmonk 6.2.0
moves a campaign's checkpoint when it fetches a batch of subscribers, before it sends them
(`queries/campaigns.sql:369`), so a kill between the fetch and the sends skips them. Issue
#3022 reports it, and its thread names the cause; `v7.0.0-beta.3` and `master` move the
checkpoint after the sends (`queries/campaigns.sql:249` and `453`). The grids do not show
whether a kill came while a campaign's emails went out: Listmonk sent 40 emails in about two
seconds, at a moment of its 5-second scan.

## How far `hydo onboard --auto` got

`hydo onboard --auto` ran in a copy of the tag `v6.2.0`, on its `docker-compose.yml`. It stopped
at step 4 of 5, 2 minutes 46 seconds after the start:

| step | what happened | time |
|---|---|---|
| 1, the client | `db` got `hydo-sql`'s workloads. The route scan chose `POST /api/campaigns` (`cmd/handlers.go:171`) with a guessed body. | under 1 s |
| 2, the images | Two images by digest. | 3 s |
| 3, the build | Root 576 MiB, data 1536 MiB. The build warned that PostgreSQL's image makes `/var/lib/postgresql` writable for every user. | 77 s |
| 4, the run without faults | The trial write got `403 {"message":"invalid session"}`, and the run stopped with `ERROR provision failed`. | 76 s |

## What hydo lacked

- The Compose file leaves `LISTMONK_ADMIN_USER` and `LISTMONK_ADMIN_PASSWORD` empty, so no administrator
  exists until a person opens the login page and makes one. Its comment says so.
- Listmonk's API takes an administrator's session, from a form at `/admin/login`, or the token of an API
  user, which a signed-in administrator makes. `hydo-drive` signs in with JSON only.
- The guessed body of a campaign has no list, which Listmonk needs.

## Summary

Listmonk 6.2.0 (Milestone 438, tentative number): `hydo/onboard/examples/listmonk` (RESULTS.md).
The app and PostgreSQL 17, as `docker-compose.yml` runs them, with the administrator that its
comment names, and the client's own SMTP server as a service. A Go client writes subscribers and
sends campaigns; a final check compares each finished campaign with the emails that the SMTP
server took. No new bug: the explorations' failures came from faults of the SMTP server, which
Listmonk counts as not sent. Open item 240 has what `hydo onboard --auto` lacked.
