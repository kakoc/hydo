# Chatwoot under hydo: the customer support platform with PostgreSQL and Redis

Chatwoot (github.com/chatwoot/chatwoot) is a customer support platform in Ruby on Rails. A
website's chat widget, an e-mail inbox or an API inbox brings each customer's messages into a
conversation, and the support team's agents reply and resolve the conversation. Sidekiq runs the
background jobs from Redis. This example runs Chatwoot as its
`docker-compose.production.yaml` deploys it, in one guest of hvx on the bare-metal machine, and
looks for bugs that nobody reported.

## The short answers

SHORT_PLACEHOLDER

## The version

Chatwoot 4.20.3, the newest release, from the image `chatwoot/chatwoot:latest` (linux/amd64
`sha256:cb3f829621f946d98104d0d9af79f569fa48dfe9664070e3d3e57284b1b58098`), with
`pgvector/pgvector:pg16` and `redis:alpine`. The source was read at the tag `v4.20.3` and on the
default branch `develop` at `72d6ab4` (2026-12-16).

## The promises

- A message that the API answered `200` for is in its conversation.
- A conversation has the status of the last status change that the API acknowledged.
- A resolved conversation whose contact writes again is open again, so that an agent sees the
  new message among the open conversations (`Message#reopen_conversation`).

## The workload

The test client `cwc` (`client/`, Go, standard library only) works as a chat widget and an
agent. `first_init` makes the account `hydo`, its administrator and an API inbox with one `rails
runner` in the rails container. Each command `parallel_driver_conversation` makes a contact and
a conversation through the client API of the inbox
(`/public/api/v1/inboxes/<inbox>/contacts/...`). The contact writes one or two messages, and
the agent replies through the agent API (`/api/v1/accounts/<account>/conversations/<id>/messages`
with the administrator's access token). In two commands of three, the agent then resolves the
conversation (`toggle_status`), and in three of four of those the contact writes again.

## The checks

- `writes` (a messages check with `acked_outcome`): `cwc readback` reads the messages and the
  conversations' statuses from PostgreSQL (`psql` in the postgres container).
- `final_reopen`: a conversation whose contact wrote after an acknowledged resolve is open,
  when PostgreSQL holds that message, whatever answer the message got.
- `eventually_serves`: within 300 s of the heal, a contact's new message is stored and listed.

## Without faults

`disk=none | run` passed: 46 commands, 250 acknowledged writes read back, and 27 conversations
that a contact's message reopened (`fp=abf26ff01c48737c`).

## What was found

FOUND_PLACEHOLDER

## The explorations

`hydo explore --seeds 1-20 --strategy process --no-shrink` took 46 minutes with one worker,
about 115 s for each run. All 20 schedules passed. They held 14 kills or graceful stops, 9
network faults, 4 one-way network faults, 17 pauses, 7 power cuts and 16 clock steps, on every
service. PostgreSQL syncs each commit, and Chatwoot answers after its commit, so no acknowledged
message or status was lost.

AIMED_PLACEHOLDER

## How far `hydo onboard --auto` got

`hydo onboard --auto` ran in a copy of the tag `v4.20.3` with `--compose
docker-compose.production.yaml`, the file of Chatwoot's guide for Docker.

The first time it stopped in the import, 1 second after the start: the Compose file reads
`env_file: .env`, and the copy has only `.env.example`. Docker Compose stops there too, and
Chatwoot's guide says to copy `.env.example` to `.env` and to set `SECRET_KEY_BASE`,
`POSTGRES_PASSWORD` and `REDIS_PASSWORD`. After these steps by hand, it stopped at step 4 of 5,
9 minutes 56 seconds after the start:

| step | what happened | time |
|---|---|---|
| 1, the client | redis got a resource with `ack save`. The service `base` got the OpenAPI description's `POST /platform/api/v1/accounts` (`swagger/swagger.json`). rails, sidekiq and postgres got none. | under 1 s |
| 2, the images | The images were fetched by digest; the disk would pass 4096 MiB, so `data.size_mib` went from 1024 to 512. | 32 s |
| 3, the build | The image was built: root 3328 MiB, data 512 MiB. | 396 s |
| 4, the run without faults | `base` ran the image's default command, which ended at once ("Switch to inspect mode."), and the run stopped with `ERROR service start (base)`. | 137 s |

## What hydo lacked

- The import stops when an `env_file` is missing. It does not offer the repository's
  `.env.example`, which is what the project's guide copies.
- The Compose file's `base` service holds only the settings that rails and sidekiq share
  (`base: &base`). Docker starts it, and it exits; Compose goes on. The import makes it a
  service, and its exit stops the run.
- The import gave sidekiq the image's port 3000 and a readiness check of that port, but sidekiq
  listens on no port.
- `pgvector/pgvector:pg16` is PostgreSQL, but the plan writer does not know the image, so the
  database got no `hydo-sql` workload.
- The plan chose the Platform API for `base`, a service without a port. That API needs a
  platform app's token, which only a super admin makes. rails got no resource, although the
  route scan reads Rails routes.
- Chatwoot's guide runs `rails db:chatwoot_prepare` once before the first start. The
  entrypoint does not, and `--auto` does not know the step.
- The entrypoint `docker/entrypoints/rails.sh` runs `bundle install`, which writes into the
  image's tree; hydo's build warns that `/usr/local/bundle` is not writable.
