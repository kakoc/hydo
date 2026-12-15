# Strapi under hydo: the headless content management system with PostgreSQL

Strapi (github.com/strapi/strapi) is a headless content management system in Node.js. Its
REST API creates, updates, publishes and deletes the entries of the content types that a
project defines, and its upload plugin keeps media files. Since version 5 every entry is a
document with a draft version and a published version. This example runs a Strapi app built
as Strapi's deployment guide builds it, with PostgreSQL, in one guest of hvx on the bare-metal
machine, and looks for bugs that nobody reported.

## The short answers

- **What was found?** Two candidates, not posted. RESULTS_FINDINGS
- **What held?** RESULTS_HELD
- **How far did `hydo onboard --auto` get?** RESULTS_AUTO
- **What did hydo lack?** RESULTS_LACKED

## The version

Strapi 5.66.0, the newest release on 2026-12-15 (tag `v5.66.0`, 2026-12-09). Strapi publishes no
image, so `../build.sh` makes the app as the deployment guide says: `npx create-strapi@5.66.0`
with JavaScript and PostgreSQL, the content type of `../app`, `npm run build`, and the app added
as one layer to `node:22-bookworm-slim` (amd64
`sha256:7d44e1134e45410e9d513b5b0ca605e0d5b2140eee40fcf77e85f3dded87e4ce`, node 22.24.0) by
`../mkimage.py`. The image's config is `sha256:00df5062135a67643f5bf385d21e5a6c8f1a675b7c8627c0d55662a2f30ca5d9`.
The app's npm packages are not pinned by digest, so a rebuild later can give other bytes. The
database is `postgres:16-alpine` (amd64
`sha256:5d522d0586817f1c679d9ae2c1952fc2989fefe65d48738982b48501c558f6ee`). The code of each
finding is the same on the default branch `develop` (`384e5157`, 2026-12-14). The runs used hydo
built from the campaign's tree (0.11.0 and the milestones after it) on hvx.

## The promises

Unconfirmed by the owner; taken from Strapi's documentation and API:

- An entry that the REST API created, updated, published or unpublished, and acknowledged with
  a 2xx answer, stays as acknowledged, also after a crash or a power cut.
- A document has one draft version and at most one published version (per locale).
- An attribute with `unique: true` has no two entries with the same value.
- A file that the upload API acknowledged keeps its bytes.

## The project

`hydo/hydo.yaml` is written by hand. There is no Compose file in the app that `create-strapi`
makes; the deployment guide's `docker-compose.yml` has one Strapi container and one database,
and the folder has the same two services:

- `strapi` runs the image of `../build.sh` with the guide's command `npm run start`, as the user
  `node`, with the secrets of the app's `.env` as its environment. The uploads of the local
  provider (`public/uploads`) are a directory of the data disk, as the guide's volume is.
- `db` is PostgreSQL 16 with its data on a storage directory of 256 MiB and
  `max_wal_size=128MB`, so that its write-ahead log fits there.

The guest has 2,560 MiB.

## The workload

The test client `stc` (`../client`, Go). `first_init` registers the first admin, makes a
full-access API token, and creates the articles `h1` and `h2`. The content type `article` has
draft and publish, a `title`, a `code` with `unique: true`, a `body` and a `cover` (media). The
commands:

- `parallel_driver_create`: a new article, published (`POST /api/articles?status=published`),
  sent again with the same code while the answer is not certain, at most 3 times.
- `parallel_driver_draft` and `parallel_driver_update`: a new title in the draft only
  (`?status=draft`), or a new title published (`?status=published`).
- `parallel_driver_publish` and `parallel_driver_unpublish`: the admin panel's buttons, through
  the content manager's `actions/publish` and `actions/unpublish`.
- `parallel_driver_delete`: `DELETE /api/articles/<documentId>`.
- `parallel_driver_upload`: a file of 1 to 64 KiB through `POST /api/upload`.
- `parallel_driver_hot` and `parallel_driver_hotpub`: a new published title, or a publish, of
  `h1` or `h2`, from several commands at once.

A 2xx acknowledges, a 4xx fails, and every other answer, a timeout and no answer leave the
outcome unknown.

## The checks

- `writes` (a messages check with `acked_outcome`): `stc readback` lists every draft and every
  published version, finds each article by its code, and reads each upload's file back through
  `/uploads/...`. Every acknowledged write must end as acknowledged: the draft's and the
  published version's titles, a deleted article gone, an upload with its bytes.
- `final_versions`: every document has one draft and at most one published version, every
  published document has a draft, and no two documents share a code.
- `eventually_serves`: within 300 s of the heal Strapi takes a new article and shows it.

RESULTS_REST
