# PhotoPrism under hydo: albums and their edits

PhotoPrism (github.com/photoprism/photoprism) is a server for a photo library: it indexes the
photos of a folder, and its users browse, tag, and sort them into albums. It is written in Go and
keeps its index in MariaDB. This example runs PhotoPrism as its documentation's Compose file
deploys it, in one guest of hvx on the bare-metal machine, and looks for bugs that nobody
reported.

## The short answers

- **What was found?** One candidate, not posted: two edits of different fields of one album at the
  same moment both get `200`, and one of them is lost. It needs no fault (section "What was
  found").
- **What held?** Every acknowledged create, edit, and delete of an album, under kills, graceful
  stops, power cuts, pauses, network faults, and one-way faults (section "The explorations"). Steps
  back of the clock locked the administrator out (section "A lead").
- **How far did `hydo onboard --auto` get?** Step 4 of 5, in 4 minutes 55 seconds. PhotoPrism
  started, and the plan's first write got `401`, because `--auto` did not sign in (section "How
  far `hydo onboard --auto` got").

## The version

PhotoPrism 261029-963b58c50, the newest release (2026-10-29), from the image
`photoprism/photoprism:latest` built for it (linux/amd64
`sha256:1d8d62615a815be5a4c140ee95d3d4eb4411cb5313654f610f809613ba150bdc`), with `mariadb:12.3`. The
source was read at the tag (`963b58c50`) and on `develop` at `4955be94` (2026-12-18).

## The promises

- An album that `POST /api/v1/albums` answered `201` for is there, and an edit that
  `PUT /api/v1/albums/<uid>` answered `200` for stays until a later edit or a delete.
- An edit of one field changes that field. PhotoPrism's web app sends only the changed fields of an
  album (`frontend/src/model/rest.js`, `update()`), so two edits of two fields both stay.

## The workload

The test client `ppc` (`client/`, Go, standard library only) signs in as the administrator that
the Compose file names (`PHOTOPRISM_ADMIN_USER` and `PHOTOPRISM_ADMIN_PASSWORD`). Two kinds of
command run, four at once:

- `parallel_driver_save` makes its own album, edits its description once or twice, and deletes
  it in one command of four.
- `parallel_driver_pair` makes its own album, then sends two edits at once: one sets the caption,
  the other the notes.

## The checks

- `writes` (a messages check with `acked_outcome` and `effects: at-most-one`): `ppc readback`
  reads each album of the run by its uid and counts the albums by title.
- `final_pairs`: each pair's album holds both edits that PhotoPrism acknowledged.
- `eventually_serves`: within 300 s of the heal, a new album is saved and read.

## Without faults

`disk=none | run` failed `final_pairs` (finding 1). Every album write held: 78 acknowledged writes
were read back as acknowledged. The contrast ran the two edits of each pair one after the other,
and one command at a time. It passed: 26 acknowledged edits of 13 albums, all there
(`fp=98287eb5b7322f05`).

## What was found

### 1. New: two edits of different fields of one album both get `200`, and one is lost

`UpdateAlbum` reads the album and fills the form from it before it takes the lock `albumMutex`.
Then it saves the whole form, every column of the row (`internal/api/albums.go`,
`internal/entity/album.go`):

| step | the tag | `develop` |
|---|---|---|
| the album is read (`query.AlbumByUID`) | albums.go:227 | albums.go:228 |
| the form is filled from that read (`form.NewAlbum`) | albums.go:234 | albums.go:235 |
| the lock is taken (`albumMutex.Lock`) | albums.go:255 | albums.go:256 |
| the whole form is saved (`album.SaveForm`) | albums.go:258 | albums.go:259 |
| every column is written (`tx.Save(m)`) | entity/album.go:945 | entity/album.go:975 |

Two edits read the album before either saves. Each form holds the old value of the other's
field, and the later save writes that value back.

| schedule | verdict | fingerprint |
|---|---|---|
| `disk=none \| run` | VIOLATION `pairs`: 20 of 60 acknowledged edits lost in 30 albums | `8d5e64c577734c35` (twice) |
| the same with the two edits one after the other, one command at a time | OK, 26 edits of 13 albums | `98287eb5b7322f05` |

Two people who edit different fields of one album at the same moment lose one edit, and nothing
tells them. The issues hold no report of it (the searches are in the candidate's file, outside
the repository). `regressions/two-edits-at-once.schedule` replays it.

## The explorations

Both ran without `parallel_driver_pair` and `final_pairs`, whose race fails every run without a
fault.

| exploration | schedules | failed | time |
|---|---|---|---|
| `--seeds 1-20 --strategy process`: 9 kills, 5 graceful stops, 7 power cuts, 17 pauses, 16 clock steps, 9 network faults, 4 one-way faults | 20 | 10, each with a step back of the clock (section "A lead") | 502 s |
| `--seeds 21-40 --strategy process --without clock`: 6 kills, 4 graceful stops, 5 power cuts, 17 pauses, 7 network faults, 5 one-way faults | 20 | 0 | 397 s |

A run took 17 s to 18 s on average, and a worker's boot 24 s to 32 s.

## A lead: logins after a step back of the clock

This is not a candidate yet, because its cause is not found. After the guest's clock steps back by
one minute or more, PhotoPrism stops accepting the administrator:

- Requests with the session from before the step answer `401 Please log in to your account`.
- `POST /api/v1/session` with the right password answers `401 Invalid credentials`.
- The client logs in again after each `401`, so the login rate limit then answers `429 rate limit
  exceeded`.
- `GET /api/v1/albums/<uid>` answers `404 Album not found` for albums that exist.

| schedule | verdict | fingerprint |
|---|---|---|
| `disk=none \| run T=10:-60` | VIOLATION: albums answer `404`, logins `401` and then `429` | `6c7f96a1780f41e8` |
| `disk=none \| run T=10:-300` | the same | `5cea684b2e145a01` |
| `disk=none \| run T=10:300`, a step forward | only finding 1 | `755d169350a9d606` |

The first exploration's 10 failures all had such a step back. Two of them failed the `writes`
check, because the read-back got `404` for albums that exist; no write was lost. The password
compare and the user lookup use no time. PhotoPrism also answers `Invalid credentials` when it
cannot save the new session, and the audit events that would name the reason go to a logger that
is off by default.

## How far `hydo onboard --auto` got

`hydo onboard --auto --compose docker-compose.docs.yaml` ran in a copy of the tag with the
documentation's Compose file. The import left out the services `ollama`, `open-webui` and
`watchtower`, which are in profiles, as `docker compose up` does. It gave PhotoPrism
`pid_namespace: true`, because the image starts s6-overlay's `/init`. It stopped at step 4 of 5,
4 minutes 55 seconds after the start:

| step | what happened | time |
|---|---|---|
| 1, the client | MariaDB got hydo-sql's set and bank workloads. PhotoPrism got the resource `PUT /api/v1/albums/{uid}` of its OpenAPI description (`internal/api/swagger.json`), with ids that the client chooses. | under 1 s |
| 2, the images | The two images were fetched by digest. The disk would have been 5,313 MiB, so `--auto` made the data disk 256 MiB instead of 1,536 MiB. | 18 s |
| 3, the build | The image was built: root 3,776 MiB. | 140 s |
| 4, the run without faults | PhotoPrism and MariaDB started. The plan's trial write `PUT /api/v1/albums/r0-trial` got `401 Please log in to your account`. `--auto` named two folders that the image's init wrote in the read-only root, `/etc/ssl/certs` and `/scripts`. | 119 s |

## What hydo lacked

- The Compose file names the administrator's user and password, and the OpenAPI description has
  `POST /api/v1/session`. `--auto` signs in to no such app, so every write got `401`.
- The plan's write was a `PUT` of an album with an id that the client chose. PhotoPrism makes an
  album only with `POST /api/v1/albums`, and its uid comes from the server.
- The root of 3,776 MiB leaves a data disk of 256 MiB in the 4,096 MiB that hvx maps. MariaDB and
  the album backups fit, but photos would not.
- The import warned that the variables come from `.env.example`, but the Compose file uses no
  variables.

## Summary

PhotoPrism 261029-963b58c50 (Milestone 477, tentative number): `hydo/onboard/examples/photoprism`
(RESULTS.md). PhotoPrism with MariaDB 12.3, as the documentation's Compose file runs it. A Go
client saves, edits and deletes albums, and two clients at once edit two fields of one album. One
candidate, not posted:

- New: two edits of different fields of one album both get `200`, and one is lost, without any
  fault (`disk=none | run`).

Every acknowledged album write held under the faults of the process strategy without clock
steps. After a step back of the clock PhotoPrism refused the administrator, a lead whose cause is
not found. Open item 277 has what `hydo onboard --auto` lacked.
