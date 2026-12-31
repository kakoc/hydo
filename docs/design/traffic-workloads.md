# Workloads from an app's recorded traffic

Status: first version (Milestone 573, tentative number). `hydo onboard --from-har FILE` is
built, and so is `--from-postman FILE`. The access log is designed below and not built. The proof on
five onboarded web apps is in the section of Milestone 573 of `docs/HISTORY.md`. Milestone 575
(tentative number) added the request steps that the proof lacked, in the last section.

## The problem

A workload is the set of commands that use the system during a run. It says which requests they
send, in which order, with which ids, and what a check reads back afterwards. It is still the hardest
step of onboarding. `hydo onboard --auto` guesses the workload from the code, an OpenAPI
description, the README's `curl` examples and the Compose file. The campaigns showed that many
apps still need a hand-written client:

- Gotify sends a message with the token of an app that must exist first.
- Navidrome makes its first user with a request that works only once.
- Mealie answers a new recipe with its slug, and reads the recipe by that slug.

A team already has its app's traffic. HAR (the HTTP Archive format) is the file that a
browser's developer tools save from a session. A team has such a file, a Postman collection, or
the requests of its own end-to-end tests. The traffic holds the answers to the hard questions: the sign-in,
the order of the requests, and which answer gives the id that the next request sends.

## The inputs

| input | what it holds | status |
|---|---|---|
| a HAR file | every request with its headers and body, and every answer with its status, headers, and text | built: `--from-har FILE` |
| a Postman collection (format 2.0 or 2.1) | the requests, the variables that test scripts set from an answer, and the saved example answers | built: `--from-postman FILE` |
| an access log | the method, the path, and the status of each request | designed, not built |
| a team's end-to-end tests | the requests of a browser or an API client | through a HAR file, from Playwright's `recordHar` option or the browser's export |

A recording proxy can turn any client into a HAR file. The proof of Milestone 573 used one for
curl sessions. hydo does not ship one yet (open item 331).

## The method

`hydo/crates/hydo-cli/src/traffic.rs` turns the recording into resources of hydo-drive's plan
(`hydo/workload/helper_drive.conf`, `docs/design/auto-onboard.md`). Milestone 573 wrote only
lines that the pinned hydo-drive reads. The lines of Milestone 575 need its build of hydo-drive
(the last section).

### 1. Read the recording

Each request becomes a step with its method, its path and query, its headers, its body (JSON, a
URL-encoded form, a multipart form, or text), and its answer. These requests are left out:

- static files, by the HAR's resource type, the path's extension, or the answer's type;
- requests to other origins (an origin is the `host:port` of a URL), such as analytics;
- `OPTIONS`, `HEAD`, WebSocket upgrades, event streams;
- requests that failed (a status of 400 or more).

The app is the origin that most of the remaining requests went to.

### 2. Link the steps

A value that an answer gave and a later request sends becomes a variable of that request. The
value can be in the later request's path, its query, its body, or a header. A Postman collection
names its variables itself: a test script line such as
`pm.environment.set("bookId", pm.response.json().data.id)` gives the variable and its path.

A value counts as an id when the server made it:

- a string with a digit in it, or of ten or more characters with both cases, under a key such
  as `id`, `uuid`, `token`, `slug` or `projectId`;
- a UUID, or a long string of letters and digits under any key;
- an answer that is one value, such as Mealie's `"lemon-pancakes"`;
- a number under an id key;
- the last part of a `Location` header.

A value that the client sent before is no id, so a name that the answer repeats stays text.
`root` and `admin` are words of the app, not ids, because they hold no digit. When two
collections have the same number as an id, the path's word before the number chooses: in
`/application/1/message`, the `1` is the id of the Gotify app.

### 3. Sign in the way the recording did

The sign-in is the last request that sends a password, or basic authentication, and whose
answer gives the session that later requests send. hydo-drive signs in again at the start of
each run and after a `401`. The plan's `token` line says where the session is:

| the recording | the plan |
|---|---|
| a field of the answer, sent as `Authorization: Bearer <value>` | `token json <path>` |
| a field of the answer, sent as it is in a header | `token json <path> as <Header>` |
| a field of the answer, after a scheme word in a header of its own | `token json <path> as <Header> <Scheme>` |
| a cookie that the answer sets and later requests send | `token cookie <name>` |
| a sign-in that sets cookies that the recording does not show | `token auto` |
| basic authentication on the requests | `header Authorization: Basic ...` |

The recorded token and cookies are left out of the plan. The recording's password stays, because
the account is the test's own. The requests before the sign-in that send the same password made
the account. Each becomes a `firstuser` line, which hydo-drive sends once, before the first
sign-in. So do the requests of the app's first start before it, such as Trilium's new document.

A CSRF token is a value that a page gives the browser, which the app checks on each write. Since
Milestone 575, the plan's `csrf` line reads that page again after each sign-in (the last
section). A token whose page the recording does not show is left out, and the converter says so.

### 4. One resource per write route

Each `POST` or `PUT` route of the recording is a candidate write. Its first request becomes a
resource when a later `GET` reads what it wrote:

- the read: a `GET` whose path names the write's new id and whose answer shows the write's text.
  Else a list whose answer shows the text, else the `GET` of the key that a `PUT` wrote to;
- the item's value: the longest text of the write's body that the read's answer showed becomes
  `{v}`. hydo-drive gives each write its own value, so the read-back of each item is exact;
- the ids: the write's new id becomes `{sid}` (`sid json <path>`); the requests whose answers
  the write and the read need become `setup` lines with `keep <name> <path>`, which
  `hydo-drive init` sends once.

A write without such a read is left out, with a line that says why.

### 5. N concurrent clients with distinct ids

A recording is one person's session. hydo-drive's commands write in parallel, and each command
writes an item with its own id (`r0-17`) and value (`hydo-r0-17`). Some keys of the write's
body must differ between items: a name, a title, an email, a slug. Each of them gets the item's
own value in the shape of the recorded one, so an email stays an email (`{v}@hydo.test`). The other
values stay as recorded: a priority, a type, a flag. All clients share one account (open item
331).

### 6. The promises

These promises come with the workload:

- every write that the app acknowledged reads back after the faults end, with its own value
  (hydo-drive's messages check `writes`, `acked_outcome`);
- every resource takes a write and shows it after the faults (`checks/eventually_drive_serves`);
- every page that the recording read without a sign-in, with a `2xx` answer, answers `2xx`
  again after the faults end (`checks/eventually_traffic_pages`);
- with `--auto`, the promises that Milestones 560 and 562 find in the repository's schema
  (`hydo rules propose`).

## The access log (designed, not built)

An access log line, such as nginx's combined format, holds a method, a path and a status, and
no body or answer. It gives the routes, their order and their mix, and the recorded statuses.

1. Group the paths into routes. A part of a path that is a number, a UUID, or a long string of
   letters and digits is a parameter.
2. With an OpenAPI description, match each route to an operation, and write its body from the
   schema (`body_for` of `--auto`).
3. Without a description, the reads that answered `2xx` become the pages' check, and the writes
   stay out.

The access log gives no sign-in and no ids, so it adds to an OpenAPI description, not to a HAR
file.

## The command

```sh
hydo onboard <DIR> --from-har session.har       # a folder with hydo/hydo.yaml: adds the workload
hydo onboard <DIR> --auto --from-har session.har # a new folder: in place of --auto's guesses
hydo onboard <DIR> --from-postman api.json --service web
```

On a folder that has `hydo/hydo.yaml`, the command writes the plan, the commands, the checks and
`test.first_records` when the plan keeps names. It refuses a folder whose plan has resources
already. On a new folder it implies `--auto`, and the recording's service gets the recording's
resources instead of the generator's guesses. `--service NAME` names the service when the
recording's address names none, as with a session recorded through a published port.

## The request steps of Milestone 575

The proof of Milestone 573 found five steps of a recorded session that hydo-drive's plan could not
say. Milestone 575 (tentative number) added each to hydo-drive (`src/steps.rs`), and the converter
writes them:

| the recording | the plan |
|---|---|
| a first-start form that answers with a redirect (Trilium's `POST /set-password`, `302`) | `firstuser POST /set-password form ...`: a redirect ends the request, and it is not followed |
| a session as `<Header>: <Scheme> <token>` (Navidrome's `x-nd-authorization: Bearer <token>`) | `token json token as x-nd-authorization Bearer` |
| a header whose value an earlier answer gave (an app's key) | `header X-App-Key: {appkey}` after `setup` and `keep appkey key`; the header is left out until the name has a value |
| a CSRF token that a page gives and a request sends back | `csrf GET /bootstrap json csrfToken` (also `cookie <name>` and `html <name>`) and `header x-csrf-token: {csrf}`, or `{csrf}` in a body field |
| a sign-in or a setup whose body is a multipart form | `login POST /api/auth/token multipart username=... password=...` |
| an `Idempotency-Key` header on a `POST` | `idempotency header Idempotency-Key` and `retry 60 4` (Milestone 566) |

A `csrf` line before the `login` line reads its page before each sign-in, and the sign-in sends
the token. A `csrf` line after it reads its page with the session after each sign-in. The token
is kept with the session in hydo-drive's state folder, so a new sign-in after a `401` gets a new
token. The page's cookies join the session, for an app that compares the token with a cookie.

The converter finds a token's page in the recording. A token that a JSON answer gave names its
page and its field. Another token is looked for in the cookies, the JSON, and the `<input>` and
`<meta>` tags of the pages that the session read before it sent the token.

These lines need hydo-drive's build of Milestone 575. The pinned build of the fingerprint epoch 11
refuses them. The epoch 12's re-pin (Milestone 578, tentative number) reads them, so a plan with
them needs `HYDO_DRIVE_BIN` only with an older hydo.

What the plan still cannot say:

- One account per client: all clients share the recording's account.
- `{csrf}` in the body of a `setup` line or of a read: only headers, the sign-in, and the bodies
  of `write`, `patch` and `job` take it.
- A kept name in a `form` body other than `{csrf}` is sent as it is, not URL-encoded.

Open item 330 holds these gaps, and open item 331 the parts of the method that are not built.
