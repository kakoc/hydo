# Wiki.js under hydo: the wiki with SQLite, from the LinuxServer image

Wiki.js (github.com/Requarks/wiki) is a wiki written in Node.js. A person writes a page in
Markdown, and Wiki.js renders it to HTML, keeps the older versions in the page's history, and
shows the rendered page to every reader. This example runs Wiki.js 2 as the LinuxServer image
`lscr.io/linuxserver/wikijs` deploys it, in one guest of the Mac engine, and looks for bugs that
nobody reported. The image starts s6-overlay's `/init`, which Milestone 443 made runnable.

## The short answers

- **What was found?** One candidate, not posted: a stop of Wiki.js during a page save, a crash
  or the SIGTERM of `docker stop`, leaves the page saved but not rendered for good. Readers then
  get the old text, or a `500` for a new page (section "What was found").
- **What held?** Every acknowledged create, edit and delete, and every acknowledged edit in the
  page or its history, under kills, graceful stops, pauses, network faults, power cuts and clock
  steps (section "The explorations").

- **How far did `hydo onboard --auto` get?** Step 4 of 5, in 2 minutes 24 seconds, without a
  hand edit for s6-overlay or the guest RAM. Its plan wrote to the setup page of a new wiki
  (section "How far `hydo onboard --auto` got").
- **What did hydo lack?** A client for a GraphQL API (section "What hydo lacked").

## The version

Wiki.js 2.5.317, from the image `lscr.io/linuxserver/wikijs:latest` (linux/arm64
`sha256:57883fa3776175172e442abd1d0f2771fbcd0b0de66d9a2be4e312b806260b59`, whose label
`org.opencontainers.image.version` is `v2.5.317-ls235`). Wiki.js 2 lives in the repository
Requarks/wiki-v2. The source was read at the tag `v2.5.317` (`bd602f7e`) and on `main` at
`691f7a7` (2026-12-17), which differ only in `SECURITY.md`. So every line number below holds for
both.

## The rules of the project

Wiki.js's `CONTRIBUTING.md` welcomes bug reports and has no rule about AI tools. The issues of
Requarks/wiki-v2 take no new reports. Its issue page sends a bug to the category "Error / Bug
Report" of the discussions of Requarks/wiki, and a maintainer opens the issue once the bug is
confirmed. The code of conduct is the Contributor Covenant.

## The promises

- A page create, edit or delete that the GraphQL API acknowledged (`succeeded: true`) stays.
- The page that a reader sees (`GET /<path>`) shows the page's current source.
- Every acknowledged edit stays in the page or in the page's history, where a person can go back
  to it.

## The workload

The test client `wjc` (`client/`, Go, standard library only) sets up the wiki with the setup
page's `POST /finalize`, signs in through the GraphQL mutation `authentication.login`, and makes
three shared pages. Then two kinds of command run, several at once:

- `parallel_driver_page` makes a page of its own, edits it once or twice, reads its view after
  each write, and deletes it in one command of four.
- `parallel_driver_shared` edits one of the three shared pages twice, with a view before each
  edit. Other commands edit the same pages at the same time.

Each page's source holds its value as `mark:<value>:mark`, so the source, the stored render and
the view can each be read.

## The checks

- `writes` (a messages check with `acked_outcome`): `wjc readback` reads each own page's source.
  The last acknowledged value must be there, unless a later write of unknown outcome replaced it,
  and a write that Wiki.js answered with `succeeded: false` must not have taken effect.
- `final_view`: for every page, the stored render (`render` of `pages.singleByPath`) and the view
  (`GET /<path>`, as a guest) show the source's value.
- `final_history`: every acknowledged value of every page is the page's source or the content of
  a version of its history (`pages.history`, `pages.version`).
- `eventually_serves`: within 300 s of the heal, a new page is made and shown.

## Without faults

`disk=none | run` passed: 46 commands, 60 acknowledged writes read back, 95 acknowledged values
in the pages or their history, and 18 pages whose view shows their source
(`fp=f71a80cebf25c243`).

## What was found

### 1. New cause: a stop during a page save leaves the page without its render for good

An edit saves the page's new source first and renders it after
(`server/models/pages.js:426` patches `content`, `:446` starts the job `render-page`). A create
does the same (`:299` inserts the page, `:333` renders it). The job runs in a child process and
writes `pages.render` and the cache file `data/cache/<hash>.bin`
(`server/jobs/render-page.js:73-84`). A graceful stop does not wait for a save in progress
(`server/core/kernel.js:109`), and nothing renders a page again at the next start. So a stop
between the two steps leaves the new source with the old render, or a new page without one.

| schedule | what happened | verdict | fingerprint |
|---|---|---|---|
| `disk=none \| run K=wikijs@4+2 W=3e71cf9e,p2,q2,r1000` | a kill 30 ms after an edit to `v3` was sent | the source is `v3`, the stored render and the view `v2` | `df561946fea0e0aa` (twice) |
| the same without `K=` | | OK | `a84bf75b2226cbcb` |
| seed 6 of the exploration, with `K=wikijs@27+2:term` | SIGTERM 8 ms after a create was sent | the page has no render, and every view answers `500` | `ce88200ccf9cb09e` (three times) |
| the same without `K=` | | OK | `e85324127862e2c3` |
| seed 10 of the exploration, with `K=wikijs@21+9:term` | SIGTERM 287 ms after an edit of a shared page was sent | the source is `u28.2`, the view `u27.2` | `5f5aca6c01a5e03d` (twice) |

The answer to each of these writes never came, so the client cannot know the outcome. The
promise that breaks is the view: the source is the new text, and every reader gets the old text
or a `500`, until someone edits the page again or an administrator renders every page again. The
discussions of Requarks/wiki hold the symptoms without a cause: #3883 (an edit that saves but
does not show, 2021) and #7986 (`render` is NULL and the page answers `500`, 2026-04). The
searches are in the candidate's file, outside the repository.
`regressions/stop-during-create-leaves-page-unrenderable.schedule` replays seed 6.

## The explorations

`hydo explore --seeds 1-12 --strategy process --no-shrink --workers 1` ran in two parts, because
seed 2 stopped the first part (section "What hydo lacked"). Seeds 1 and 3 to 10 ran; 3 of 9
failed, all finding 1:

- Seed 1: a kill during an edit. Seeds 6 and 10: a graceful stop during a create and an edit.
- Seeds 3, 4, 5, 7, 8 and 9 passed, with kills, graceful stops, pauses of up to 600 s, network
  loss and delay, steps of the clock of up to 30 days back, and power cuts.
- No acknowledged write was lost, and every acknowledged edit was in its page or its history.
  SQLite runs with its default journal, which syncs each commit.

### Parallel edits

`updatePage` reads the page, stores it as a version of the history, and then writes the new
source, without a lock (`server/models/pages.js:372`, `:391`, `:426`). Two edits at once could
both store the same old version, and the first edit's text would then be in neither the page nor
its history. The composition `regressions/parallel-edits-of-shared-pages.schedule` runs 24
commands of `parallel_driver_shared`, three at once, on the three shared pages:

| schedule | verdict | fingerprint |
|---|---|---|
| the composition | OK: 51 acknowledged values in the pages or their history | `30bd33971ffbf6d6` |
| the same with `P=wikijs@2+1`, so that the edits queue during the pause | OK: 46 acknowledged values | `9f9b6d0e9255e8d4` |

Wiki.js runs in one Node.js process, and the two reads of one page did not interleave in these
runs.

## How far `hydo onboard --auto` got

`hydo onboard --auto --seeds 1-10 --workers 1` ran twice on the LinuxServer README's Compose
file, as `compose.yaml`:

- In a folder with only the Compose file, it stopped at step 1 after 5 seconds: no service had
  an API that `hydo-drive` can write to, because there was no source to scan.
- In a copy of the tag `v2.5.317` of Requarks/wiki-v2, it stopped at step 4 of 5 after 2 minutes
  24 seconds:

| step | what happened | time |
|---|---|---|
| 1, the client | The route scan chose `POST /finalize` (`server/setup.js:76`), with a guessed body and a read at `/finalize/{id}`. | under 1 s |
| 2, the images | The image was fetched by digest. | 9 s |
| | `--auto` printed `the root takes about 816 MiB of the guest's RAM on the Mac engine: guest.ram_mib 1024 -> 2048`. | |
| 3, the build | The image was built with the kernel for containers. | 50 s |
| 4, the run without faults | s6-overlay started Wiki.js as process 1 of its PID namespace, and the readiness probe passed. The trial write `POST /finalize` answered `200` without the field `id`, and the run stopped with `ERROR provision failed`. | 82 s |

The import wrote `pid_namespace: true`, because the image's entrypoint is `/init`. Neither the
start of s6-overlay nor the guest RAM needed a person. `POST /finalize` is the setup page of a
new wiki: it makes the administrator and answers `{"ok":true}`, not a page.

## What hydo lacked

- Wiki.js writes its pages through GraphQL mutations at one route, `POST /graphql`
  (`server/graph/schemas/page.graphql`). The route scan reads only REST routes.
- The scan chose the setup page of a new wiki, as it chose Uptime Kuma's (open item 239).
- `--auto` printed its stop four times, and three of the lines ended in raw JSON of the agent's
  protocol (`...needs a person","n":38819,"t":"note"}`).
- In a folder with only a Compose file of an image, as a LinuxServer user has it, step 1 has no
  source to scan and stops.
