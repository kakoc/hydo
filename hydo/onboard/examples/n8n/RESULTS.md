# n8n under hydo: webhook workflows with PostgreSQL

n8n (github.com/n8n-io/n8n) is a workflow automation platform. A workflow is a graph of nodes
that a trigger starts, for example a webhook call. n8n saves every execution of a workflow in its
database, and a Wait node parks an execution there until its time comes. This example runs n8n
with PostgreSQL from the official images in one guest of hvx on the bare-metal machine, and looks
for bugs that nobody reported.

## The short answers

SHORT

## The version

n8n 2.49.9, the newest stable release on 2026-11-30 (tag `n8n@2.49.9`, commit `a201f1a`), from
the official image `n8nio/n8n:2.49.9` (amd64
`sha256:928aece384343f401b41254deb749773ac0eae50a2b9cbd54b130833746d0894`), with PostgreSQL 16.16
from the official image `postgres:16.16`. The runs used the released hydo 0.9.0 on hvx.

## The promises

Unconfirmed by the owner; taken from n8n's documentation of the Webhook node, the Wait node and
the executions list:

- A webhook that responds "When Last Node Finishes" answers after the workflow ran, so an answer
  200 means that the workflow's last node ran.
- A webhook that responds "Immediately" answers when n8n has created the execution. That
  execution then appears in the executions list, and it ends: with success, or as failed (error,
  crashed or canceled), visible to the user.
- A Wait node keeps the execution in the database, and n8n resumes it at its time, also after a
  restart.
- n8n marks an execution that a crash interrupted as crashed when it starts again.

## The project

`../docker-compose.yaml` has the shape of n8n's own Docker Compose setup with PostgreSQL
(n8n-io/n8n-hosting, "withPostgres"): one n8n main in the regular execution mode, its database in
PostgreSQL, and n8n's files in a volume of their own. `hydo compose` imported it. The changes are
listed at the top of `hydo/hydo.yaml`:

- each service's data directory is an ext4 file system of its own (`storage:`), the target of
  `L=`; PostgreSQL's `PGDATA` is a directory below that file system's root;
- n8n starts through `hydo/n8n/start.sh`, which imports the test's two workflows and their
  credential once and publishes the workflows, as a user does in the editor;
- n8n's root is writable, as a container's is, because n8n writes its static assets into
  `/home/node/.cache` at every start;
- the readiness check asks n8n's `/healthz/readiness` with the test client;
- telemetry, version notifications and templates are off: the guest has no network.

The image `n8nio/n8n:2.49.9` has zstd-compressed layers, which hydo-build 0.9.0 cannot read.
`hydo/fetch-images.sh` makes them plain with `hydo/unzstd-layers.sh` (see "What hydo lacked").
The guest has 3,072 MiB.

## The workload

The two workflows (`hydo/n8n/workflows.json`) insert one row with the call's id into the table
`effects` of the database, through a Postgres node with an imported credential:

- `hydo sync`: a Webhook that responds when the last node finishes, then the insert;
- `hydo async`: a Webhook that responds immediately, then a Wait node of 2, 20 or 75 s (the
  seed picks), then the insert.

The test client `n8c` (`../client`, Go, net/http, one request per command, no retries) calls them:
`parallel_driver_sync` and `parallel_driver_async`, each with an id `q<cmd>z` of its own. An
answer 200 acknowledges a call, and a 404 (the webhook is not registered, so n8n started
nothing) fails it. Every other answer, a timeout and no answer leave its outcome unknown. The
client reads the executions and the effects with `psql` in the PostgreSQL image.

## The checks

- `calls` (a messages check with `acked_outcome`): the read-back waits until n8n is ready and no
  execution is new, running or waiting (up to 300 s). An acknowledged sync call must have its
  effect. An acknowledged async call must have its effect, or an execution that ended as error,
  crashed or canceled. A call that n8n refused must have no effect.
- `final_once`: no call's workflow inserted its row twice.
- `eventually_settled`: within 300 s of the heal, no execution is new, running or unknown, and no
  waiting execution is more than 90 s past its time (n8n looks for due waits every 60 s).
- `eventually_serves`: within 180 s of the heal, a sync call is answered 200.
