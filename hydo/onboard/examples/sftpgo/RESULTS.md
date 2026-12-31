# SFTPGo under hydo

SFTPGo (github.com/drakkan/sftpgo) is a self-hosted file server for SFTP, FTP, WebDAV, and HTTP.
It is written in Go, keeps its users in a database (SQLite in its Docker image), and stores the
uploaded files in a folder on the local disk. This example runs its Docker image in one guest and
looks for bugs that nobody reported.

## The short answers

- **What was found?** One candidate, not posted (section "The power cut"). WebDAV answers `201`
  for an upload. A power cut within about half a minute leaves the file with 0 bytes, or no file.
- **Where does the folder come from?** `hydo onboard --auto` imported `compose/docker-compose.yml`
  in bug campaign W. Its plan wrote to the administrator's API without a token, which the app refused, so
  the campaign wrote the plan of `hydo/workload/helper_drive.conf` by hand.

## The version

SFTPGo 2.8.0, the newest release (tag `v2.8.0`). The image is `drakkan/sftpgo:v2.8.0`, pinned in
`hydo-compose.lock.json`. The source was read at the same tag. The repository has no Compose
file, so `compose/docker-compose.yml` writes the documented `docker run` as one, with these
additions:

- the default administrator (`SFTPGO_DATA_PROVIDER__CREATE_DEFAULT_ADMIN`);
- WebDAV on port 10080 (`SFTPGO_WEBDAVD__BINDINGS__0__PORT`);
- the user `hydodrive`, which `SFTPGO_LOADDATA_FROM` loads from `compose/sftpgo-init/users.json`.

## The workload and the checks

- Each write uploads one small text file with a WebDAV `PUT`, with basic authentication.
- The check `writes` reads every acknowledged file back with a `GET` of the same path.
- `checks/eventually_drive_serves` uploads and reads one file after the faults end.

The service's `port` is 10080, so the network faults act on WebDAV.

## How to run it

Run these commands in a clone of SFTPGo at the tag `v2.8.0`, with hydo 0.15.0 installed:

```sh
cp -r <hydo checkout>/hydo/onboard/examples/sftpgo/compose/. .
cp -r <hydo checkout>/hydo/onboard/examples/sftpgo/hydo hydo
sh hydo/fetch-images.sh
hydo build hydo/hydo.yaml
hydo run "disk=cut | run C=10"
```

## The explorations

All ran on GitHub's KVM runners with the published hydo 0.15.0 Linux release, installed with
`install.sh --no-module`.

| exploration | failed | the failures |
|---|---|---|
| `--seeds 1-40` | 15 | 6 power cuts with acknowledged files lost; 3 with `disk=ioerr`; 6 with `disk=lying` |
| `--seeds 41-80 --new-faults` | 19 | 10 power cuts, each with acknowledged files lost; 3 with `disk=ioerr`; 6 with `disk=lying` |

`disk=ioerr` makes the data disk return I/O errors, and `disk=lying` drops writes that the disk
acknowledged. Neither is an SFTPGo bug. Of the 19 power cuts on an honest disk, 16 lost files. One of the 16,
seed 26, ended `ERROR check writes.acked-outcome could not be evaluated`, because hydo-drive counts a read that does not
answer `2xx` or `404` as no answer. Kills, pauses, clock steps, and network faults without a power
cut lost nothing.

## The power cut

**The runs.** Each schedule ran twice and gave the same fingerprint both times:

| schedule | result | fingerprint |
|---|---|---|
| `disk=cut \| run C=10` | 6 of 16 acknowledged files lost | `57a0b77c1db44f67` |
| `disk=none \| run K=sftpgo@10+1` (a kill at the same step) | OK | `277e6bb047822938` |
| `disk=none \| run` | OK | `e47eb2156e6870c0` |

**At the fingerprint epoch 11** (Milestone 553, tentative number). The image carries the re-pinned
hydo-drive (`d2172da5…`, with Milestone 545's read judgement and Milestone 550's session header)
and is of the epoch 11. The programs of the epoch 11's pass, over the published 0.15.1 Linux
release, ran each schedule twice on a KVM runner with an Intel Xeon Platinum 8573C, with the same fingerprint both
times:

| schedule | result | fingerprint |
|---|---|---|
| `disk=cut \| run C=10` | 16 of 16 acknowledged files lost | `2938f0656d49cd7d` |
| `disk=none \| run K=sftpgo@10+1` (a kill at the same step) | OK | `93643ae657908dfc` |
| `disk=none \| run` | OK | `72277c5011c81cc5` |

The cut before step 10 now finds all 16 files lost, not the 6 newest. The epoch 11's image moved
the guest's timing, so the cut comes before ext4 wrote out any of the uploads. The same schedule
with 0.15.1's hydo-drive (`ca6c5d5a…`) at the epoch 11 also lost all 16 (`2d4e1219b44a6343`,
twice, run 51718624208), so the re-pin does not cause it.

**At the fingerprint epoch 12** (Milestone 578, tentative number). The image carries the re-pinned
hydo-drive (`f72e324a…`, with Milestones 566, 571 and 575) and is of the epoch 12. The programs
of the epoch 12's pass, over the published 0.16.0 Linux release with the KVM kernels of the epoch
12, ran each schedule twice on a KVM runner with an AMD EPYC 9V74, with the same fingerprint both times:

| schedule | result | fingerprint |
|---|---|---|
| `disk=cut \| run C=10` | ERROR: 15 of 16 acknowledged files read back, the 16th undecided | `3f80d66507edfe08` |
| `disk=none \| run K=sftpgo@10+1` (a kill at the same step) | OK | `9300d48a2db5137b` |
| `disk=none \| run` | OK | `436380cf20f9c095` |

The cut before step 10 now comes after the kernel wrote the first 15 uploads out, and every one
of them reads back. The 16th, `r0-15`, was acknowledged just before the cut. The run's history
names it as acknowledged, but the outcomes file that the recovery boot carries from before the cut
has no line for it, so the read-back does not read it, and the messages check leaves its claim
undecided (Milestone 550): `ERROR check writes.acked-outcome could not be evaluated`.
The same schedules with 0.16.0's hydo-drive (`d2172da5…`) at the epoch 12 (run 52878151883, an AMD EPYC 9V74) lost 2 of the 16 files
(`644b5342213a68ea`): the epoch and hydo-drive's new bytes both move the cut against the writeback.
docs/OPEN-ITEMS.md item 332 has the missing outcomes line.

**What is on the disk.** `hydo inspect` at the end of the recovery boot shows the 6 newest files
in `/srv/sftpgo/data/hydodrive` with 0 bytes, and the 10 older ones with their 70 bytes.

**The window.** A variant of the folder has 130 steps, and 100 % network loss from step 10 on
stops the uploads. Cuts at steps 13, 20, 40, and 100 lost nothing. The cut at step 13 came more
than 32 s after the last acknowledged upload.

**The cause.** SFTPGo never syncs an uploaded file:

1. A WebDAV upload opens the target with `fs.Create` (`internal/webdavd/handler.go`, lines 276
   to 286), which is `root.OpenFile` in `internal/vfs/osfs.go` (lines 333 to 345).
2. At the end of the upload `webDavFile.closeIO` (`internal/webdavd/file.go`, lines 403 to 406)
   calls `File.Close()`, and SFTPGo answers `201`.
3. No file in `internal/` calls `Sync()`. ext4 writes the bytes out later, and a power cut before
   that leaves the file with 0 bytes, or no file at all.

**Without hydo.** A GitHub `ubuntu-24.04` runner ran the image with `/srv/sftpgo` on an ext4 loop
device. It created a user, uploaded one file, and ran `sync`. Then it uploaded 5 files of 20000
bytes, each answered `201`. A copy of the device's file made at once held only the first file. A
copy made after `sync` held all 6.

**Duplicates.** A search of SFTPGo's issues for `fsync`, `power loss`, `power failure`, `empty
file`, `0 bytes`, `zero size` and `sync data` on 2026-12-24 found no report of this. The draft of
the report is `~/.claude/voice/drafts/20261224-sftpgo-power-cut-empty-uploads.md` on the lead's
machine.

## Gaps of hydo that this example showed

- The plan of `hydo onboard --auto` sent basic authentication to `POST /api/v2/folders`. The
  OpenAPI description (`openapi/openapi.yaml`, lines 42 and 43) asks for a bearer token, which
  `GET /api/v2/token` gives for basic authentication.
- hydo-drive cannot sign in with basic authentication and then send a bearer token. Its
  resource's `header` lines go with every request, so both would be sent as `Authorization`
  (`hydo/crates/hydo-drive/src/lib.rs`, lines 531 to 553). The plan uses WebDAV instead.
