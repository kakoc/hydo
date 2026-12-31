# Zipline with PostgreSQL under hydo

Zipline (github.com/diced/zipline) is a self-hosted server for file uploads and short links. It is
written in TypeScript on Fastify, keeps its records in PostgreSQL, and stores the uploaded files
in a folder (`/zipline/uploads` in its image). This example runs Zipline's own
`docker-compose.yml` in one guest and looks for bugs that nobody reported.

## The short answers

- **What was found?** One candidate, not posted (section "The power cut"). The API answers
  `200` for an upload. A power cut a few seconds later leaves the file with 0 bytes, while its
  record keeps the size.
- **Where does the folder come from?** `hydo onboard --auto` imported the Compose file in
  Milestone 540's run of 36 apps. Its plan wrote only to PostgreSQL through hydo-sql. Bug campaign
  V replaced that plan with uploads through Zipline's own API.

## The version

Zipline 4.8.5, the newest release (tag `v4.8.5`, `dffa3fb`). The image is
`ghcr.io/diced/zipline:latest`, pinned in `hydo-compose.lock.json`; it reports version `4.8.5`.
The source was read at the same tag.

## The workload and the checks

`hydo/workload/helper_drive.conf` is the plan of hydo's client hydo-drive:

- `hydo-drive init` makes the first user with `POST /api/setup` and signs in with
  `POST /api/auth/login` (the cookie `zipline_session`).
- Each write uploads one small PNG file with `POST /api/upload` (multipart). The answer names the
  file.
- The check `writes` reads every acknowledged upload back from `/raw/<name>` and compares the
  bytes.
- `checks/eventually_drive_serves` uploads and reads one file after the faults end.

## How to run it

Run these commands in a clone of Zipline at the tag `v4.8.5`, with hydo 0.14.0 installed:

```sh
cp -r <hydo checkout>/hydo/onboard/examples/zipline/hydo hydo
sh hydo/fetch-images.sh
hydo build hydo/hydo.yaml
hydo run "disk=cut | run C=9"
```

## The explorations

All ran on GitHub's KVM runners with the programs of `main` at `0a292bd9b` over the published
hydo 0.14.0.

| exploration | failed | the failures |
|---|---|---|
| `--seeds 1-40` | 21 | 9 power cuts, each with no acknowledged upload readable; 6 with `disk=ioerr`; 6 with `disk=lying` |
| `--seeds 41-80 --new-faults` | 18 | 9 power cuts, each with acknowledged uploads not readable; 3 with `disk=ioerr`; 6 with `disk=lying` |

`disk=ioerr` makes the data disk return I/O errors, and PostgreSQL stops on them as it is
designed to. `disk=lying` drops writes that the disk acknowledged. Neither is a Zipline bug.

## The power cut

**The exploration.** Each of the 18 schedules with a power cut on an honest disk ended with
acknowledged uploads that the check `writes` could not read back. Pauses, clock steps, kills and
network faults without a power cut lost nothing. Seed 11 (`disk=cut dseed=0 | run C=9
W=953fb1ed,p2,q1,r150`) gave `fp=caef52bcf360891c` on two CPUs.

**What is on the disk.** `hydo inspect` at the end of the recovery boot shows that every `File`
row is there with its size, and every file is in the folder with 0 bytes. `/raw/<name>` answers
`200` with an empty body. A file that the plan's `init` uploaded about 2 s earlier kept its
bytes.

**The cause.** Zipline never calls `fsync` (a search of `src/` at the tag finds none):

1. The upload route (`src/server/routes/api/upload/index.ts`) saves the request's files to
   `uploads/.tmp` (line 108).
2. It commits the `File` rows in PostgreSQL (line 235).
3. It moves each file into `uploads/` with `datasource.put` (line 299): a `link` and an `unlink`
   (`src/lib/datasource/Local.ts`, lines 9 to 23 and 59 to 66).
4. It answers `200` (line 393).
5. The file's bytes are still in the page cache. ext4 writes them out later, and a power cut
   before that leaves the file with 0 bytes, or no file at all.

**Contrasts.** A kill of Zipline at the same step keeps every file. Uploads that end, then about
20 s or more of no uploads before the cut (`N=zipline@10-130:loss,100%` with `C=30`, `C=50` or
`C=120`, in a folder with 130 steps) keep every file.

**A plain power cut.** The steps of the section "How to run it" ran on a KVM runner with an AMD
CPU, with hydo 0.14.0 installed by `install.sh --no-module`. Each schedule ran twice with the
same fingerprint:

| schedule | acknowledged uploads | verdict | fingerprint |
|---|---|---|---|
| `disk=cut \| run C=6` | 11 | none read back | `924c3bf049f8f191` |
| `disk=cut \| run C=9` | 15 | none read back; all 15 files have 0 bytes | `757ba8403b848a7a` |
| `disk=cut \| run C=12` | 20 | none read back | `6b031e88b48a4433` |
| `disk=cut \| run C=15` | 25 | none read back | `850c9035ca5c5e92` |
| `disk=none \| run K=zipline@9+1` | 33 | OK | `dafa0f9aa774a9c9` |
| `disk=none \| run` | 33 | OK | `137341a794fd995e` |

hydo reports these runs as `ERROR check writes.acked-outcome could not be evaluated`, not as a
lost write, because hydo-drive counts a read with an empty or refused answer as unread when the
plan has no `list` line.

**At the fingerprint epoch 11** (Milestone 553, tentative number). The image carries the re-pinned
hydo-drive (`d2172da5…`, with Milestone 545's read judgement and Milestone 550's session header)
and is of the epoch 11. The programs of the epoch 11's pass, over the published 0.15.1 Linux
release, ran each schedule twice on a KVM runner with an Intel Xeon 6975P-C, with the same fingerprint both
times:

| schedule | acknowledged uploads | verdict | fingerprint |
|---|---|---|---|
| `disk=cut \| run C=6` | 11 | `VIOLATION`, 11 of 11 lost | `a5de70a0c7bddf7d` |
| `disk=cut \| run C=9` | 15 | `VIOLATION`, 15 of 15 lost | `6776869620c958c9` |
| `disk=cut \| run C=12` | 20 | `VIOLATION`, 20 of 20 lost | `89d275ce51735ed0` |
| `disk=cut \| run C=15` | 25 | `VIOLATION`, 25 of 25 lost | `5ea21d4c31e308ff` |
| `disk=none \| run K=zipline@9+1` | 32 | OK | `e9d6c6957d8f1137` |
| `disk=none \| run` | 33 | OK | `cd128273cccf8116` |

hydo-drive now judges a read whose body ends before its length, so each empty upload is a lost
write, and the power cuts end as `VIOLATION [writes.acked-outcome]` instead of `ERROR`.

**At the fingerprint epoch 12** (Milestone 578, tentative number). The image carries the re-pinned
hydo-drive (`f72e324a…`, with Milestones 566, 571 and 575) and is of the epoch 12. The programs
of the epoch 12's pass, over the published 0.16.0 Linux release with the KVM kernels of the epoch
12, ran each schedule twice on a KVM runner with an AMD EPYC 9V74, with the same fingerprint both times:

| schedule | verdict | fingerprint |
|---|---|---|
| `disk=cut \| run C=6` | `VIOLATION`, 11 of 11 lost | `2fadae64caf39380` |
| `disk=cut \| run C=9` | `VIOLATION`, 15 of 15 lost | `db965720dc775abf` |
| `disk=cut \| run C=12` | `VIOLATION`, 18 of 18 lost | `7a0e7ae1fbc04feb` |
| `disk=cut \| run C=15` | `VIOLATION`, 25 of 25 lost | `34f1e7303d43f938` |
| `disk=none \| run K=zipline@9+1` | OK | `d91da0e0be18c306` |
| `disk=none \| run` | OK | `8d0e5d7f284b379b` |

Every upload that a cut follows is still lost. The cut before step 12 now comes after 18
acknowledged uploads instead of 20: the guest's timing moved with the epoch.

**Without hydo.** Zipline's own `docker-compose.yml` on a GitHub runner, with `./uploads` on an
ext4 file system of a loop device. After 5 uploads of 20000 bytes, each answered `200`, a copy of
the device's file stands for the disk at a power cut. The copy made at once has an empty
`uploads/` folder, while PostgreSQL has the 5 rows. The copy made after `sync` has the 5 files
with 20000 bytes each.

`hydo/regressions/power-cut-empties-uploads.schedule` saves the schedule `disk=cut | run C=9`.

## Summary

Zipline 4.8.5 (bug campaign V): `hydo/onboard/examples/zipline` (RESULTS.md). Zipline's
`docker-compose.yml` with PostgreSQL 16. hydo-drive uploads files through `POST /api/upload` and
reads each one back from `/raw/<name>`. One candidate, not posted:

- New: a power cut a few seconds after acknowledged uploads leaves the files with 0 bytes, while
  their rows keep the size. Zipline never syncs an uploaded file (`disk=cut | run C=9`, all 15
  uploads empty, `fp=757ba8403b848a7a` on hydo 0.14.0).
