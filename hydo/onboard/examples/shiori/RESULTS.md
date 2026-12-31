# Shiori under hydo

Shiori (github.com/go-shiori/shiori) is a self-hosted bookmark manager. It is written in Go and
keeps its bookmarks in SQLite by default, in its data folder on the local disk. This example runs
its Docker image in one guest and looks for bugs that nobody reported.

## The short answers

- **What was found?** One candidate, not posted (section "The power cut"). The API answers `200`
  for a saved bookmark. A power cut a few seconds later can lose it, because Shiori opens SQLite
  with `synchronous=NORMAL` in WAL mode.
- **Where does the folder come from?** `hydo onboard --auto` imported `compose/docker-compose.yml`
  in bug campaign W. Its plan wrote without a sign-in, which the app refused, so the campaign
  wrote the plan of `hydo/workload/helper_drive.conf` by hand.

## The version

Shiori 1.8.0, the newest release (tag `v1.8.0`, `da56f82`). The image is
`ghcr.io/go-shiori/shiori:v1.8.0`, pinned in `hydo-compose.lock.json`. The source was read at the
same tag. `compose/docker-compose.yml` writes the `docker run` of `docs/Usage.md` as a Compose
file. It also sets `SHIORI_HTTP_SECRET_KEY`, which `docs/Configuration.md` marks as required.

## The workload and the checks

- `hydo-drive` signs in with the default account of `docs/Usage.md` (`shiori`, `gopher`).
- Each write saves one bookmark with `POST /api/bookmarks`, without an archive.
- The check `writes` looks for every acknowledged bookmark by its title in `GET /api/bookmarks`.
- `checks/eventually_drive_serves` saves and reads one bookmark after the faults end.

## How to run it

Run these commands in a clone of Shiori at the tag `v1.8.0`, with hydo 0.15.0 installed:

```sh
cp -r <hydo checkout>/hydo/onboard/examples/shiori/compose/. .
cp -r <hydo checkout>/hydo/onboard/examples/shiori/hydo hydo
sh hydo/fetch-images.sh
hydo build hydo/hydo.yaml
hydo run "disk=cut dseed=0 | run C=11 W=3d74f1b0,p2,q1,r600"
```

## The explorations

All ran on GitHub's KVM runners with the published hydo 0.15.0 Linux release, installed with
`install.sh --no-module`.

| exploration | failed | the failures |
|---|---|---|
| `--seeds 1-40` | 13 | 4 power cuts with acknowledged bookmarks lost; 4 with `disk=ioerr`; 5 with `disk=lying` |
| `--seeds 41-80 --new-faults` | 16 | 8 power cuts with acknowledged bookmarks lost; 2 with `disk=ioerr`; 6 with `disk=lying` |

`disk=ioerr` makes the data disk return I/O errors, and `disk=lying` drops writes that the disk
acknowledged. Neither is a Shiori bug. Of the 20 power cuts on an honest disk, 12 lost
bookmarks. Kills, pauses, clock steps, and network faults without a power cut lost nothing.

A first exploration ran without `SHIORI_HTTP_SECRET_KEY`. There every restart made a new random
key, so the client's session became invalid. The legacy API then panics in `checkError`
(`internal/webserver/handler-api.go`, line 190) and closes the connection without an answer,
instead of answering `401`. The client cannot tell such an answer from a network fault. This is
a small bug, not drafted.

## The power cut

**The runs.** Each schedule ran twice and gave the same fingerprint both times:

| schedule | result | fingerprint |
|---|---|---|
| `disk=cut dseed=0 \| run C=11 W=3d74f1b0,p2,q1,r600` (seed 42) | 11 of 11 acknowledged bookmarks lost | `eb54c4256b0d8f89` |
| `disk=none \| run K=shiori@10+1` (a kill) | OK | `9f3ab8a9b804700d` |
| `disk=cut \| run C=10` | OK | `e699ecc29ba8ebe7` |

**At the fingerprint epoch 11** (Milestone 553, tentative number). The image carries the re-pinned
hydo-drive (`d2172da5…`, with Milestone 545's read judgement and Milestone 550's session header)
and is of the epoch 11. The programs of the epoch 11's pass, over the published 0.15.1 Linux
release, ran each schedule twice on a KVM runner with an Intel Xeon Platinum 8573C, with the same fingerprint both
times:

| schedule | result | fingerprint |
|---|---|---|
| `disk=cut dseed=0 \| run C=11 W=3d74f1b0,p2,q1,r600` (seed 42) | 10 of 10 acknowledged bookmarks lost | `1642e033b383a8fd` |
| `disk=none \| run K=shiori@10+1` (a kill) | OK | `96eb108ede6e056a` |
| `disk=cut \| run C=10` | 15 of 15 acknowledged bookmarks lost | `3c2a429957ccde38` |

The cut before step 10 passed before and loses every bookmark now. The epoch 11's image moved the
guest's timing, so the cut comes before the kernel wrote the WAL out. The same schedule with
0.15.1's hydo-drive (`ca6c5d5a…`) at the epoch 11 also lost all 16 of its bookmarks
(`ac3fe32456609532`, twice, run 51718624208, an AMD EPYC 9V74), so the re-pin does not cause it.

**At the fingerprint epoch 12** (Milestone 578, tentative number). The image carries the re-pinned
hydo-drive (`f72e324a…`, with Milestones 566, 571 and 575) and is of the epoch 12. The programs
of the epoch 12's pass, over the published 0.16.0 Linux release with the KVM kernels of the epoch
12, ran each schedule twice on a KVM runner with an Intel Xeon 6975P-C, with the same fingerprint both times:

| schedule | result | fingerprint |
|---|---|---|
| `disk=cut dseed=0 \| run C=11 W=3d74f1b0,p2,q1,r600` (seed 42) | ERROR: 10 of 11 acknowledged bookmarks read back, the 11th undecided | `79554c0cce67ecf5` |
| `disk=none \| run K=shiori@10+1` (a kill) | OK | `cd93a1b1afe5de8e` |
| `disk=cut \| run C=10` | OK, 16 acknowledged bookmarks read back | `2fb2c53e26d3f215` |

Both power cuts now come after the kernel wrote the WAL out, so no bookmark is lost. In seed 42's
run the last bookmark, `r0-10`, was acknowledged just before the cut, and the outcomes file that
the recovery boot carries has no line for it. The messages check leaves its claim undecided
(Milestone 550, docs/OPEN-ITEMS.md item 332). The same schedules with 0.16.0's hydo-drive (`d2172da5…`) at the epoch 12 (run 52878151883, an AMD EPYC 7763) lost 7 of
11 (`91389be5e7698b61`) and 10 of 16 (`abde6a3aff7fb2fe`). Both the epoch and hydo-drive's new
bytes move the cut against the writeback, and the finding stays: `synchronous=NORMAL` loses
acknowledged bookmarks when the cut comes before the writeback.

**The cause.** `internal/database/sqlite.go` opens the database in WAL mode (line 130) with
`PRAGMA synchronous=NORMAL` (line 141). In this mode SQLite does not sync the WAL at a commit. A
power cut before the kernel writes the WAL out rolls the commits back. The SQLite documentation
says so for `synchronous=NORMAL` in WAL mode.

**Without hydo.** A GitHub `ubuntu-24.04` runner ran the image with the data folder on an ext4
loop device. It signed in, saved one bookmark, and ran `sync`. Then it saved 5 bookmarks, each
answered `200`. A copy of the device's file made at once held only the first bookmark. A copy
made after `sync` held all 6.

**Duplicates.** A search of Shiori's issues for `synchronous`, `power loss`, `power outage`,
`WAL`, `lost bookmarks`, `database corrupted` and `data loss` on 2026-12-24 found no report of
this. The draft of the report is
`~/.claude/voice/drafts/20261224-shiori-power-cut-loses-bookmarks.md` on the lead's machine.

## Gaps of hydo that this example showed

- `docs/Usage.md` (lines 93 to 96) names the default account in a code block, as `username:
  shiori` and `password: gopher`. `hydo onboard --auto` did not find it, so its plan wrote
  `POST /api/v1/tags` without a sign-in and got `401`.
- In the first exploration, two runs with a power cut (seeds 7 and 26) ended `ERROR check
  writes.acked-outcome could not be evaluated` instead of a lost write. hydo-drive counts a read that does not answer `2xx` or `404` as no answer.
