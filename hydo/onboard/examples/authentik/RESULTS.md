# authentik under hydo: the identity provider with PostgreSQL

authentik (github.com/goauthentik/authentik) is an identity provider: it keeps users, groups and
API tokens, and it signs users in to other applications. Its server (Django behind a Rust front
program) answers the API, and its worker runs background tasks from a queue in PostgreSQL. Since
2025.10 it needs no Redis. This example runs authentik as its `lifecycle/container/compose.yml`
runs it, in one guest of hvx on the bare-metal machine, and looks for bugs that nobody reported.

## The short answers

- **What was found?** FILL
- **What held?** FILL
- **What did hydo lack?** The image's entrypoint `ak` cannot start in the guest: its AWS-LC
  library in FIPS mode fails its CPU jitter entropy test. Two Python programs tell their parent
  with a signal that they are ready, and the parent of a service is hydo's (section "What hydo
  lacked").

## The version

authentik 2026.11.0, the newest release on 2026-12-14 (tag `version/2026.11.0`, 2026-12-03),
from the image `ghcr.io/goauthentik/server:2026.11.0` (amd64
`sha256:8c0a4d243e1edd6ecb31b3147e9b799a3a85ce8c4d675d1ef1a2de450dec14b1`), with
`postgres:16-alpine`, the images of `lifecycle/container/compose.yml`. The runs used hydo built
from the campaign's tree (0.11.0 and the milestones after it) on hvx.

## The promises

Unconfirmed by the owner; taken from authentik's documentation and API:

- A user, a group, a membership or a deactivation that the API acknowledged stays.
- A token whose deletion the API acknowledged, a token of a deleted or deactivated user, and an
  expired token never authenticate.
- An API token authenticates until it expires.
- authentik serves the API again after a fault heals.

## The project

`hydo/hydo.yaml` is written by hand from `lifecycle/container/compose.yml`. The changes are
listed at the top of `hydo/hydo.yaml`:

- The image's entrypoint is `dumb-init -- ak`, and `ak` is a Rust program built with AWS-LC in
  FIPS mode. In the guest it stops at once with `AWS-LC FIPS failure caused by: CPU Jitter
  entropy RNG initialization failed` (exit status 134), as Go programs in FIPS mode do (`hydo
  guide hazards`). The services therefore run the Python programs that `ak` starts, with the
  steps of `src/boot.rs`: wait for the database, run the migrations, then gunicorn with the
  image's `lifecycle/gunicorn.conf.py` (the server) or one `lifecycle.worker_process` (the
  worker). gunicorn listens on port 9000 itself, where `ak server` puts its own proxy in front
  of a unix socket; that proxy also serves the static files and the embedded outpost, which
  this example does not use.
- gunicorn and the worker process each send their parent a signal when they are ready (SIGUSR1
  and SIGUSR2). A small shell script stays their parent, ignores that signal, and passes a
  graceful stop on, as `ak` does.
- The worker runs as the user authentik (1000), as `ak` makes it, and has no Docker socket.
- The bootstrap admin and its API token come from `AUTHENTIK_BOOTSTRAP_PASSWORD` and
  `AUTHENTIK_BOOTSTRAP_TOKEN`, authentik's automated install, which also needs
  `AUTHENTIK_WEB__BASE_URL`.

The guest has 2,560 MiB; the services' peaks add up to about 900 MiB.

## The workload

The test client `akc` (`../client`, Go) speaks the API with the bootstrap token. `first_init`
waits for the token and sets the tenant's `default_token_duration` to 2 minutes, so that API
tokens expire within a run. The commands:

- `parallel_driver_user` and `user2`: a new user. `parallel_driver_group`: a new group.
- `parallel_driver_member`: an acknowledged user added to an acknowledged group.
- `parallel_driver_deluser` and `parallel_driver_disable`: the deletion or the deactivation of
  an acknowledged user.
- `parallel_driver_token` and `token2`: an API token of an acknowledged user, and its key.
- `parallel_driver_revoke`: the deletion of an acknowledged token.
- `parallel_driver_probe` and `probe2`: one token's `GET /api/v3/core/users/me/`, judged by the
  token's state when the probe starts.

## The checks

- `final_state`: every acknowledged user, group, membership and deactivation holds, every
  acknowledged deletion of a user holds, and no refused user or group is there.
- `final_tokens`: no probe authenticated a token after its acknowledged revocation, after its
  user's acknowledged deletion or deactivation, or more than 2 s after its expiry; no probe of a
  live token was refused more than 2 s before its expiry. The check probes every token once more.
- `eventually_serves`: within 240 s of the heal, authentik creates a user and reads it back.

## Without faults

`disk=none | run` passed with `fp=11ab685c9cca0c67`: 32 acknowledged changes held, and every
probe of 10 tokens answered as the token's state says.

## What was found

FILL

## The explorations

FILL

## What hydo lacked

FILL

## Summary (moved from AGENTS.md)

FILL
