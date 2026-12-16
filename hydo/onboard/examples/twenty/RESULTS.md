# Twenty under hydo: the open CRM with PostgreSQL and Redis

Twenty (github.com/twentyhq/twenty) is an open CRM in TypeScript (NestJS). A team keeps its
companies, people and opportunities as records, and each workspace has its own tables in
PostgreSQL. A worker runs the background jobs from Redis. This example runs Twenty as
`packages/twenty-docker/docker-compose.yml` deploys it, in one guest of hvx on the bare-metal
machine, and looks for bugs that nobody reported.

## The short answers

SHORT_PLACEHOLDER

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
(`fp=587941381a43b8c3`).

## What was found

FOUND_PLACEHOLDER

## The explorations

EXPLORATIONS_PLACEHOLDER

## How far `hydo onboard --auto` got

AUTO_PLACEHOLDER

## What hydo lacked

- The import turns an unset `${VAR}` into an empty string, as Docker Compose does, and does not
  offer the repository's `packages/twenty-docker/.env.example`, which Twenty's guide copies.
  The server stops with `Config variables validation failed` (`SERVER_URL`, `STORAGE_TYPE`).
- The plan chose `POST /rest/ai/generate-text`, a text generator. Twenty's REST API for records
  (`/rest/companies` and the others) is made from the workspace's metadata at run time, so no
  scan of the repository finds it.
- The sign-up is a chain of GraphQL mutations with a session cookie. A request with the cookie
  must opt in with the header `X-Twenty-Session-Cookie` and send the server's own origin. A
  plan of `hydo-drive` has neither cookies across setup lines nor such headers.
- `hydo build` warned that the image gives `/app/.local-storage` to its user, but `--auto`
  added no tmpfs there.
- The readiness wait of the import came from the Compose healthcheck. The first start's
  migrations under hvx took longer.
