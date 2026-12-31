# The SilverBullet server under hydo

SilverBullet (github.com/silverbulletmd/silverbullet) is a self-hosted notes app. Its server is
written in Rust and keeps each page as a Markdown file in a space folder on the local disk. This
example runs the documented Compose file in one guest and looks for bugs that nobody reported.

## The short answers

- **What was found?** One candidate, not posted (section "The power cut"). The server answers
  `200` for a saved page. A power cut within about half a minute leaves the page with 0 bytes.
- **Where does the folder come from?** `hydo onboard --auto` imported `compose/docker-compose.yml`
  in bug campaign W. It found no route of the app to write to, so the campaign wrote the plan of
  `hydo/workload/helper_drive.conf` by hand.

## The version

SilverBullet 3.0.1, the newest release (tag `3.0.1`, `1a4e3ad`). The image is
`ghcr.io/silverbulletmd/silverbullet:3.0.1`, pinned in `hydo-compose.lock.json`. The source was
read at the same tag. `compose/docker-compose.yml` is the Compose file of
`docs/Administration/Server/Docker.md` with the image of the tag.

## The workload and the checks

- `hydo-drive init` completes the setup wizard with `POST /.setup/api/complete`: the first
  administrator and a blank space at `/`.
- It signs in with the login form, `POST /.auth`, which sets the session cookie.
- Each write saves one page with `PUT /.fs/hydo/<name>.md`.
- The check `writes` reads every acknowledged page back with a `GET` of the same path.
- `checks/eventually_drive_serves` saves and reads one page after the faults end.

## How to run it

Run these commands in a clone of SilverBullet at the tag `3.0.1`, with hydo 0.15.0 installed:

```sh
cp -r <hydo checkout>/hydo/onboard/examples/silverbullet/hydo hydo
sh hydo/fetch-images.sh
hydo build hydo/hydo.yaml
hydo run "disk=cut | run C=10"
```

## The explorations

All ran on GitHub's KVM runners with the published hydo 0.15.0 Linux release, installed with
`install.sh --no-module`.

| exploration | failed | the failures |
|---|---|---|
| `--seeds 1-40` | 21 | 9 power cuts, each with acknowledged pages lost; 6 with `disk=ioerr`; 6 with `disk=lying` |
| `--seeds 41-80 --new-faults` | 19 | 10 power cuts, each with acknowledged pages lost; 3 with `disk=ioerr`; 6 with `disk=lying` |

`disk=ioerr` makes the data disk return I/O errors, and `disk=lying` drops writes that the disk
acknowledged. Neither is a SilverBullet bug. Every schedule with a power cut on an honest disk
lost pages. Kills, pauses, clock steps and network faults without a power cut lost nothing.

## The power cut

**The runs.** Each schedule ran twice and gave the same fingerprint both times:

| schedule | result | fingerprint |
|---|---|---|
| `disk=cut \| run C=10` | 16 of 16 acknowledged pages lost | `8c15c0337d0ecfbf` |
| `disk=none \| run K=silverbullet@10+1` (a kill at the same step) | OK | `1bcb8949b7d862bd` |
| `disk=none \| run` | OK | `2c2f82b09d1da311` |

**At the fingerprint epoch 11** (Milestone 553, tentative number). The image carries the re-pinned
hydo-drive (`d2172da5…`, with Milestone 545's read judgement and Milestone 550's session header)
and is of the epoch 11. The programs of the epoch 11's pass, over the published 0.15.1 Linux
release, ran each schedule twice on a KVM runner with an AMD EPYC 7763, with the same fingerprint both
times:

| schedule | result | fingerprint |
|---|---|---|
| `disk=cut \| run C=10` | 16 of 16 acknowledged pages lost | `86908003dd85ab96` |
| `disk=none \| run K=silverbullet@10+1` (a kill at the same step) | OK | `e7848019c2a7663e` |
| `disk=none \| run` | OK | `debb574b945236c1` |

**At the fingerprint epoch 12** (Milestone 578, tentative number). The image carries the re-pinned
hydo-drive (`f72e324a…`, with Milestones 566, 571 and 575) and is of the epoch 12. The programs
of the epoch 12's pass, over the published 0.16.0 Linux release with the KVM kernels of the epoch
12, ran each schedule twice on a KVM runner with an AMD EPYC 9V74, with the same fingerprint both times:

| schedule | result | fingerprint |
|---|---|---|
| `disk=cut \| run C=10` | 16 of 16 acknowledged pages lost | `f7a626b6bf9a51b4` |
| `disk=none \| run K=silverbullet@10+1` (a kill at the same step) | OK | `6088e1cab832841f` |
| `disk=none \| run` | OK | `f364bcfb9460db3f` |

The verdicts are those of the epoch 11.

**What is on the disk.** `hydo inspect` at the end of the recovery boot shows every acknowledged
page in `/data/spaces/<id>/hydo/` with 0 bytes. The page that `init` saved first kept its 80
bytes.

**The window.** A variant of the folder has 130 steps, and 100 % network loss from step 10 on
stops the saves. A cut at step 13 still lost all 16 pages, more than 21 s after the last
acknowledged save. Cuts at steps 20, 40, and 100 lost nothing.

**The cause.** The server never syncs a page:

1. `handle_fs_put` (`server/src/handlers/fs.rs`, line 766) calls `write_file` (line 813) and
   answers `200`.
2. `DiskSpacePrimitives::write_file` (`server-common/src/space/disk.rs`, lines 450 to 473)
   writes the page to a hidden sibling with `fs::write` and renames it over the target.
3. No `sync_all` follows for the file or its folder. ext4 writes the bytes out later, and a power
   cut before that leaves the file with 0 bytes, or no file at all.

The same repository syncs its semantic search store (`server-search/src/semantic/store.rs`, line
178) and its configuration (`bin/sb/src/config.rs`, line 552).

**Without hydo.** A GitHub `ubuntu-24.04` runner ran the documented Compose file with the data
folder on an ext4 loop device. It completed the setup, signed in, and ran `sync`. Then it saved 5
pages of 4011 bytes, each answered `200`. A copy of the device's file made at once held only
`index.md` in the space. A copy made after `sync` held all 5 pages.

**Duplicates.** A search of SilverBullet's issues for `fsync`, `power loss`, `power outage`,
`empty file`, `0 bytes`, `data loss` and `lost` on 2026-12-24 found no report of this. The draft
of the report is `~/.claude/voice/drafts/20261224-silverbullet-power-cut-empty-pages.md` on the
lead's machine.

## Gaps of hydo that this example showed

- `hydo onboard --auto` took `POST /.auth/register` as the first user's route. That route
  registers a client of the MCP sign-in (`server/src/handlers/mcp_oauth.rs`, line 261), and it
  answered `307` to `/.setup/`. The scan did not find the setup wizard's
  `POST /.setup/api/complete` (`server/src/multi/setup_api.rs`, line 181).
