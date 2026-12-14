# Plane under hydo: the project tracker with PostgreSQL, Valkey and RabbitMQ

Plane (github.com/makeplane/plane) tracks work items, their states and their comments. Its API is
a Django program under gunicorn. It keeps its rows in PostgreSQL, its cache and rate limits in
Valkey (a Redis fork), and sends its background tasks through RabbitMQ to a Celery worker; Celery
beat sends the periodic ones. The worker writes each work item's activity (the history that the
web app shows) and the notifications. This example runs Plane's API path as its self-hosting
Compose file runs it, in one guest of hvx on the bare-metal machine, and looks for bugs that
nobody reported.

## The short answers

- **What was found?** FINDINGS
- **What held?** HELD
- **What did hydo lack?** LACKED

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
