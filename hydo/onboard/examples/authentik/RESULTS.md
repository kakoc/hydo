# authentik under hydo: the identity provider with PostgreSQL

authentik (github.com/goauthentik/authentik) is an identity provider: it keeps users, groups and
API tokens, and it signs users in to other applications. Its server (Django behind a Rust front
program) answers the API, and its worker runs background tasks from a queue in PostgreSQL. Since
2025.10 it needs no Redis. This example runs authentik as its `lifecycle/container/compose.yml`
runs it, in one guest of hvx on the bare-metal machine, and looks for bugs that nobody reported.

## The short answers

- **What was found?** No candidate in two rounds of exploration (section "The explorations").
- **What held?** Every acknowledged user, group, membership, deactivation and deletion. No
  token authenticated after its revocation, after its user's deletion or deactivation, or after
  its expiry, and every live token authenticated. This held under kills, graceful stops,
  pauses, network faults, power cuts, and clock steps of up to 30 days.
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

`disk=none | run` passed with `fp=2377179ccbe667a0`: 32 acknowledged changes held, and every
probe of 10 tokens answered as the token's state says.

## What was found

No candidate. The checks held in every schedule of both rounds and in the directed runs with a
clock step forward past the tokens' expiry (`disk=none | run T=20:150`, `fp=39205711d0a9cdec`)
and back (`T=25:-150`, `fp=5c1e340508f797d9`).

## The explorations

On hvx, `--strategy process --no-shrink --workers 2`:

| round | seeds | failures | what the schedules held |
|---|---|---|---|
| 1 | 1-20 | 0 | kills and graceful stops of the server, the worker and PostgreSQL, pauses, network loss and delay, power cuts at the end of the workload, clock steps of up to 30 days |
| 2 | 21-50 | 0 | the same kinds: 20 kills, 23 pauses, 19 network faults, 7 power cuts and 22 clock steps in 30 schedules |

Round 1 took 22 minutes and round 2 took 32 minutes. The first try of round 1, with a guest
of 4,096 MiB, failed every schedule at the start with `HVX_SET_DISK: Out of memory`, because
other sessions held the machine's memory. The guest then went down to 2,560 MiB. The second
round added more seeds, and the directed runs added clock steps past the tokens' expiry. Round 2
stayed at about 8 probes and 10 tokens per run, which leaves few chances for a probe to fall
right after a revocation.

## What hydo lacked

- **AWS-LC in FIPS mode.** The image's entrypoint `ak` stops in the guest at once: `AWS-LC FIPS
  failure caused by: CPU Jitter entropy RNG initialization failed` (exit status 134). It is the
  cause that `hydo guide hazards` names for Go programs in FIPS mode, but the hazard names Go
  only, and a compiled Rust program has no switch to turn the mode off. The example runs the
  Python programs instead, without `ak`'s proxy, its static files, and its embedded outpost.
- **Programs that signal their parent.** gunicorn's `when_ready` in
  `lifecycle/gunicorn.conf.py` sends SIGUSR1 to its parent, and `lifecycle/worker_process.py`
  sends SIGUSR2. A service's parent is hydo's runner: the first run failed with
  `PermissionError: [Errno 1] Operation not permitted`, and gunicorn exited. A shell script now
  stays the parent of each. `hydo build --check` did not warn.
- **The worker's readiness.** The worker answers on no port, so its `ready:` is `true` and
  `first_init` waits for the bootstrap token that the worker's blueprint makes.

## Summary (moved from AGENTS.md)

**authentik with PostgreSQL (M426, tentative number).** authentik 2026.11.0 runs with PostgreSQL
16 from the official images in one hvx guest of 2,560 MiB, in `hydo/onboard/examples/authentik`
(RESULTS.md), in the shape of `lifecycle/container/compose.yml`. The image's entrypoint `ak`
stops in the guest (AWS-LC in FIPS mode), so the server and the worker run the Python programs
that `ak` starts. A Go client changes users, groups and API tokens and probes each token, judged
by the token's state. No candidate in 50 explored schedules. Open item 228 has what is left.
