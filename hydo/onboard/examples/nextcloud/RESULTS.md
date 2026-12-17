# Nextcloud under hydo: files over WebDAV, with MariaDB and Redis, from the LinuxServer images

Nextcloud (github.com/nextcloud/server) is a file server written in PHP. The desktop and mobile
clients upload each file over WebDAV, and Nextcloud stores the bytes on disk and the file's
size, checksum and ETag in its database. This example runs Nextcloud as the LinuxServer images
deploy it, with MariaDB for the database and Redis for the file locks, in one guest of the Mac
engine, and looks for bugs that nobody reported. Both LinuxServer images start s6-overlay's
`/init`, which Milestone 443 made runnable.

## The short answers

- **What was found?** One candidate, not posted: Nextcloud answers `201` to an upload before the
  file's bytes are on the disk, so a power cut in the next moments leaves an empty file, which
  Nextcloud then lists and serves (section "What was found").
- **What held?** Every acknowledged upload, overwrite and delete under kills of each service, graceful
  stops, pauses, network faults, clock steps, and power cuts that came 3 s or more after the
  upload, and every shared file whole when three commands uploaded it at once (section "The
  explorations").
- **How far did `hydo onboard --auto` get?** Step 4 of 5, in 6 minutes 13 seconds, without a
  hand edit for s6-overlay or the guest RAM. Its plan sent plain HTTP to the HTTPS port of the
  Compose file (section "How far `hydo onboard --auto` got").
- **What did hydo lack?** A WebDAV client, an installation with `occ`, and HTTPS in its client
  (section "What hydo lacked").

## The version

Nextcloud 35.0.4, the newest release, from the image `lscr.io/linuxserver/nextcloud:latest`
(linux/arm64 `sha256:34354d0199850597582ac35586604470448f7b18d674420ebd2c988bab499fe0`, the
LinuxServer build `35.0.4-ls8`), with `lscr.io/linuxserver/mariadb:latest` (linux/arm64
`sha256:dd75ecfa4e79050b5926b083008a0fba62abf2712eabfbec926f571e7606bc84`) and `redis:7-alpine`.
The source was read at the tag `v35.0.4` (`35fbfa0`).

## The rules of the project

Nextcloud allows contributions made with AI tools under its AI Contribution Policy
(`.github/CONTRIBUTING.md`, "AI-assisted contributions", and `AGENTS.md`). A person must review
and own every report, disclose the tool with a line `Assisted by <agent>:<model>`, say whether
the bug was reproduced on a live instance, and never let an agent post on its own. Security
findings go to HackerOne. A bug goes through the form `BUG_REPORT.yml`.

## The setup

`compose.yaml` beside this folder joins three documented snippets: the Compose file of the
LinuxServer Nextcloud README, the one of the LinuxServer MariaDB README, and Redis for
Nextcloud's file locks (Nextcloud's admin manual, "Transactional file locking"). The test client
installs Nextcloud with `occ maintenance:install` in the service, as the LinuxServer README runs
`occ` with `docker exec`, and then sets Redis for the locks with `occ config:system:set`.

## The promises

- An upload or an overwrite that WebDAV answered `201` or `204` is the file's content from then
  on, whole, until a later write changes it.
- A delete that WebDAV answered `204` stays.
- Every file that Nextcloud lists (`PROPFIND`) can be read, and its listed size is the size of
  its content.

## The workload

The test client `ncc` (`client/`, Go, standard library only) writes files whose bytes it can
recognize: a first line `ncc <key> <value> <size>` and then 20 to 200 KB made from the key and
the value. Two commands run, several at once:

- `parallel_driver_file` uploads a file of its own, overwrites it once or twice, and deletes it in
  one command of four. Each request carries `OC-Checksum: SHA256:...`.
- `parallel_driver_shared` uploads one of three shared files twice. Other commands upload the same
  files at the same time.

## The checks

- `writes` (a messages check with `acked_outcome`): `ncc readback` reads each own file with GET
  and tells which upload its bytes are. The last acknowledged upload must be there whole, unless a
  later write of unknown outcome replaced it.
- `final_files`: every file of the folders `hydo` and `shared` that `PROPFIND` lists can be read,
  holds one upload whole, and has the listed size. A shared file holds an upload that was not
  refused.
- `eventually_serves`: within 300 s of the heal, a new file is uploaded and read back.

## Without faults

The image's first start copies Nextcloud, about 700 MiB, into `/app/www/public`, which Docker
keeps in the container's layer. On the Mac the root lives in RAM, and the first run without faults
stopped: the copy failed with `No space left on device`, and the readiness probe never passed
(`c54cfcbb35a639b3`). The example gives the service `writable: overlay`, an overlay on the data
disk as Docker's layer, and a data disk of 3,072 MiB. Then `disk=none | run` passed: 46 commands,
60 acknowledged writes read back whole, and 18 files with their listed sizes
(`fp=84ecc1d433a6144c`).

## What was found

### 1. New: an upload answered `201` is an empty file after a power cut

`PUT` writes the upload into a part file with PHP's `file_put_contents`
(`apps/dav/lib/Connector/Sabre/File.php:232`, `lib/private/Files/Storage/Local.php:686` and
`:331` at the tag), renames the part file to the file (`File.php:328`), stores the size, the
checksum and the ETag in the database (`finalizeUpload`, `:360`), and answers `201`. Nothing calls
`fsync` on the file or its folder. The bytes of a new file reach the disk at the kernel's next
writeback. A power cut before it leaves the file with 0 bytes. The lines are `:231`, `:327`,
`:359`, `:701` and `:346` on `master` (`776d008c20`).

The reaction `A=nc.upload_acked+<ms>:cut` cuts the power that many milliseconds after the client
got its first `201`:

| schedule | verdict | fingerprint |
|---|---|---|
| `disk=cut \| run A=nc.upload_acked+200:cut` | VIOLATION `files` and `writes.acked-outcome`: the file holds 0 bytes, and Nextcloud lists it with 0 bytes | `43f7d5725d2bc36e` (twice; `7ba79fc4c0376a63` twice with the client before its last change) |
| `disk=none \| run A=nc.upload_acked+200:cut` | the same: the bytes were still in the guest's page cache | `0d183d3c8cfac747` |
| `disk=cut \| run A=nc.upload_acked+3000:cut` | OK, 12 writes judged | `7f917e17789f4c67` |
| `disk=cut \| run A=nc.upload_acked+40000:cut` | OK, 60 writes judged | `0bd6ec5ea12524b1` |
| `disk=cut \| run C=20` | OK, 40 writes judged | `3932e234b03b3858` |

After the restart Nextcloud answers the file's `GET` with `200` and no bytes. A sync client that
gets that file replaces the user's copy with an empty one. MariaDB keeps InnoDB's default
`innodb_flush_log_at_trx_commit = 1`. The issues hold a related case, #63071: the `MOVE` of a
chunked upload that is interrupted leaves a 0-byte file. The searches are in the candidate's file,
outside the repository. `regressions/power-cut-empties-acknowledged-upload.schedule` replays it.

## The explorations

`hydo explore --seeds 1-10 --strategy process --no-shrink --workers 1` ran 10 schedules in 13
minutes, and all passed. They killed and paused Nextcloud, MariaDB and Redis, delayed and dropped
their packets, stepped the clock, and cut the power in 4 schedules, each at the end of the
workload, after the kernel had written the files back.

### Parallel uploads

The composition in `regressions/parallel-uploads-and-power-cut.schedule` runs 18 commands of
`parallel_driver_shared`, three at once, on the three shared files. Redis holds Nextcloud's file
locks:

| schedule | verdict | fingerprint |
|---|---|---|
| the composition | OK: 35 acknowledged uploads, each shared file one upload whole | `ef1f38d462d345f2` |
| the same with `C=5` on `disk=cut` | OK: 25 acknowledged uploads | `64ace36ad49d2e8c` |

The shared files exist before the composition, so each upload replaces a file. ext4 writes a
file's data back before a rename that replaces another file (`auto_da_alloc`), which is why these
cuts lost nothing, while finding 1 empties a new file.

## How far `hydo onboard --auto` got

`hydo onboard --auto --seeds 1-10 --workers 1` ran in a copy of the tag `v35.0.4` with
`compose.yaml`. It stopped at step 4 of 5 after 6 minutes 13 seconds:

| step | what happened | time |
|---|---|---|
| 1, the client | Redis got the resource `r0` (the Redis protocol, `SAVE` after each write), MariaDB got `hydo-sql`'s workloads in the database `nextcloud`, and Nextcloud got `r1`: `PUT /ocs/v2.php/apps/files_sharing/api/v1/shares/{id}` from `apps/files_sharing/openapi.json`. | under 1 s |
| 2, the images | The three images were fetched by digest. | 28 s |
| | `--auto` printed `the root takes about 1755 MiB of the guest's RAM on the Mac engine: guest.ram_mib 1280 -> 4352`. | |
| 3, the build | The image was built with the kernel for containers. | 141 s |
| 4, the run without faults | s6-overlay started Nextcloud and MariaDB, each as process 1 of its PID namespace. The trial write sent plain HTTP to port 443, and nginx answered `400 The plain HTTP request was sent to HTTPS port`. The run stopped with `ERROR provision failed`. | 196 s |

The import wrote `pid_namespace: true` for both LinuxServer images. Neither s6-overlay nor the
guest RAM needed a person. The example uses port 80, which the same nginx serves.

## What hydo lacked

- `hydo-drive` speaks plain HTTP. The Compose file publishes only 443, and the plan wrote to it.
- The OpenAPI description gave a route that changes a share, which needs a share that exists, a
  signed-in user, and the header `OCS-APIRequest`. The files themselves go through WebDAV
  (`PUT /remote.php/dav/files/<user>/<path>`), which no OpenAPI description lists.
- Nextcloud has no user until `occ maintenance:install` runs in its container. `--auto` runs no
  such step (open item 239 has first starts that wait for a person).
