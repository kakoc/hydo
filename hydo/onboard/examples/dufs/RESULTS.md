# Dufs under hydo

Dufs (github.com/sigoden/dufs) is a small file server written in Rust. It serves a folder over
HTTP and WebDAV, and it takes uploads with `PUT`. This example runs its Docker image in one guest
and looks for bugs that nobody reported.

## The short answers

- **What was found?** One candidate, not posted (section "The power cut"). Dufs answers `201`
  for an upload. A power cut some seconds later leaves the file with 0 bytes, or no file.
- **Where does the folder come from?** `hydo onboard --auto` imported `compose/docker-compose.yml`
  in bug campaign X. It found no route that hydo-drive can write to, so the campaign wrote the
  plan of `hydo/workload/helper_drive.conf` by hand.

## The version

Dufs 0.48.0, the newest release (tag `v0.48.0`). The image is `sigoden/dufs:v0.48.0`, pinned in
`hydo-compose.lock.json`. The source was read at the same tag. The repository has no Compose file,
so `compose/docker-compose.yml` writes the README's `docker run` command as one: `/data -A`, which
serves `/data` and allows every operation.

## The workload and the checks

- Each write uploads one small text file with `PUT`.
- The check `writes` reads every acknowledged file back with a `GET` of the same path.
- `checks/eventually_drive_serves` uploads and reads one file after the faults end.

hydo's data disk is mounted at `/data` in the guest, so the Compose volume on `/data` is the data
disk itself (the warning at the top of `hydo/hydo.yaml`).

## How to run it

Run these commands in a clone of Dufs at the tag `v0.48.0`, with hydo 0.15.0 installed:

```sh
cp -r <hydo checkout>/hydo/onboard/examples/dufs/compose/. .
cp -r <hydo checkout>/hydo/onboard/examples/dufs/hydo hydo
sh hydo/fetch-images.sh
hydo build hydo/hydo.yaml
hydo run "disk=cut | run C=10"
```

## The explorations

All ran on GitHub's KVM runners with the published hydo 0.15.0 Linux release, installed with
`install.sh --no-module`.

| exploration | failed | the failures |
|---|---|---|
| `--seeds 1-40` | 16 | 5 power cuts with acknowledged files lost; 6 with `disk=ioerr`; 5 with `disk=lying` |
| `--seeds 41-80 --new-faults` | 13 | 7 power cuts with acknowledged files lost; 3 with `disk=ioerr`; 3 with `disk=lying` |

`disk=ioerr` makes the data disk return I/O errors, and `disk=lying` drops writes that the disk
acknowledged. Neither is a Dufs bug. Of the 19 power cuts on an honest disk, 12 lost files. Six of
the other 7 cut the power after at most two uploads. Kills, pauses, clock steps, and network
faults without a power cut lost nothing.

## The power cut

**The runs.** Each schedule ran twice and gave the same fingerprint both times:

| schedule | result | fingerprint |
|---|---|---|
| `disk=cut \| run C=10` | 9 of 15 judged files lost | `368269c37e1041cc` |
| `disk=none \| run K=dufs@10+1` (a kill at the same step) | OK | `22c91c87d155d562` |
| `disk=none \| run` | OK | `2eb7f4c7c94c0b5d` |

**What is on the disk.** `hydo inspect ls <session> /data` at the end of the recovery boot shows
the 10 newest files with 0 bytes, and the 6 older ones with their 68 bytes.

**The cause.** Dufs never syncs an uploaded file:

1. `handle_upload` (`src/server.rs`, lines 654 to 717) opens the target with `fs::File::create`
   (line 666), copies the request's body into it with `io::copy` (line 703), and sets the status
   `201` (line 715).
2. No file in `src/` calls `sync_all` or `sync_data`. ext4 writes the bytes out later, and a power
   cut before that leaves the file with 0 bytes, or no file at all.

**Without hydo.** `native/power-cut-copy.sh` ran on a GitHub `ubuntu-24.04` runner. It ran the
image with `/data` on an ext4 loop device, uploaded one file, and ran `sync`. Then it uploaded 5
files of 20000 bytes, each answered `201`. A copy of the device's file made at once held only the
first file. A copy made after `sync` held all 6.

**Duplicates.** A search of Dufs's issues for `fsync`, `power`, `sync_all`, `data loss` and
`empty file` on 2026-12-24 found no report of this. The draft of the report is
`~/.claude/voice/drafts/20261224-dufs-power-cut-empty-uploads.md` on the lead's machine.

## Gaps of hydo that this example showed

- `hydo onboard --auto` found no write route for Dufs. Its README documents the HTTP API
  (`curl -T` to upload, a `GET` to download), but the scan reads only route tables and OpenAPI
  descriptions.
- One power cut, seed 20 (`C=10`, 13 acknowledged files), passed with `12 judged, 1 undecided`.
  The undecided file was not checked by hand, so an OK verdict can hold a file that was not read
  back.
