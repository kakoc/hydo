# Papra under hydo

Papra (github.com/papra-hq/papra) is a self-hosted archive for documents. It is written in
TypeScript on Node.js, keeps its records in SQLite, and stores each uploaded document as a file
in its data folder on the local disk. This example runs the documented Compose file in one guest
and looks for bugs that nobody reported.

## The short answers

- **What was found?** One candidate, not posted (section "The power cut"). A power cut a few
  seconds after uploads answered `200` leaves their files with 0 bytes, while their rows keep
  the sizes. hydo 0.15.0 reports such a run as `ERROR`, not as a lost write.
- **Where does the folder come from?** `hydo onboard --auto` imported `compose/docker-compose.yml`
  in bug campaign W. It found no route of the app to write to, so the campaign wrote the plan of
  `hydo/workload/helper_drive.conf` by hand.

## The version

Papra 26.8.0, the newest release (tag `@papra/app@26.8.0`, `8475d32`). The image is
`ghcr.io/papra-hq/papra:26.8.0-rootless`, pinned in `hydo-compose.lock.json`. The source was read
at the same tag. `compose/docker-compose.yml` is the Compose file of the documentation's page
`self-hosting/installation/docker-compose`, with the image of the tag and a test `AUTH_SECRET`. The app runs with
`writable: overlay`, because its image's build gives the program's own folder to its user.

## The workload and the checks

- `hydo-drive init` signs up the first user (`POST /api/auth/sign-up/email`), signs in (the cookie
  `better-auth.session_token`), and creates one organization.
- Each write uploads one small text document (`POST /api/organizations/{id}/documents`, multipart).
- The check `writes` reads every acknowledged document's file back from
  `GET /api/organizations/{id}/documents/{documentId}/file` and compares the bytes.
- `checks/eventually_drive_serves` uploads and reads one document after the faults end.

## How to run it

Run these commands in a clone of Papra at the tag `@papra/app@26.8.0`, with hydo 0.15.0 installed:

```sh
cp -r <hydo checkout>/hydo/onboard/examples/papra/compose/. .
cp -r <hydo checkout>/hydo/onboard/examples/papra/hydo hydo
sh hydo/fetch-images.sh
hydo build hydo/hydo.yaml
hydo explore --seeds 1-20
```

## The explorations

All ran on GitHub's KVM runners with the published hydo 0.15.0 Linux release, installed with
`install.sh --no-module`. A run takes about 3 minutes, so 20 seeds and their shrinks took 1 h 52
min.

| exploration | failed | the failures |
|---|---|---|
| `--seeds 1-20` | 5 | 4 with `disk=ioerr`; 1 with `disk=lying` |
| `--seeds 21-40` | 7 | 1 power cut with acknowledged documents unreadable; 2 with `disk=ioerr`; 4 with `disk=lying` |

`disk=ioerr` makes the data disk return I/O errors, and `disk=lying` drops writes that the disk
acknowledged. Neither is a Papra bug. The 40 schedules had 9 power cuts on an honest disk:

- seed 22 ended `ERROR check writes.acked-outcome could not be evaluated: no final state of the
  14 acknowledged operations was read back`;
- seeds 35 and 37 ended OK with 5 and 4 acknowledged documents that could not be read back
  (`7 judged, 5 undecided`, `2 judged, 4 undecided`);
- the other 6 read every document back.

Kills, pauses, clock steps, and network faults without a power cut lost nothing. The 40 schedules
of `--seeds 41-80 --new-faults` did not finish within the campaign.

## The power cut

**Without hydo.** A GitHub `ubuntu-24.04` runner ran `native/power-cut-copy.sh`: the documented
Compose file with `app-data` on an ext4 loop device. It uploaded one document and ran `sync`.
Then it uploaded 5 documents of 27019 bytes, each answered `200`. Copies of the device's file
made at once, 5 s later and 15 s later each held the 5 rows with `original_size` 27019, and
the 5 files with 0 bytes. A copy made after `sync` held all 6 files with their bytes.

**The cause.** Papra never syncs a document's file:

1. `createDocument` (`apps/papra-server/src/modules/documents/documents.usecases.ts`, line 145)
   saves the file with `documentsStorageService.saveFile`.
2. The filesystem driver's `saveFile`
   (`apps/papra-server/src/modules/storage/drivers/fs/fs.storage-driver.ts`, lines 23 to 51)
   pipes the upload into `fs.createWriteStream` and resolves on `finish`. No file of
   `apps/papra-server/src` calls `fsync`.
3. `saveOrganizationDocument` (`documents.usecases.ts`, line 387) inserts the row, and the route
   answers `200`. A power loss before ext4 writes the bytes out leaves the row next to a 0-byte
   file.

**hydo's runs.** Each schedule ran twice and gave the same fingerprint both times:

| schedule | result | fingerprint |
|---|---|---|
| `disk=cut dseed=0 \| run C=11 P=papra@1~444:4106 W=e195e771,p2,q2,r300` (seed 22) | ERROR, none of the 14 acknowledged documents read back | `ea222776d0508acb` |
| `disk=none dseed=0 \| run K=papra@11+1 P=papra@1~444:4106 W=e195e771,p2,q2,r300` (a kill) | OK | `a4feb79c09ddc045` |
| `disk=cut \| run C=10` | OK | `8672b303e59c0feb` |

**At the fingerprint epoch 11** (Milestone 553, tentative number). The image carries the re-pinned
hydo-drive (`d2172da5…`, with Milestone 545's read judgement and Milestone 550's session header)
and is of the epoch 11. The programs of the epoch 11's pass, over the published 0.15.1 Linux
release, ran each schedule twice on a KVM runner with an Intel Xeon Platinum 8370C, with the same fingerprint both
times:

| schedule | result | fingerprint |
|---|---|---|
| `disk=cut dseed=0 \| run C=11 P=papra@1~444:4106 W=e195e771,p2,q2,r300` (seed 22) | VIOLATION, 3 of 14 acknowledged documents lost (`r0-11` to `r0-13`) | `fe9135a531299ae2` |
| `disk=none dseed=0 \| run K=papra@11+1 P=papra@1~444:4106 W=e195e771,p2,q2,r300` (a kill) | OK | `4fbd274a0efb2653` |
| `disk=cut \| run C=10` | OK, 16 acknowledged documents read back | `31c05f72071f7f2a` |

hydo-drive now judges a download whose body ends before its `Content-Length`, so an empty
document is a lost write, and seed 22's power cut ends as `VIOLATION` instead of `ERROR`. With
the epoch 11's timing fewer of the documents were still in the page cache at the cut: 3 of the
14 read back empty.

**At the fingerprint epoch 12** (Milestone 578, tentative number). The image carries the re-pinned
hydo-drive (`f72e324a…`, with Milestones 566, 571 and 575) and is of the epoch 12. The programs
of the epoch 12's pass, over the published 0.16.0 Linux release with the KVM kernels of the epoch
12, ran each schedule twice on a KVM runner with an Intel Xeon 6975P-C, with the same fingerprint both times:

| schedule | result | fingerprint |
|---|---|---|
| `disk=cut dseed=0 \| run C=11 P=papra@1~444:4106 W=e195e771,p2,q2,r300` (seed 22) | VIOLATION, 3 of 15 judged documents lost (`r0-11` to `r0-13`) | `1436951909f5427f` |
| `disk=none dseed=0 \| run K=papra@11+1 P=papra@1~444:4106 W=e195e771,p2,q2,r300` (a kill) | OK | `0f97e63626740e06` |
| `disk=cut \| run C=10` | VIOLATION, 11 of 15 judged documents lost (`r0-0` to `r0-10` among them) | `da67a9bedba89f7e` |

The cut before step 10 passed at the epoch 11 and loses documents now. The same schedules with 0.16.0's hydo-drive (`d2172da5…`) at the epoch 12 (run 52878151883, an AMD EPYC 9V45) passed
both power cuts (`fd1fc72f9e0700da`, `1e591c03d661c006`). So both the epoch and hydo-drive's new
bytes move the moment of the cut against the kernel's writeback: which documents are still only in
the page cache at the cut depends on the guest's timing. The finding is the same: a document that
Papra acknowledged can read back empty after a power cut.

`hydo inspect` at the end of the seed 22 run shows 15 of the 17 files in
`/app/app-data/documents/<organization>/originals/` with 0 bytes. Each download answers `200` with
`Content-Length` set to the row's size (`documents.routes.ts`, line 382) and sends no bytes, so
hydo-drive counts the read as no answer, and the check reports `ERROR`. In the run with
`C=10`, every file kept its bytes.

**Duplicates.** A search of Papra's issues for `fsync`, `power loss`, `power outage`, `empty
file`, `0 bytes`, `corrupt` and `lost document` on 2026-12-24 found issue 1168, a 0-byte file
from the ingestion folder, which is another cause. The draft of the report is
`~/.claude/voice/drafts/20261224-papra-power-cut-empty-documents.md` on the lead's machine.

## Gaps of hydo that this example showed

- A lost write that the app serves as a truncated answer ends as `ERROR ... could not be
  evaluated` (seed 22), because hydo-drive counts a read whose body is shorter than its
  `Content-Length` as no answer.
- When only some acknowledged items cannot be read back, the check `acked_outcome` holds
  (`hydo/crates/hydo-history/src/messages/claims.rs`, lines 2098 to 2128): it is undecided only
  when no item was judged. Seeds 35 and 37 passed as OK with lost documents.
