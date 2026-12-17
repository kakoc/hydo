# Twenty under hydo: the open CRM with PostgreSQL and Redis

Twenty (github.com/twentyhq/twenty) is an open CRM in TypeScript (NestJS). A team keeps its
companies, people and opportunities as records, and each workspace has its own tables in
PostgreSQL. A worker runs the background jobs from Redis. This example runs Twenty as
`packages/twenty-docker/docker-compose.yml` deploys it, in one guest of hvx on the bare-metal
machine, and looks for bugs that nobody reported.

## The short answers

- **What was found?** One candidate, not posted: a REST write that waits too long for
  PostgreSQL's answer is answered 400, a client error, and it took effect (section "What was
  found").
- **What held?** Every acknowledged create, rename and delete under kills, graceful stops,
  pauses, network faults, power cuts and clock steps, but for the writes of finding 1 (section
  "The explorations").
- **How far did `hydo onboard --auto` get?** Step 4 of 5 both times: without the guide's `.env`
  the server stopped on empty settings after 9 minutes 52 seconds, and with it the readiness
  wait ended during the first migrations after 8 minutes 28 seconds (section "How far `hydo
  onboard --auto` got").
- **What did hydo lack?** The `.env.example` of the guide, a mount for the image's `VOLUME`, a
  route scan that reaches an API made at run time, and a sign-up with cookies (section "What
  hydo lacked").

## The version

Twenty 2.72.0, the newest tag (`twenty/v2.72.0`, `3651ee27`, 2026-12-14), from the image
`twentycrm/twenty:latest` (linux/amd64
`sha256:c3df1f29c61b62958e31c806f1e735cc9891455e01194cd05ce45c2060780fa6`, whose environment
has `APP_VERSION=v2.72.0`), with `postgres:16` and `redis:latest`. The project's release tags
are named `twenty/v<version>`; the plain tags `v2.x` are older.

## The promises

- A company that the REST API answered `2xx` for is there, with the name of its last
  acknowledged rename.
- A delete that the API acknowledged stays.
- The API's `totalCount` is the number of companies that it lists.

## The workload

The test client `twc` (`client/`, Go, standard library only) signs up as the sign-up page does.
The GraphQL mutations `signUp`, `signUpInNewWorkspace` and `getAuthTokensFromLoginToken`
answer with a session cookie. The client then activates the workspace and makes an API key with
the role Admin (`createApiKey`, `generateApiKeyToken`). Each command `parallel_driver_company`
then makes one company through `POST /rest/companies`, renames it once or twice (`PATCH`), and in
one command of four deletes it (`DELETE`, which keeps the row with `deletedAt`).

## The checks

- `writes` (a messages check with `acked_outcome` and `effects: at-most-one`): `twc readback`
  reads the workspace's table `company` from PostgreSQL.
- `final_count`: the REST API's `totalCount`, the companies that it lists page by page, and the
  rows without `deletedAt` are one number.
- `eventually_serves`: within 300 s of the heal, a new company is made and read back.

## Without faults

`disk=none | run` passed: 46 commands, 131 acknowledged writes read back
(`fp=402625fca7da9794`).

## What was found

### 1. New: a REST write that hits the database's read timeout is answered 400, and it took effect

A database read timeout becomes the code `QUERY_READ_TIMEOUT`
(`packages/twenty-server/src/engine/workspace-query-executor/error-handling/compute-workspace-query-executor-exception.util.ts:65`).
It is no `HttpException`, so the REST filter answers 400
(`packages/twenty-server/src/engine/api/rest/rest-api-exception.filter.ts:27-28`, with the
comment "should actually default to 500"). The lines are the same on `main` at `b3c6cf1a`. The
statement can have committed when the server stops waiting, so a 400, which says that the
request was wrong and had no effect, is not true then.

| schedule | verdict | fingerprint |
|---|---|---|
| seed 7: `disk=none \| run P=server@24+2 T=11:-2592000 O=db-server@3-8:resp:loss,74% W=740c6cfa,p1,q1,r1000` | VIOLATION `writes.acked-outcome`: two renames and a delete answered 400 were in PostgreSQL (3 of 72) | `2a024e26ac62122b` (three times, with the earlier client) |
| `disk=none \| run O=db-server@3-8:resp:loss,74% W=740c6cfa,p1,q1,r1000` | VIOLATION `writes.acked-outcome`: a rename answered 400 was in PostgreSQL (1 of 71) | `c65cf29fab5c968d` (twice) |
| `disk=none \| run W=740c6cfa,p1,q1,r1000` | OK | `1651f325226c1110` (earlier client) |

Issue #6300 ("400 instead of 500 for query read timeout", closed as completed in 2025) reported
the status for a `GET`. The searches are in the candidate's file, outside the repository.
`regressions/write-answered-400-but-applied.schedule` replays it.

Two runs with the earlier client also failed `final_count`: the REST list held 28 companies,
and its `totalCount` and PostgreSQL 27 that are not deleted. The final client, whose count
check names each company, did not see it again, so the extra company is not known.

## The explorations

`hydo explore --seeds 1-20 --strategy process --no-shrink` took 86 minutes with one worker,
about 190 s a run. The schedules held 15 kills or graceful stops, 10 network faults, 5 one-way
network faults, 19 pauses, 7 power cuts and 18 clock steps. 18 passed, and no power cut lost an
acknowledged write. Two failed:

- Seed 7 broke `writes.acked-outcome`: finding 1. The exploration ran it again and got the
  same fingerprint, `2a024e26ac62122b`.
- Seed 13 (`K=redis@21+7 N=server-worker@8-11:loss,23% P=redis@16+1 T=5:-3600`) ended in
  `ERROR TIMEOUT check`: after Redis's kill, the server answered no create within the client's
  60 s, and a check ran out of time. A run with only `K=redis@21+7` gave the same
  error (`c90de4536f48ad58`). Twenty recovered: `eventually_serves` passed 0.12 s after the heal,
  and the read-back and the count held. Each create during Redis's absence waited for the
  client's 60 s, so the workload took 1,006 s, and the checks ran past `workload.timeout`
  (1,200 s). It is the example's time budget, not a candidate.

An earlier exploration ran before the example mounted a folder at Redis's `/data`. Redis then
refused its writes after a failed snapshot (`MISCONF`), and two of its first five runs ended in
`ERROR agent lines full` from the logged refusals. It was stopped.

## How far `hydo onboard --auto` got

`hydo onboard --auto` ran in a copy of the tag `twenty/v2.72.0` with `--compose
packages/twenty-docker/docker-compose.yml`. It stopped at step 4 of 5 both times:

| run | what happened | time from the start |
|---|---|---|
| the Compose file as it is | step 1: redis got a resource with `ack save` and the database `hydo-sql`'s workloads; the server and the worker got none. Step 2 took 7 s, step 3 (the build: root 2880 MiB, data 1024 MiB after `--auto` made it smaller) 154 s. Step 4: the server stopped with `Config variables validation failed`, because `SERVER_URL` and `STORAGE_TYPE` were empty. | 9 min 52 s |
| after the guide's step: `.env` from `.env.example` with an `ENCRYPTION_KEY` | the same plan; step 3 took 133 s. Step 4: the import's readiness check (the Compose healthcheck, 160 s) gave up while the first start's migrations ran. | 8 min 28 s |

An earlier pair of runs in a copy of the plain tag `v2.9.0`, an older line, stopped at the same
places in 12 minutes 34 seconds and 17 minutes 33 seconds. There the plan chose `POST
/rest/ai/generate-text`.

## What hydo lacked

- The import turns an unset `${VAR}` into an empty string, as Docker Compose does, and does not
  offer the repository's `packages/twenty-docker/.env.example`, which Twenty's guide copies.
  The server stops with `Config variables validation failed` (`SERVER_URL`, `STORAGE_TYPE`).
- The plan found no write route for the server. Twenty's REST API for records
  (`/rest/companies` and the others) is made from the workspace's metadata at run time, so no
  scan of the repository finds it.
- `redis:8` declares `VOLUME /data`, and the Compose file mounts nothing there, so Docker makes
  an anonymous volume. The import gives no mount, so Redis cannot write its snapshot, and then
  refuses every write (`MISCONF`). The example mounts a folder of the data disk there.
- The sign-up is a chain of GraphQL mutations with a session cookie. A request with the cookie
  must opt in with the header `X-Twenty-Session-Cookie` and send the server's own origin. A
  plan of `hydo-drive` has neither cookies across setup lines nor such headers.
- `hydo build` warned that the image gives `/app/.local-storage` to its user, but `--auto`
  added no tmpfs there.
- The readiness wait of the import came from the Compose healthcheck. The first start's
  migrations under hvx took longer.

## Summary

Twenty 2.72.0 (Milestone 436, tentative number): `hydo/onboard/examples/twenty` (RESULTS.md).
The server, the worker, PostgreSQL and Redis, as `packages/twenty-docker/docker-compose.yml`
runs them after the guide's `.env`, with a folder at Redis's `/data`. A Go client signs up
through GraphQL and writes companies through the REST API with an API key; the checks read every
company back from PostgreSQL and compare the API's count. One candidate, not posted:

- New: a write that waits too long for PostgreSQL's answer is answered 400, and it took effect
  (`O=db-server@3-8:resp:loss,74%`).

Open item 239 has what `hydo onboard --auto` lacked.
