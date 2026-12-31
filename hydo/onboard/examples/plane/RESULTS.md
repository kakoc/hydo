# Plane under hydo: the project tracker with PostgreSQL, Valkey and RabbitMQ

Plane (github.com/makeplane/plane) tracks work items, their states and their comments. Its API is
a Django program under gunicorn. It keeps its rows in PostgreSQL, its cache and rate limits in
Valkey (a Redis fork), and sends its background tasks through RabbitMQ to a Celery worker; Celery
beat sends the periodic ones. The worker writes each work item's activity (the history that the
web app shows) and the notifications. This example runs Plane's API path as its self-hosting
Compose file runs it, in one guest of hvx on the bare-metal machine, and looks for bugs that
nobody reported.

## The short answers

- **What was found?** Three candidates, not posted.
  1. **New: a create sent again with the same `external_id` makes a second work item.** The
     API's duplicate check looks for the pair and then inserts, with no unique constraint, so
     two creates with one pair that Plane answers at the same time both answer 201. It happens
     without faults when one event arrives twice at once
     (`regressions/two-work-items-from-one-create-sent-twice-at-once.schedule`), and for every
     retry that waits behind a slow PostgreSQL
     (`regressions/second-work-item-from-a-create-sent-again.schedule`).
  2. **New: a create during a RabbitMQ outage answers 500, but the work item exists.** The
     create commits the work item and then fails to publish its activity task, so the work
     item stays without its activity and a client that believes the 500 sends it again
     (`regressions/create-answered-500-during-a-rabbitmq-outage-is-saved.schedule`).
  3. **New: the API does not start again after a power cut that follows its restart.** Its start
     script rewrites `staticfiles.json` without a sync, and an empty manifest stops every later
     start (`regressions/api-does-not-start-after-a-power-cut-after-its-restart.schedule`).
- **What held?** Every acknowledged create, state change, comment and delete, the work items'
  numbers, and each new work item's one "created" activity when RabbitMQ was up, under kills of
  the worker and of RabbitMQ, pauses of PostgreSQL and of the API, and power cuts.
- **What did hydo lack?** A DNS server in the guest (every AMQP handshake of RabbitMQ waited 5 s
  for the resolver), a readiness probe that runs as the image's user, and service names with a
  hyphen (section "What hydo lacked").

## The version

Plane 1.5.1, the newest release on 2026-12-14 (tag `v1.5.1`, 2026-11-25, commit `cefbcbce83`),
from the image `makeplane/plane-backend:v1.5.1` (amd64
`sha256:ebea4a8517f64d5a4531ba205d5565bd25838eb1996fa7d88195f7c6b981258b`), with
`postgres:15.7-alpine`, `valkey/valkey:7.2.11-alpine` and `rabbitmq:3.13.6-management-alpine`,
the images of `deployments/cli/community/docker-compose.yml`. The code of each finding is the same
on the default branch `preview` at `707d1fb274` (2026-12-14). The runs used hydo built from the
campaign's tree (0.10.0 and the milestones after it) on hvx.

## The promises

Unconfirmed by the owner; taken from Plane's API documentation and code:

- A work item, a state change, a comment or a delete that the API acknowledged stays as the API
  answered.
- A create with an `external_id` and `external_source` that already exist answers 409 with the
  existing work item's id (the API's documented duplicate check, which integrations use to send
  a request again safely). So a request sent again makes no second work item or comment.
- A project's work item numbers (`sequence_id`, shown as `HY-12`) are unique.
- Each created work item gets one "created" activity, which the worker writes in the background.

## The project

`hydo/hydo.yaml` is written by hand from `deployments/cli/community/docker-compose.yml` and its
`variables.env`. The changes are listed at the top of `hydo/hydo.yaml`:

- The services that the API path does not need are left out: the web app's servers (`web`,
  `space`, `admin`, `live`), the proxy (the client calls the API on its port) and MinIO (no
  command uploads a file).
- The one-shot migrator's `manage.py migrate` runs at the start of the `api` service, before the
  image's entrypoint script, which waits for the migrations.
- `API_KEY_RATE_LIMIT` is `100000/minute` instead of `60/minute`, because the workload sends about
  3 requests a second with one API key.
- RabbitMQ's Erlang looks names up in `/etc/hosts` only, and the `api` service opens one AMQP
  connection before the entrypoint script (section "What hydo lacked").
- No restart policy, while the Compose file restarts every service (`restart_policy: condition:
  any`). No run here failed for it.
- Service names are shell identifiers in hydo, so `plane-db`, `plane-redis`, `plane-mq` and
  `beat-worker` are `plane_db`, `plane_redis`, `plane_mq` and `beat_worker`. `/etc/hosts` keeps the
  Compose names.

The guest has 3,072 MiB.

## The workload

The test client `pnc` (`../client`, Go) speaks Plane's public API (`/api/v1/`) with an API key.
`first_init` makes the user, the workspace and the API key in Django's shell of the `api` service
(the web app's sign-up does it in production), then the project `HY` through the API, which makes
the default states. The commands:

- `parallel_driver_create` and `parallel_driver_create2`: `POST .../issues/` with a name, a state
  and an `external_id`. An answer that is not certain is sent again with the same `external_id`,
  at most 3 times; a 409 that names the work item acknowledges.
- `parallel_driver_state`: `PATCH .../issues/<id>/` with another state.
- `parallel_driver_comment`: `POST .../issues/<id>/comments/` with an `external_id`, sent again
  like a create.
- `parallel_driver_delete`: `DELETE .../issues/<id>/`.
- `parallel_driver_twin`: one create sent twice at once with one `external_id`, as an
  integration that receives one event twice. One 201 and one 409 must make one work item. With
  the build parameter `twin=after` the second create goes after the first one's answer.

A 2xx acknowledges a write, and a 4xx fails it. Every other answer, a timeout and no answer
leave its outcome unknown. Each request waits 10 s for its answer.

## The checks

- `writes` (a messages check with `acked_outcome`): the read-back lists every work item of the
  project and finds each by its `external_id`. It reads each one's state and comments, and marks
  a key that two work items or two comments hold, a number that two work items share, and a
  number that differs from the one the create answered. Every acknowledged write must end as
  acknowledged, unless a later write of the same work item replaced it.
- `eventually_serves`: within 420 s of the heal, Plane takes a new work item.
- `eventually_activity`: within 420 s of the heal, every acknowledged new work item that exists
  has exactly one "created" activity.
- `final_unique`: at the end, no two work items of the project, and no two comments of a work
  item, hold one external id. It also judges the creates whose answer was not certain, which the
  `acked_outcome` claim does not judge: such a create may have made its work item or not, but
  never two.

## Without faults, and the regressions

`disk=none | run` with `--set twin=after` passed twice with `fp=c387ed8f0367e19c`: every
acknowledged create, state change, comment and delete ended as acknowledged, `eventually_activity`
and `eventually_serves` held, and each of the 17 twin pairs was answered 201 and 409. With the
default `twin=both` the same run fails `final_unique` (finding 1).

| regression | finding | verdict | fingerprint |
|---|---|---|---|
| `two-work-items-from-one-create-sent-twice-at-once.schedule` | 1 | VIOLATION `[unique]` | `95b477e9baa57a09`, twice |
| `second-work-item-from-a-create-sent-again.schedule` (`twin=after`) | 1 | VIOLATION `[unique]` | `b2a47d833a132af2`, twice |
| `create-answered-500-during-a-rabbitmq-outage-is-saved.schedule` (`twin=after`) | 2 | VIOLATION `[activity]` | `8d224a3b3575eaa0`, twice |
| `api-does-not-start-after-a-power-cut-after-its-restart.schedule` (`twin=after`) | 3 | VIOLATION service cannot recover (api) | `9a1383907b23de8b`, twice |

The fingerprints are those of the final client: `hydo repro --regressions` for the first, and
`hydo run` of the schedule on a build with `--set twin=after` for the others (`hydo repro`
leaves out a regression that needs other build parameters).

## What was found

### 1. New: a create sent again with the same external_id makes a second work item

**What breaks.** Plane's API documents `external_id` and `external_source` on a create as its
duplicate check: a second create with the same pair answers 409 with the existing work item's
id. Two creates with one pair that Plane answers at the same time both answer 201, and the
project then has two work items for one external item, with two numbers.

**The evidence.** Without faults and with the Compose file's one API worker, `disk=none | run`
fails `final_unique` with `fp=95b477e9baa57a09` twice on the final client: every one of the 17 pairs of
`parallel_driver_twin` was answered 201 and 201, and 9 external ids end with two work items
(the other pairs lost one of their work items to a later delete). With `--set twin=after`, where the second create goes after the first one's
answer, all 17 pairs were answered 201 and 409 and the run passed (`fp=c387ed8f0367e19c`). With two API
workers, `disk=none | run P=plane_db@11+15` (PostgreSQL stops for 15 s) fails
`writes.acked-outcome` with `fp=04a176793bafc9b0` three times: the client sends a create
again after its 10 s timeout, and when PostgreSQL goes on, every queued try makes a work item.
In the database at the end, 20 work items share 7 external ids. With the default one worker,
the same pause (`--set twin=after`, so that only the retries count) fails `final_unique`: 9
external ids hold 2 or 3 work items, and one comment's external id holds 3 comments
(`fp=b2a47d833a132af2` twice).

**The cause.** `apps/api/plane/api/views/issue.py:549-574`, `IssueListCreateAPIEndpoint.post`,
looks for a work item with the pair, answers 409 when there is one, and otherwise calls
`serializer.save()`. The look and the insert are not atomic, and the `Issue` model has no unique
constraint on the project, the source and the id (`apps/api/plane/db/models/issue.py:162-178`).
The comment create has the same look before its insert (`issue.py:1559-1586`). The code is the
same on `preview`.

**How realistic.** An integration that receives one event twice (a webhook delivered again),
or that sends a create again after its own timeout while Plane still answers the first one,
makes a second work item on a default installation. Once two work items hold one pair, a
lookup by the pair answers 500 (#10389).

### 2. New: a create during a RabbitMQ outage answers 500, but the work item exists, without its activity

**What breaks.** While RabbitMQ is down or restarting, a create saves the work item, fails to
send the task that writes its activity, and answers 500. The work item stays, with no "created"
activity, and the notifications and webhooks that the task drives do not happen. A client that
believes the 500 and sends the create again gets a second work item, or a 409 for a create that
it was told had failed.

**The evidence.** Exploration p-exp1, seed 2 (`L=plane_mq@2+3`, a power loss of RabbitMQ's
service for 3 rounds, among other faults) fails `eventually_activity`: `d6: 0 created
activities`. The twin command's two creates of d6, one after the other, were answered 500 and
409. The directed `disk=none | run L=plane_mq@2+3` fails the same way for d6 and d9 (`fp=8d224a3b3575eaa0` twice):
d9's first try was answered `HTTP 500 {"error":"Something went wrong please try again later"}`,
and the second one 409. A kill of RabbitMQ for 3 rounds (`K=plane_mq@2+3`) fails the same
way (`fp=ec4e2a3c92dcfacf`). Seed 1 of the same exploration lost the activity of a work item created right
before a power cut of the whole guest, because Celery publishes without publisher confirms.

**The cause.** `apps/api/plane/api/views/issue.py:574-587` commits the work item
(`serializer.save()`, in Django's autocommit) and then publishes `issue_activity.delay(...)`.
When RabbitMQ does not answer, the publish raises and the view answers 500 with the work item
committed. The state change, the comment and the delete send their tasks in the same order
(`issue.py:875`, `:1589`, `:934`). The code is the same on `preview`.

**How realistic.** A restart of RabbitMQ (an upgrade, a crash of its container) while people or
integrations create work items. Every create in the window answers 500 but is saved.

### 3. New: the API does not start again after a power cut that follows its restart

**What breaks.** The API's start script runs `collectstatic` at every start, which rewrites the
static files' manifest `staticfiles.json` in the container's writable layer without a sync. A
power cut that follows an API start leaves the manifest empty, and every later start
stops in `collectstatic` with `ValueError: Couldn't load manifest 'staticfiles.json' (version
1.1)`. The API stays down until someone deletes the file.

**The evidence.** Exploration p-exp1, seed 6, failed with `service cannot recover (committed data
unrecoverable) (api)`. The directed `disk=cut | run K=api@37+2 C=40` (the API killed before
round 37, started again before round 39, the power cut before round 40) fails the same way
(`fp=9a1383907b23de8b` twice), with the `ValueError` in the recovery boot's API log. A restart 100 s of guest time before the
cut (`K=api@10+2 C=40`, `fp=2227f944a333758e`) fails the same way. Power cuts without an API
restart in the run (`disk=cut | run C=20`, and seed 5 with `C=40`) recovered.

**The cause.** `apps/api/bin/docker-entrypoint-api.sh` runs `python manage.py collectstatic
--noinput` before gunicorn. The storage is WhiteNoise's `CompressedManifestStaticFilesStorage`
(`apps/api/plane/settings/common.py:352`), whose constructor loads the manifest and raises when
it cannot parse it (Django's `storage.py:465-486`), so `collectstatic` cannot repair the file
it needs. Django's `save_manifest` deletes the manifest and writes the new one without a sync
or a rename.

**How realistic.** A restart or an upgrade of the API container, then a host crash or power loss
in the following minutes. With Docker's restart policy the API then restarts in a loop.

## The duplicate searches

Plane's issues and pull requests, on 2026-12-14: "external_id", "external_id race", "external id
unique constraint", "duplicate issues created retry", "same external_id two work items",
"idempotent create work item", "race condition", "concurrent external_id", "activity missing",
"acks_late", "celery task lost", "rabbitmq restart". Nothing names finding 1. Related: #10389
(a PATCH can give a work item another one's pair), #10195 (the comment check is per project),
#8192 (closed: duplicate numbers under concurrent creates, fixed with an advisory lock), and the
pull requests #10417, #10395, #10411 and #10208, none of which makes the create's check atomic.

## The explorations

| exploration | seeds | options | failed | causes |
|---|---|---|---|---|
| p-exp1 | 1 to 6 | `--set twin=after`, `--strategy process --storage-faults --no-shrink --workers 1` | 4 (seeds 1, 2, 3, 6) | seeds 1 and 2: finding 2; seed 3: finding 1 (a pause of the API of 5 s); seed 6: finding 3 |

A first try with two workers ended its first schedule with `the engine exited`, when the host's
memory, shared with other sessions, ran out; the exploration ran again with one worker.

The directed runs before it: kills of the worker (`K=worker@11+1`) and of RabbitMQ
(`K=plane_mq@11+2`), pauses of PostgreSQL and of the API of 15 s, and a power cut (`disk=cut |
run C=20`) lost no acknowledged write and no activity, with the client before `final_unique`.

## What hydo lacked

- **A DNS server in the guest.** Docker gives each container an embedded DNS server that answers
  at once for a name it does not know. The guest has none, so musl's resolver waits its full
  timeout of 5 s for such a name. RabbitMQ's Erlang looked a name up during every AMQP
  handshake, each handshake took 5.0 s (`accepting AMQP connection` at 10:03:53.52, `user
  'plane' authenticated` at 10:03:58.53), and Celery's broker timeout of 4 s failed. The API's
  start script then stopped at `configure_instance`, and the diagnosis named only `kombu`'s
  `timed out`. The example makes Erlang look names up in `/etc/hosts` only (`ERL_INETRC`), and
  with that change the API started and the runs passed.
- **A readiness probe as the image's user.** `hydo-oci` runs the probe as root. The first probe,
  `rabbitmq-diagnostics`, made RabbitMQ's Erlang cookie as root before the server did, and the
  server, which runs as the user `rabbitmq`, stopped with `eacces` on the cookie. The probe now
  runs through `su-exec rabbitmq`.
- **Service names with a hyphen.** Compose's `plane-db` and `beat-worker` must be renamed, because
  a service name is a shell identifier in hydo; `/etc/hosts` keeps the Compose names.
- **The output of the setup and of the final command** (open item 225): `first_init`'s and the
  read-back's are not kept in the run directory.
- **Regressions with other build parameters.** `hydo repro --regressions` leaves out a
  regression whose `# params:` differ from the image's, so three of the four regressions were
  replayed with `hydo run` on a second build (`--set twin=after`).

Milestone 431 (tentative number) closes the DNS wait (`guest.resolv_conf`), the probe as root
(`guest.ready_as_user`), the hyphenated names (`aliases:`), and the replay of the regressions with
other build parameters (a build in `.hydo/params-twin-after`). It adds the claim `effects:
at-most-one` for what `final_unique` judges. The folder keeps its workarounds, so its recorded
values stay; the two keys are defaults from the fingerprint epoch 8.

## The API consistency check (Milestone 571, tentative number)

`consistency/hydo/` runs the same services with hydo-drive's consistency workload: `pnc init`
makes the user and the API key, `hydo-drive init` makes a project, and three clients at once
create, update, read, list and delete its work items. The check `api.r0` (`type:
api-consistency`) judges what they saw. On hvx two runs without faults gave `8431d73c7800d371`
with 96 reads judged, and seeds 1 to 20 found nothing. `docs/design/api-consistency.md` has the
numbers.

At the fingerprint epoch 12 (Milestone 578, tentative number), with the re-pinned hydo-drive
(`f72e324a…`) and the programs of the epoch 12's pass over the published 0.16.0 Linux release, two
runs without faults on hvx gave `6ae2945da1593895` with 96 reads judged. The seeds 1 to 20 were not
run again.

## Summary (moved from AGENTS.md)

**Plane with PostgreSQL, Valkey and RabbitMQ (M425, tentative number).** Plane 1.5.1 runs with
PostgreSQL 15.7, Valkey 7.2.11 and RabbitMQ 3.13.6 from the official images in one hvx guest of
3,072 MiB, in `hydo/onboard/examples/plane` (RESULTS.md), in the shape of
`deployments/cli/community/docker-compose.yml` without the web app's servers, the proxy and
MinIO: the API, the Celery worker and Celery beat run from the backend image. A Go client
creates work items and comments with an `external_id`, sends an uncertain create again with the
same one, changes states, deletes work items, and sends one create twice at once. A messages
check with `acked_outcome`, `final_unique` and `eventually_activity` judge them. Three
candidates, not posted:

- New: two creates with one `external_id` that Plane answers at the same time both make a work
  item, so the API's duplicate check does not hold; without faults when one event arrives twice
  (`disk=none | run`), and for every retry behind a slow PostgreSQL
  (`disk=none | run P=plane_db@11+15`).
- New: a create during a RabbitMQ outage answers 500 but saves the work item, without its
  activity, because the API commits before it publishes the task (`disk=none | run
  L=plane_mq@2+3`).
- New: the API does not start again after a power cut that follows its restart, because its
  start script rewrites `staticfiles.json` without a sync (`disk=cut | run K=api@37+2 C=40`).

Open item 227 has what is left.
