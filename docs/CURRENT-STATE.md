# The current state of hydo's features

This page is the reference of the current values of every feature: what it does, which
milestone built it, where it ran, and where its details are. `AGENTS.md` keeps the values
that every agent needs, with one line per section of this page. `docs/HISTORY.md` holds
each milestone's evidence and the values that a later change replaced. The summary of each
onboarded example is at the end of its `RESULTS.md`.

Each paragraph gives the current values and where the details are.

## Releases and publishing

`AGENTS.md` gives the newest release. These are the releases before it.

hydo 0.15.1 was published on 2026-12-24 from the release commit `88ed6c0b` (the branch
`release-0.15.1`, merged into `main`). It is a release of small fixes on top of 0.15.0, at the
fingerprint epoch 10. It holds Milestones 546, 548 and 549, and the five examples of bug campaign
W. Its guest kernels, pinned assets, `hydo-drive` and kernel module source (srcversion
`379B6AA694B6CA42FAE5DFB`) are 0.15.0's. The GitHub release `v0.15.1` holds both tarballs, their
sources archives, the Mac signatures, the skill archive and `SHA256SUMS`:
`hydo-linux-0.15.1.tar.gz` `cab737e3…`, `hydo-mac-0.15.1.tar.gz` (signed and notarized)
`a46c28d4…` and `hydo-skill-0.15.1.tar.gz` `a5450d21…`. The tag's workflow (run 51664627337)
published the crates of `cargo install hydo`, `hydo-assert` on crates.io, PyPI and npm, and the Go
tag `sdk/go/v0.15.1`. The record is the section "The 0.15.1 release" of `docs/HISTORY.md`.

hydo 0.15.0 was published on 2026-12-24 from the release commit `aa3c4692` (the branch
`release-0.15.0`, merged into `main`). It holds Milestones 498 to 540, 542, and 543 at the
fingerprint epoch 10, with the seven guest kernels with SYN cookies. The Linux release ships the
kernel module source of `main` (srcversion `379B6AA694B6CA42FAE5DFB`). The GitHub release `v0.15.0`
holds both tarballs, their sources archives, the Mac signatures, the skill archive and
`SHA256SUMS`: `hydo-linux-0.15.0.tar.gz` `5d14dbaf…`, `hydo-mac-0.15.0.tar.gz` (signed and
notarized) `dec99f3f…` and `hydo-skill-0.15.0.tar.gz` `ebce3ddb…`. The tag's workflow (run
51578674938) published the crates of `cargo install hydo`, `hydo-assert` on crates.io, PyPI and
npm, and the Go tag `sdk/go/v0.15.0`. The record is the section "The 0.15.0 release" of
`docs/HISTORY.md`.

hydo 0.14.0 was published on 2026-12-22 from the release commit `f1c2651e` (the branch
`release-0.14.0`, merged into `main`). It holds Milestones 448, 454, 456 to 458, and 460 to 497 at
the fingerprint epoch 9, and the Linux release ships the kernel module source of `main` at
`921a64f50` (srcversion `0A6E3C6949244C0115815E0`). The GitHub release `v0.14.0` holds both
tarballs, their sources archives, the Mac signatures, the skill archive and `SHA256SUMS`:
`hydo-linux-0.14.0.tar.gz` `a78b30f0…`, `hydo-mac-0.14.0.tar.gz` (signed and notarized) `d15591f0…`
and `hydo-skill-0.14.0.tar.gz` `9686176d…`. The tag's workflow (run 51014244290) published the
crates of `cargo install hydo`, `hydo-assert` on crates.io, PyPI and npm, and the Go tag
`sdk/go/v0.14.0`. The record is the section "The 0.14.0 release" of `docs/HISTORY.md`.

hydo 0.13.1 was published on 2026-12-19 from the release commit `b2ea6bf9` (the branch
`release-0.13.1`, merged into `main`). It is 0.13.0 with one fix: an imported service whose user is
not root gets ready at the fingerprint epoch 8 (Milestone 472). `hydo build --check` warns of a
readiness check that an older import wrote with `chpst -u`. The GitHub release `v0.13.1` holds both
tarballs, their sources archives, the Mac signatures, the skill archive and `SHA256SUMS`:
`hydo-linux-0.13.1.tar.gz` `1286371a…`, `hydo-mac-0.13.1.tar.gz` (signed and notarized) `be5ec2c0…`
and `hydo-skill-0.13.1.tar.gz` `c83e67c3…`. The tag's workflow (run 50444536621) published the
crates of `cargo install hydo`, `hydo-assert` on crates.io, PyPI and npm, and the Go tag
`sdk/go/v0.13.1`. The Linux release ships the kernel module source of 0.12.0. The record is the
section "The 0.13.1 release" of `docs/HISTORY.md`.

hydo 0.13.0 was published on 2026-12-18 from the release commit `fc8b324b` (the branch
`release-0.13.0`, merged into `main`). The GitHub release `v0.13.0` holds both tarballs, their
sources archives, the Mac signatures, the skill archive and `SHA256SUMS`:
`hydo-linux-0.13.0.tar.gz` `b6648e69…`, `hydo-mac-0.13.0.tar.gz` (signed and notarized) `e2b78136…`
and `hydo-skill-0.13.0.tar.gz` `243817d9…`. Each platform was built twice to the same bytes, and a
KVM runner rebuilt the Linux tarball byte for byte with the pinned C compiler. The tag's workflow
(run 50336877917) published the crates of `cargo install hydo`, `hydo-assert` on crates.io, PyPI
and npm, and the Go tag `sdk/go/v0.13.0`. 0.13.0 holds Milestones 435 to 447, 449 to 453, and 459
at the fingerprint epoch 8, and its pass re-recorded every value of `hydo/onboard/recorded.json`
(docs/REBASELINE.md section 41). The Linux release ships the kernel module source of 0.12.0. The
record is the section "The 0.13.0 release" of `docs/HISTORY.md`.

hydo 0.12.0 was published on 2026-12-17 from the release commit `d9daf22b` (the
branch `release-0.12.0`, merged into `main`). The GitHub release `v0.12.0` holds both tarballs,
their sources archives, the Mac signatures, the skill archive and `SHA256SUMS`:
`hydo-linux-0.12.0.tar.gz` `308b41ec…`, `hydo-mac-0.12.0.tar.gz` (signed and notarized) `2a5b1c84…`
and `hydo-skill-0.12.0.tar.gz` `644de811…`. Each platform was built twice to the same bytes, and a
KVM runner with the bare-metal machine's C compiler rebuilt the Linux tarball byte for byte (open
item 237). The tag's workflow (run 49967571558) published the crates of `cargo install hydo`,
`hydo-assert` on crates.io, PyPI and npm, and the Go tag `sdk/go/v0.12.0`. The Homebrew tap names
0.12.0. 0.12.0 holds Milestones 423 to 434 at the fingerprint epoch 7. The Linux release ships the
overlayfs module of Milestone 434. The re-pin of `hydo-world`, `hydo-world-tls` and `hydo-grpc`
moved 9 hvx and 9 Mac images and no KVM image (docs/REBASELINE.md section 39). The final files
reproduce every recorded value on hvx, on the Mac and on KVM (AMD hosts). Milestones 435 to 459
are in 0.13.0. The record is
the section "The 0.12.0 release" of `docs/HISTORY.md`.

hydo 0.11.0 was published on 2026-12-14 from the release commit `4a50766d` (the branch
`release-0.11.0`, merged into `main`). The GitHub release `v0.11.0` holds both tarballs, their
sources archives, the Mac signatures, the skill archive and `SHA256SUMS`:
`hydo-linux-0.11.0.tar.gz` `782b776c…`, `hydo-mac-0.11.0.tar.gz` (signed and notarized)
`50d34e2d…` and `hydo-skill-0.11.0.tar.gz` `d89e1bfa…`, each platform built twice to the same
bytes. The tag's workflow (run 49280496106) published the crates of `cargo install hydo`,
`hydo-assert` on crates.io, PyPI and npm, and the Go tag `sdk/go/v0.11.0`; the Homebrew tap named
0.11.0, and `hydo/dist/releases.txt` has its lines. 0.11.0 holds Milestones 406 to 409 and 412 to
422 and the follow-up of Milestone 403 at the fingerprint epoch 7. Both releases ship the guest
kernels' symbol files. The re-pin of `hydo-world`, `hydo-world-tls` and `hydo-grpc` moved 9
hvx and 9 Mac images and no KVM image (docs/REBASELINE.md section 38). The final files reproduce
every recorded value on hvx and on KVM (AMD hosts), and on the Mac every value but three schedules
of the voting example. Milestones 423 to 434 are in 0.12.0. The record is the section "The 0.11.0
release" of `docs/HISTORY.md`.

hydo 0.10.0 was published on 2026-12-01 from the release commit `8fb42cf0` (the branch
`release-0.10.0`, merged into `main`). The GitHub release `v0.10.0` holds both tarballs, their
sources archives, the Mac signatures, the skill archive and `SHA256SUMS`:
`hydo-linux-0.10.0.tar.gz` `dc866395…`, `hydo-mac-0.10.0.tar.gz` (signed and notarized)
`47180207…` and `hydo-skill-0.10.0.tar.gz` `b3394d8d…`, each platform built twice to the same
bytes. The tag's workflow (run 46601148838) published the crates of `cargo install hydo`,
`hydo-assert` on crates.io, PyPI and npm, and the Go tag `sdk/go/v0.10.0`; the Homebrew tap names
0.10.0, and `hydo/dist/releases.txt` has its lines. The files and the prepared material are in
`hydo/dist/out/0.10.0/` of the main checkout. 0.10.0 holds Milestones 399 to 405 at the
fingerprint epoch 7, and both releases ship `guest/hydo-drive`. The re-pin of `hydo-world`,
`hydo-world-tls` and `hydo-grpc` moved 9 hvx and 9 Mac images and no KVM image
(docs/REBASELINE.md section 37). The final files reproduce every recorded value on the Mac, on
hvx and on KVM (AMD hosts). Milestones 406 to 422 are in 0.11.0. The record is the section "The
0.10.0 release" of `docs/HISTORY.md`.

hydo 0.9.0 was published on 2026-11-29 from the release commit `77ed1b96` (the
branch `release-0.9.0`, merged into `main`). The GitHub release `v0.9.0` holds both tarballs, their
sources archives, the Mac signatures, the skill archive and `SHA256SUMS`:
`hydo-linux-0.9.0.tar.gz` `05927817…`, `hydo-mac-0.9.0.tar.gz` (signed and notarized) `7305d4ba…`
and `hydo-skill-0.9.0.tar.gz` `ccaf39a4…`, each platform built twice to the same bytes. The tag's
workflow (run 46258701787) published the crates of `cargo install hydo`, `hydo-assert` on
crates.io, PyPI and npm, and the Go tag `sdk/go/v0.9.0`; the Homebrew tap names 0.9.0, and
`hydo/dist/releases.txt` has its lines. The files are in the GitHub release; the copies in
`hydo/dist/out/0.9.0/` of the main checkout were deleted at 0.11.0 for disk space. 0.9.0 holds Milestones 389, 390, 392 to 394, and 396
to 398 at the fingerprint epoch 7. The re-pin of `hydo-world`, `hydo-world-tls` and `hydo-grpc`
moved 9 hvx and 9 Mac images and no KVM image (docs/REBASELINE.md section 36). The final files
reproduce every recorded value on the Mac, on hvx and on KVM (AMD hosts). Milestones 399 to 405
are in 0.10.0. The record is the section "The 0.9.0 release, prepared for publication" of
`docs/HISTORY.md`.

hydo 0.8.0 was published on 2026-11-28 from the release commit `21710089` (the
branch `release-0.8.0`, merged into `main`). The GitHub release `v0.8.0` holds both tarballs, their
sources archives, the Mac signatures, the skill archive and `SHA256SUMS`:
`hydo-linux-0.8.0.tar.gz` `4953dfcd…`, `hydo-mac-0.8.0.tar.gz` (signed and notarized) `82eb06f5…`
and `hydo-skill-0.8.0.tar.gz` `b2ea956f…`, each platform built twice to the same bytes. The tag's
workflow (run 46170589466) published the crates of `cargo install hydo`, `hydo-assert` on
crates.io, PyPI and npm, and the Go tag `sdk/go/v0.8.0`; the Homebrew tap names 0.8.0, and
`hydo/dist/releases.txt` has its lines. The files and the prepared material are in
`hydo/dist/out/0.8.0/` of the main checkout. 0.8.0 holds Milestones 368 to 388, 391, and 395 at
the fingerprint epoch 7. Every recorded value was re-recorded at epoch 7 for it (docs/REBASELINE.md
section 35). The final files reproduce every recorded value on the Mac, on hvx and on KVM (AMD
hosts). Milestones 389, 390, 392 to 394 and 396 to 398 are in 0.9.0. The record
is the section "The 0.8.0 release, prepared for publication" of `docs/HISTORY.md`.

hydo 0.7.0 was published on 2026-11-27 from the release commit `7d1b66e2` (the
branch `release-0.7.0`, merged into `main`). The GitHub release `v0.7.0` holds both tarballs, their
sources archives, the Mac signatures, the skill archive and `SHA256SUMS`:
`hydo-linux-0.7.0.tar.gz` `132c35ab…`, `hydo-mac-0.7.0.tar.gz` (signed and notarized) `9c84e011…`
and `hydo-skill-0.7.0.tar.gz` `4b041655…`, each platform built twice to the same bytes. The tag's
workflow (run 45950230345) published the crates of `cargo install hydo`, `hydo-assert` on
crates.io, PyPI and npm, and the Go tag `sdk/go/v0.7.0`; the Homebrew tap names 0.7.0, and
`hydo/dist/releases.txt` has its lines. The files and the prepared material are in
`hydo/dist/out/0.7.0/` of the main checkout. 0.7.0 holds Milestones 362 to 367 at the fingerprint
epoch 6. The final files reproduce every recorded value on the Mac, on hvx (43 images and 141
schedules, each twice) and on KVM (AMD hosts). The record is the section "The 0.7.0 release" of
`docs/HISTORY.md`.

hydo 0.6.0 was published on 2026-11-26 from the release commit `58d443a6`. The
GitHub release `v0.6.0` holds both tarballs, their sources archives, the Mac signatures, the
skill archive and `SHA256SUMS`: `hydo-linux-0.6.0.tar.gz` `12fe3299…`, `hydo-mac-0.6.0.tar.gz`
(signed and notarized) `a303331f…` and `hydo-skill-0.6.0.tar.gz` `7d399d1b…`, each platform built
twice to the same bytes. The tag's workflow (run 45764772501) published the crates of `cargo
install hydo`, `hydo-assert` on crates.io, PyPI and npm, and the Go tag `sdk/go/v0.6.0`; the
Homebrew tap names 0.6.0, and `hydo/dist/releases.txt` has its lines. The files and the prepared
material are in `hydo/dist/out/0.6.0/` of the main checkout. 0.6.0 holds Milestones 340 to 361
at the fingerprint epoch 6, and the final files reproduce every recorded value on hvx, the Mac
and KVM (AMD hosts). The record is the section "The 0.6.0 release" of `docs/HISTORY.md`.

hydo 0.5.0 was published on 2026-11-22 from the release commit `4d43a6bd`. The
GitHub release `v0.5.0` holds both tarballs, their sources archives, the Mac signatures, the
skill archive and `SHA256SUMS`: `hydo-linux-0.5.0.tar.gz` `2b5d45fd…`, `hydo-mac-0.5.0.tar.gz`
(signed and notarized) `44860817…`, and `hydo-skill-0.5.0.tar.gz` `5eb0f84d…`. The tag's
workflow (run 45049415529) published the crates of `cargo install hydo`, `hydo-assert` on
crates.io, PyPI and npm, and the Go tag `sdk/go/v0.5.0`. The
files and the prepared material are in `hydo/dist/out/0.5.0/` of the main checkout. 0.5.0 holds
Milestones 304 to 314 and 317 to 339 at the fingerprint epoch 5, and the skill with hydo's
version. Every recorded value was re-recorded at epoch 5 for it (docs/REBASELINE.md section 29).
The final KVM check of the published Linux tarball (release step 4) did not run; the epoch-5 KVM
values came from this release's programs on six runners. The record is the section "The 0.5.0
release" of `docs/HISTORY.md`.

hydo 0.4.1 was published on 2026-11-19 from the release commit `14e09873`, in
these places:

- The GitHub release `v0.4.1`: both tarballs, their sources archives, and the Mac signatures.
- The Homebrew tap: `brew install kakoc/tap/hydo`.
- crates.io: the crates of `cargo install hydo`, and `hydo-assert`.
- PyPI and npm: `hydo-assert`. Go: the tag `sdk/go/v0.4.1`.
- The skill release `skill-v2.4.0` (the plugin `hydo`, command `/hydo:onboard`).

Since M332 the skill has hydo's version: its four version fields equal `hydo/VERSION` (0.5.0
now, `skill_check::` checks it). From 0.5.0 on the release `v<version>` carries the asset
`hydo-skill-<version>.tar.gz`, which both `build-release.sh` scripts make. 0.5.0 is the first
release with it. After it, the lead deletes the releases `skill-v1.0.0` to `skill-v2.4.0` and
their tags (docs/RELEASING.md, "Once, after 0.5.0 is published").

The release 0.4.1 is 0.4.0 with `hydo update` (M315), the five fixes of M316, and the skill
2.4.0. It came early, so that the manual upgrade from 0.4.0 is the last one (user, 2026-11-18).
Its fingerprint epoch is 4. It was cut from 0.4.0's release commit on the branch
`release-0.4.1`, which is merged into `main` (`docs/HISTORY.md` "The 0.4.1 release, published").
The rest of `main` after 0.4.0 waits for 0.5.0, that is Milestones 304 to 314 and 317 to 322,
and the fingerprint epoch 5. The release 0.4.0 was published on 2026-11-18 from `75db9ff9`,
with the skill release `skill-v2.3.3`. It adds Milestones 254 to 256 and 258 to 303 to 0.3.4, with the
fingerprint epoch 4. The files and prepared material of both releases are in
`hydo/dist/out/0.4.0/` and `hydo/dist/out/0.4.1/` of the main checkout. hydo 0.3.4 was
published on 2026-11-15 from `dee7da68`, with the skill release `skill-v2.3.1`.
The registries are published by `release.yml` on the tag. 0.3.4 adds Milestones 231, 233–253
and 257 to 0.3.3, as `docs/HISTORY.md` "The 0.3.4 release" says. The fingerprint epoch is 3. Both
releases ship M234's guest kernels with cgroups next to the old ones. 0.3.3 (`dad45fc9`) added
Milestones 228–230, 232, 239, and 240. A release with features raises the middle number, and the
last number is for small fixes only (user, 2026-11-15).
Plans keep `hydo_version: "0.3"` across releases: since M262 it means 0.3 or any newer 0.x, and
only an older hydo refuses a plan (`docs/RELEASING.md` step 1). The release index `hydo/dist/releases.txt` pins every published archive.
Since 0.2.0 the Linux release ships the KVM engine, and the Mac programs are signed and notarized.
`cargo install hydo` followed by `hydo setup` works on the Mac and, since M210, on Linux with KVM.
How to release: `docs/RELEASING.md` and `docs/PUBLISHING.md`. The files of each release and its
prepared material are in `hydo/dist/out/<version>/` of the main checkout. Their sha256 values are
in the release's section of `docs/HISTORY.md`.

**What 0.3.2 changed in the release** (`docs/HISTORY.md` "The 0.3.2 release"). The fingerprint
epoch stays 2.
The Linux release ships the KVM engine's SMP guest kernel `guest/bzImage-kvm-smp`, so
`--backend kvm --vcpus N` runs from it. Release step 6a ran on quick candidates and its fixes are
in. The released schemas (`hydo/schema/released/`) are the current ones again, a step that
0.2.0 to 0.3.1 skipped and docs/RELEASING.md step 1 now names. The release commit is `fbee09d4`.
Its five files and `SHA256SUMS` are also in `hydo/dist/out/0.3.2/` of the main checkout
(git-ignored), each platform built twice to the same bytes:

- `hydo-linux-0.3.2.tar.gz` `a6c1ef923843483b74be7f90e762be8e95499b4246f7b287ce4280847e160940`;
- `hydo-linux-0.3.2-sources.tar.gz` `58dbf9944d1f20f370ad7ed2addbf923651843d3571a2982942b89fe2329e5f7`;
- `hydo-mac-0.3.2.tar.gz`, signed and notarized,
  `2aec23c47241590d722e9de77e3a68c267045a0ed740c3450b757fe30505c03b`;
- `hydo-mac-0.3.2-sources.tar.gz` `bd5abc9010f871f9166ec39bbed7957ab6f626d9d3c0be16176ada20c21671ec`;
- `hydo-mac-0.3.2-signatures.tar.gz` `f1fa4a37d754d97edc7a1985eb7fa6cd92dd730c1dd50f6691ddaa85c1499527`.

The prepared material (release notes, the Homebrew formula, the release-index lines) is in
`hydo/dist/out/0.3.2/prepared/`. The KVM verification ran on GitHub's runners through a
one-off branch, now deleted, because the build machine cannot be reached. It passed on two
AMD EPYC models and on Intel Xeon 6975P-C hosts. On Intel a KVM fingerprint holds for one CPU
model only (open item 102).

**The Linux release's C compiler (M439, tentative number).** `hydo/dist/linux/build-release.sh`
compiles the C and assembly of the TLS code in `bin/hydo` and `bin/hydo-fetch-image` with the
pinned nixpkgs's `pkgsStatic.stdenv.cc` (`w6aac5il…`, GCC 13.2.0 with binutils 2.41), never with
the host's `cc`. The store path is in cache.nixos.org, and the script fetches it with
`nix-store -r` when it is missing. Two host compilers on the bare-metal machine and a GitHub
runner built the same tarball. A release's KVM check on GitHub's runners starts from the model
`hydo/dist/linux/kvm-release-check.yml` (docs/RELEASING.md step 4). The details are in
the section "The C compiler of the Linux release's programs" of docs/BUILD-PINS.md.

**Registry publishing from GitHub Actions.** A tag `v<major>.<minor>.<patch>` starts
`.github/workflows/release.yml`. It publishes the crates, the PyPI and npm packages, and the Go tag
with each registry's trusted publishing, so no token is stored. 0.3.0 and 0.3.1 were published
this way. Other tags, such as the action's moving tag `v1`, do not start it. `packages.yml`
dry-runs the packages on every pull request that changes one. The details are in
`docs/PUBLISHING.md`, section "Publishing from GitHub Actions" (M186).

## Fingerprints and epochs

**Fingerprints.** The fingerprint epoch is 12 (M578, tentative number). It was 11 from M553, 10
from M522, and 9 from M497. Before, it was 8 from M447, 7 from M376, 6 from M353, 5 from M317, 4
from M269, 3 from M234, 2 from M204, and 1 from M155. An image built at epoch 12 has the nine
defaults that M556 to M574 kept waiting for it (docs/REBASELINE.md section 52):

- the client partition sized from the file system's room (`client_fit`, M556);
- the services of a run of `start_after: started` started in turn, 2 s apart (`start_settle`,
  M556);
- the KVM engine's loop clock with room for three loops of one process (`kvm_loop_room`, M557);
- the start of each long service log, and its lines that name an error, read after a verdict
  that is not OK (`log_head`, M558);
- every fourth seed of `hydo explore`'s strategy `random` a seed of races (`explore_races`,
  M565);
- the retry tester's lines in the plans that `hydo onboard --auto` writes (`drive_retries`,
  M566);
- the KVM engine's clock page and console strings, with the four KVM guest kernels
  `bzImage-kvm-*-io-sc-pv` (`kvm_clock_page`, M564 and M569);
- the Mac engine's system-call clock stopping at the kernel's call of `el0_svc`
  (`hvm_svc_call`, M572);
- the Mac engine's clock page and console strings, with the three Mac guest kernels
  `Image-explore-*-io-sc-pv` (`hvm_clock_page`, M574).

The pass of M578 re-recorded the list at epoch 12 on hvx, KVM, and the Mac. Every image has new
bytes. Every KVM and Mac run moved, and on hvx one run of 141 moved (a failed run with a long log,
`log_head`). One verdict changed: on KVM the Qdrant example's pause at 235 ms passes. The
pause at 60 ms replaces it, and the failing starts are now 60, 130, and 194 ms. Six KVM runners, AMD
and Intel, wrote one list. It also re-pinned hydo-drive with M566's, M571's and M575's changes
(`f72e324a…` and `036161df…`), and re-ran the schedules of the examples' RESULTS.md files that cite
its values. The next release ships the KVM and Mac kernels with the clock page
(`docs/RELEASING.md`).

An image built at epoch 11 has the defaults that M547, M550, and M552 kept waiting for it
(docs/REBASELINE.md section 50):

- overlayfs on every engine for an image service's tmpfs with `copy_up` (M547);
- an acknowledged operation that the read-back could not read leaves a messages check's claim
  undecided, so such a run ends as `ERROR` (M550);
- a nameserver, `127.0.0.11`, in hydo's `/etc/resolv.conf` (M552).

The pass of M553 re-recorded the list at epoch 11 on hvx, KVM, and the Mac. Every image and run
moved. One verdict changed: on hvx `stack-errors-fix`'s
`disk=ioerr:5` run fails the restart of mysql instead of redis, the same class. It also re-pinned hydo-drive with M545's and M550's changes (`d2172da5…` and
`c851dd35…`) and re-ran the schedules of the examples' RESULTS.md files that cite its values.

An image built at epoch 10 has the defaults that M498 to M543 kept waiting for it
(docs/REBASELINE.md section 47):

- the KVM and Mac engines' system-call clocks;
- the KVM and Mac guest kernels with SYN cookies, with 48 bits of virtual address on the Mac, and
  booted with `norandmaps`;
- the loop clock, and KVM's guest debugging between breakpoints;
- Docker's two network settings in every network namespace, and `HOSTNAME` for each image
  service;
- hvx's disks over 4 GiB read from the image file (M527);
- `hydo explore` drawing pauses, clock jumps and one-way network faults by default (M530);
- the files of `/tmp/hydo` that a test names, carried across a power cut (M528);
- the KVM fingerprint's view of stale FXSAVE images, so that AMD and Intel hosts agree (M538);
- an image service's `/tmp` and `copy_up` tmpfs folders that start with the image's files (M543).

The pass of M522 re-recorded the list at epoch 10 on hvx, KVM, and the Mac. Every image and run
moved. Six verdicts changed,
and the schedules of seven runs moved:

- etcd 3.5.5's power cut, to step 21;
- the lying disk of the hvx quickstart;
- the KVM quickstart's `R=everysec` cut, to step 10;
- Qdrant's pause on KVM, to 235 ms.

A delta pass after batch 12 re-recorded what the late defaults move. On hvx that is 9 images and
32 runs, the four images of M528 that name files of `/tmp/hydo` and the five of M543 with image
services. It also re-recorded the 19 KVM runs (M538) and `hvm/redis-oci`. etcd 3.5.5's pause
schedule breaks `client.revisions_monotonic` again, as at epoch 9. On 2026-12-24 the Mac's part
re-recorded `hvm/voting` and checked the other 19 Mac images. The Mac quickstart's exploration
now finds 10 failures and four minimal schedules, and `hydo repro` reproduces 14 of 14.

An image built at epoch 9 has the defaults that M470 to M488 kept waiting for it (docs/REBASELINE.md
section 45):

- the hvx engine's CMOS clock, RAM tree hash and ticks at the guest's exits;
- the KVM engine's portable fingerprints;
- the Mac's initramfs, compressed on every thread;
- the guest's own host name in `/etc/hosts`, and each bridge service's own host name.

The pass of M497 re-recorded every value of the list at epoch 9 on hvx, the Mac, and KVM. Every
image and every run moved. One verdict changed: the disk errors of `hvx/stack-errors-fix` now
stop Redis's restart, not MySQL's. The NATS example's turn lengths moved to the new boundary.

An image built at epoch 8 has the defaults that M424 to M443 kept waiting for it (below). The pass of
0.13.0 re-recorded every value of the list at epoch 8 on hvx, the Mac, and KVM (docs/REBASELINE.md
sections 40 and 41). Every image and every run moved. One verdict changed: etcd 3.5.5's power cut moved from step
21 to step 20. An image built at epoch 7 boots the Mac and KVM guest
kernels with `/proc/<pid>/io` (M376, below). The pass of 0.8.0 re-recorded the list at epoch 7 on
hvx, the Mac and KVM (docs/REBASELINE.md section 35), the Mac's voting image last, on
2026-11-28. On hvx the epoch moved only the images' bytes. The runs that moved there are those of the
images that carry hydo's version. An
image built at epoch 6 carries the first boot's outcomes into a
recovery boot and gives the controller's commands a `PATH` (M353, below). The 0.6.0 pass
re-recorded every value of the list at epoch 6 on hvx, the Mac and KVM (docs/REBASELINE.md
section 31). An
image built at epoch 5 has the image services' launchers of M317, which mount the
system folders once per boot. Since M331 they also give each image service a `/tmp` of its own. On hvx an x86_64 image built at epoch 5 keeps time with its TSC
(M323, `guest.exact_tick`). The 0.5.0 release's pass re-recorded every value of the list at
epoch 5 (docs/REBASELINE.md section 29). An image built at epoch 3 or later boots the Mac and KVM guest kernels
with cgroups. An image built
at epoch 4 carries no saved regression: `hydo build` writes them beside it, as
`<image>.regressions.json`, so saving or editing one leaves the image's bytes and the other
regressions' runs alone. An image built before keeps them inside and is replayed from them. An
image built at epoch 4 also boots with cgroup2 mounted on `/sys/fs/cgroup` (M283). M302
re-recorded every value of the list at epoch 4. The pinned reproducers are
`disk=none dseed=4d5cb825dfaab05b | run K=redis@11+1 C=24` under `hydo run`: `a76d7fe857fdb37c`
(VIOLATION, order 11) on `explore-ob-stack-old-disk.img` (`dab0e76c…`) and `efbde7b57264be0f`
(OK) on `explore-ob-stack-fix-disk.img` (`d61cbf00…`), in `~/hydo/build/m204` on the bare-metal
machine. Their epoch-3 images (`b498b9c8…` and `c8fc9b42…`, in `~/hydo/build/m244`) give the same
two values on hvx. Their epoch-4 images (`728e344c…` and `b83e3d39…`, in `~/hydo/build/m302`)
give `e153f376096a072c` and `6a5c2fe208174af3` on hvx and `66da20bdbfafd6d2` and
`0bcce788f5ef3f4d` on KVM (AMD). Their epoch-5 images (`4b78d7a8…` and `8951cf69…`, in
`~/hydo/build/rel050`) give `b6e78273b1d21304` and `b531d6bcaa8489b7` on hvx and
`4b9f52b31c1a58b4` and `8672be7cd62d3d75` on KVM (AMD). Their epoch-6 images (`38f503b1…` and
`cd7d31c8…`, in `~/hydo/build/rel060`) give `db33d71069816103` and `c421af1ccb714225` on hvx and
`96b8fd4017db3274` and `87d6319a26da08c7` on KVM (AMD). Their epoch-7 images (`7dd445a8…` and
`d00c6481…`, in `~/hydo/build/rel080`) give the epoch-6 values on hvx and `8460a6161dd8cd55` and
`4c26ed448d1ad58d` on KVM (AMD). Their epoch-1 images in `~/hydo/build/m155` still give `1dc3677fb94053cf` and
`ba0aa0612502a1df` under this hydo, because an image keeps the defaults of its own epoch
(`hydo_image::defaults`). `hydo/onboard/examples/stack/build-reproducers.sh` rebuilds both
images. The quickstart's Redis example (its epoch-6 values are in docs/REBASELINE.md section 31)
gives at epoch 7 `2f5a6dc34e0c8ba6` (OK) and `f2715295eae4d5a2` (`C=12 R=everysec`, `k:1` lost)
on hvx, as at epoch 6.
On KVM (AMD) it gives `abe369f236f79c57`, and `C=11 R=everysec` loses `k:1` (`ab57b0e096f95548`). On the
Mac it gives `690ba17b113132a5` and `620ef75eee122006` (`k:0` lost). Every recorded example value is
in `hydo/onboard/recorded.json`, and
`hydo-bench rebaseline` checks or re-records them (`docs/REBASELINE.md` "How to re-baseline").

**The fingerprint epoch 6 (M353, tentative number).** The first step of 0.6.0. `hydo_image::EPOCH`
is 6, and two defaults are keyed on it in `hydo_image::defaults`:
- `guest.outcomes_after_cut` (M184) is on for an image built at epoch 6 or later
  (`outcomes_after_cut`). The recovery boot after a power cut then starts with the first boot's
  last outcome of every id in `$HYDO_OUTCOMES`. A check that looks ids up there no longer
  reports false losses or passes without checking. `false` turns it off.
- `guest.path` (M348) is on from epoch 6 (`command_path`), as M348 prepared.

An image built at epoch 5 or before keeps its epoch's defaults, so the pinned reproducers and
every recorded value of an older epoch stay. 28 manifests of 21 examples set
`outcomes_after_cut: true` by hand; they keep the line, and their bytes, until the pass. Every
value of `hydo/onboard/recorded.json` built at epoch 6 moves and waits for the 0.6.0 pass (open
item 105, docs/REBASELINE.md section 30). The reference is MANIFEST.md "Outcomes after a power
cut"; the details are in `docs/HISTORY.md` Milestone 353.

**The fingerprint epoch 7 (M376, tentative number).** `hydo_image::EPOCH` is 7. An image built at
epoch 7 or later boots the Mac and KVM guest kernels with per-process I/O accounting
(`CONFIG_TASKSTATS`, `CONFIG_TASK_XACCT`, `CONFIG_TASK_IO_ACCOUNTING`), so the guest has
`/proc/<pid>/io` (`hydo_image::defaults`, `proc_io`). Typesense 30.2's bundled brpc reads
`/proc/self/io` in a static initializer and stopped with SIGSEGV at every start on KVM (open item
188). The new kernels are builds beside the old ones: `bzImage-kvm-io`, `bzImage-kvm-smp-io`,
`bzImage-kvm-containers-io` and `bzImage-kvm-smp-containers-io` (`hv/kvm/linux/kernel-procio.nix`,
`PROCIO=1` of `build-kernel.sh`), and `Image-explore-io`, `Image-explore-netns-io` and
`Image-explore-containers-io` (`PROCIO=1` of `build-guest-cg.sh` and `build-guest-containers.sh`).
docs/BUILD-PINS.md "The guest kernels with /proc/<pid>/io" has the pins. `guest.proc_io: false`
(a format-1 addition) writes `"proc_io": false` into the image's record and boots the kernels of
epoch 6. An image built at epoch 6 or before keeps its kernels and values. hvx's kernel already
has the file and does not change. On KVM (GitHub's runners, Intel and AMD) the guest of an
epoch-7 image reads `/proc/self/io` with 1 and 2 vCPUs and with the kernels for containers. Each
schedule gives one fingerprint per CPU vendor, and an epoch-6 image gives its recorded values.
The Typesense example starts there: its clean run passes, and its three regressions fail as on
hvx. The 0.8.0 pass ran the Mac kernels first. An epoch-7 image's guest reads `/proc/<pid>/io`
there, also with the kernel for containers. An image built by 0.7.0 gives its recorded values. The
pass re-recorded `hydo/onboard/recorded.json` at epoch 7 (docs/REBASELINE.md section 35, open
item 105). The reference is MANIFEST.md "I/O accounting"; the details are in `docs/HISTORY.md`
Milestone 376.

**The fingerprint epoch 8 (M447, tentative number).** `hydo_image::EPOCH` is 8. An image built at
epoch 8 or later has these defaults of `hydo_image::defaults`, each of which a project can still
turn off by its key where it has one:

- the guest's `/etc/resolv.conf` (`guest.resolv_conf`, M431);
- each image service's own `/dev/shm` (M424) and own parent process (`own_parent:`, M428);
- the readiness checks as the service's user (`guest.ready_as_user`, M431);
- the services' logs in the run's directory after a verdict that is not OK
  (`guest.violation_logs`, M428);
- a `src:` folder with `copy_up` filled once, with a mark beside it, as Docker fills a named
  volume (M447; open item 238);
- the group 0 for a user id that the image's `/etc/passwd` does not name, as Docker gives it
  (M447; open item 229);
- the kernels for containers for an x86_64 image with a `writable: overlay` or `pid_namespace:
  true` service (M443, keyed on the epoch by M447). An arm64 image has them at every epoch.

An image built at epoch 7 or before keeps the defaults of its own epoch. With this hydo, the
quickstart's Redis example, `redis-oci` and `voting` built by 0.12.0 at epoch 7 give their 13
recorded values on hvx, and the pinned reproducers give theirs. The same examples built at epoch 8
give their recorded verdicts with new fingerprints. Every value of `hydo/onboard/recorded.json`
moves at the pass: hvx 141 runs, the Mac 76 and KVM 19 (docs/REBASELINE.md section 40). The
details are in `docs/HISTORY.md` Milestone 447.

## The engines

**The hvx engine.** The module (`hv/hvx/hvx.c`, ABI `hvx_abi.h`) boots Linux 6.6.35
deterministically, with guest RAM up to 8 GiB. Its clock counts VM exits, or the guest's retired
conditional branches with the PMU branch clock. Every module feature is opt-in; the engine turns on the
host-call port by default (M140), also with several vCPUs since M205. An image built at the
fingerprint epoch 5 boots with `tsc=reliable` and a virtual TSC step of 1 µs, so the guest's
clocks follow the virtual TSC exactly (M323). Since M261 a `cf=` power
cut comes at the first stop after the k-th flush, not at the workload's end. The run engine is the Rust
crate `hydo-hvx`, which runs inside `hydo` when the process can open `/dev/hvx`. Since M451
(tentative number) the module takes a sparse disk of up to 32 GiB (`HVX_DISK_SPARSE`), whose pages
take host memory at their first write. The engine asks for one for a disk larger than 4 GiB, and
`hydo build` allows such a disk when the module of `HVX_DEV` says so. A module without the
feature, such as the one that 0.13.0 ships, maps a disk of at most 4 GiB. The main module on the
bare-metal machine has it since M478 (tentative number), loaded on 2026-12-19 (open item 252).
The main module loaded now is from `main` at `c175f1113`, srcversion `379B6AA694B6CA42FAE5DFB`,
loaded on 2026-12-23 with `deploy-metal.sh load` (`ALL PASS (42 checks)`). It has M476's ticks
at the guest's exits, M480's bounds, M491's exit window and M527's disk read from the image file.
It is the module source that hydo 0.15.0 ships in `module/`. The module before it,
`0A6E3C6949244C0115815E0`, is the one that hydo 0.14.0 ships. Details:
`docs/HISTORY.md` Milestones 33, 66–69, 132, 137, 138, 156, 179, 451 and 478; the module's safety
net is `hv/hvx/SAFETY.md`.

**A disk read from the image file on hvx (Milestone 527, tentative number).** Before, the engine
copied every non-zero page of the image file into each VM. So a VM of an image of 6 GiB held its
whole root in host memory, and each fresh VM copied it again. The module's `HVX_SET_DISK_BASE`
puts the image file under a sparse disk. A page that the guest never touched reads as the file's
bytes, and takes memory only when something touches it. A virtio-blk request that needs such a
page ends the run loop as a host interrupt does. The module reads the page, and the guest executes
its doorbell again, so the guest sees the same bytes at the same instruction. These hold:

- The engine uses it for a disk larger than 4 GiB with `--disk-base on`, which hydo passes for an
  image of the fingerprint epoch 10 (`hydo_image::EpochDefaults::hvx_disk_base`), and for any
  disk with `HYDO_HVX_DISK_BASE=1`. `HYDO_HVX_DISK_BASE=0` turns it off. A module without the
  feature gets the copy, as before.
- The side module `hvxbf` passed the side suite with the feature off, and the four pinned
  reproducers gave their recorded values with `HYDO_HVX_DISK_BASE=1`. The safety net passed on a
  Xeon 6975P-C runner.
- A miss reads its aligned window of 64 pages. Flowise's disk of 6,209 MiB held 538 MiB in a run,
  in 108 s against 105 s with the copy. The Redis example with a data disk of 6,144 MiB held 7
  MiB. Each run gave the copy's fingerprint.
- The main module on the bare-metal machine has it since its reload on 2026-12-23
  (srcversion `379B6AA694B6CA42FAE5DFB`). `hvx_basefile_test` of `deploy-metal.sh` now runs there
  and gives `edc2748fe2704d2e`.

**The device of a run on hvx (M494, tentative number).** A side module is a copy of the module
with its own device, such as `/dev/hvxsb`, loaded next to the main module `/dev/hvx`. `HVX_DEV`
chooses the device. These four things hold:

- The engine prints the device it opened and the module behind it, for example `hydo-hvx: the
  device /dev/hvxsb (module hvxsb, srcversion 38C8E5602054A73BF3D8EFC)`.
- `hydo run` writes both into `result.json` (`engine.device`, `engine.module_srcversion`). It
  names a side module before the RESULT line, and it stops when the engine opened another device
  than `HVX_DEV` names.
- The engine program gets `HVX_DEV` among the words after `sudo env`, because `sudo` resets the
  environment.
- The explorer's record and result cache, and `hydo-bench rebaseline`'s cache, use the module of
  the configured device.
- `hydo run` and `hydo explore` take `--device PATH`, which sets `HVX_DEV` (M502, tentative
  number). The explorer and `hydo-bench`'s pools read the device line of each worker's engine
  when the worker starts. They stop with a message that names the worker, both devices and its
  `worker-<n>.err` when the engine opened another device.

Before, a `hydo run` started as a user through the bare-metal machine's `~/bin/hvx-run` ran on the
main module whatever `HVX_DEV` said. `hv/hvx/run-device.sh` checks a run's device in the scripts
that prove a module.

**A boot's stops without the host (M467, tentative number).** A controlled run on hvx stops after
every 16 events of the instruction clock, and at each stop the engine waited for the host's
answer. Now the host says `QUIET` at a stop while the schedule's controller would do nothing at the
next stops that bring no line. The hvx engine then goes on at such stops without asking. The
skipped stops keep their numbers, so the transcripts and the fingerprints stay the same.
`HYDO_QUIET_STOPS=0` turns it off. Since M468 (tentative number) the KVM engine and the Mac
engine skip such stops too. They stop every 64 exits, so the Redis example's boot and run make
about 410 stops on them. The skipped stops saved 0.01 s per run on KVM and 0.002 s on the Mac.
A boot
also makes its disk, scans the image and takes its snapshots on up to four threads. The
Vaultwarden example's boot took 5.5 s instead of 8.2 s. Most of what remains is the kernel's two
one-second waits for a CMOS clock that the module does not answer. With `HVX_EXPLORE_PHASES=1` the
engine prints where a boot's time goes (`PHASES <tag> boot`, `BOOTSTOP`). Details:
`docs/HISTORY.md` Milestone 467 (open item 267).

**hvx's safety net.** The debug kernel and syzkaller run on GitHub's Intel runners through
`safety.sh runner` (M465), or on the build machine. A debug job boots each bundle on one host and
compares each module change with the baseline there. The 8573C runners lack the Monitor Trap
Flag in nested VMX, and the 6975P-C runners have a PMU that does not count branches exactly.
`run-debug.sh` names those skips, and `hv/hvx/SAFETY.md` has the table by model. Since M502
(tentative number) the VM skips the PMU clock's tests at once after `hvx_pmu_test` finds an
inexact PMU. A bundle's tests then take about 1,360 s on the 6975P-C instead of 6,300 s.
`SAFETY_CPU` limits the jobs to one CPU model. Milestone 451's
sparse disks and Milestone 454's `HVX_VM_TSC_JITTER` passed it, and Milestone 478 ran it on the
module of `main` with all three new features. syzkaller's description covers their ioctls and
flags, and `build-debug.sh` builds a baseline of an older module with its own header (`HVX_ABI`).

**Bounds on the loops with interrupts off (M480, tentative number).** No snapshot or ioctl
sequence makes the run loop hold a host CPU for long. A snapshot can put the branch count far
past the next tick of the PMU branch clock. With the in-kernel scheduler, a run call then lands
at most 256 ticks at one loop top, as a VM without the scheduler did before. `HVX_SET_SNAPSHOT`
refuses an RX FIFO of more than 8 frames, `HVX_SET_SCHED` refuses an NMI to reinject, and a
virtio-blk kick moves at most 1 GiB (`HVX_VQ_KICK_BYTES`). `hvx_bounds_test` checks each. The main
module has the bounds since its reload on 2026-12-21 (srcversion `51C0F04A0EDB55BDFBAFA72`).
Details: `docs/HISTORY.md` Milestone 480.

**The CMOS clock and the RAM's tree hash, waiting for the epoch 9 (M470, tentative number).** A
module built from `main` has the CMOS clock (`HVX_VM_CMOS_CLOCK`): the ports `0x70` and
`0x71` answer, and the time registers read the guest's virtual TSC as seconds since 1970-01-01. The
guest kernel then reads the clock at once instead of waiting a second of guest time for it,
twice per boot. The hvx fingerprints of an image of the fingerprint epoch 9 also hash guest RAM by
the tree of page hashes of the Mac and KVM engines (`hydo_hvx::ramtree`). Both are keyed on the
epoch 9 (`hydo_image::EpochDefaults::hvx_cmos_clock` and `hvx_ram_tree`), which is this hydo's
epoch since M497 (tentative number); an image of the epoch 8 or before runs as before. With a test image of the epoch 9 on the side
module `hvxrtc`, the Vaultwarden example's boot took about 3.0 s instead of 5.4 s. A
fingerprint of Chatwoot's 3 GiB guest took 0.23 s instead of 2.0 s. The main module on the
bare-metal machine has the clock since M478 (open item 270). Details: `docs/HISTORY.md`
Milestones 470 and 478.

**Ticks at the guest's exits, waiting for the epoch 9 (M476, tentative number).** The module
single-steps the last instructions before each tick of the branch clock, so that the tick lands
at its exact branch. In Linux that is about 1,700 steps per tick, 17 s of Chatwoot's boot of
77 s. A
module built from `main` has the flag `HVX_VM_EXIT_TICK`. A tick then lands at the guest's
next retired exit after its target branch (I/O, MMIO, CPUID, an MSR, RDTSC or HLT), which needs
no step. When no such exit comes within 65,536 branches, the tick lands at that branch, stepped
from 128 branches before it instead of 256. The flag is keyed on the epoch 9
(`hydo_image::EpochDefaults::hvx_exit_tick`, `--tick-landing exit`). The side module `hvxtl` ran
a test image of the epoch 9. Chatwoot's boot spent 7.1 s in steps instead of 17.1 s, and its run
3.1 s instead of 12.1 s. `HVX_EXPLORE_PHASES=1` prints the landing counters. The main module
has the flag since its reload on 2026-12-21 (srcversion `51C0F04A0EDB55BDFBAFA72`), so images of
the epoch 9 run on it (open item 270). Details:
`docs/HISTORY.md` Milestone 476.

**The guest's last exits when a phase runs out of time (M491, tentative number).** A module built
from this branch has the flag `HVX_VM_EXIT_WINDOW` (bit 14) and the ioctl `HVX_GET_EXIT_WINDOW`
(number 74). With the flag the module counts the guest's events and keeps a ring of the last
65,536. Each entry has the exit reason, the address, the mode, and whether the timer's interrupt
was due. An event is an exit that the guest made, or a tick of the branch clock. The ring is
allocated when the VM is made, and the exit path takes no lock. The record only reads the guest,
so no fingerprint moves: the four pinned reproducers gave their values with the record off and
on. `hydo-hvx` turns the flag on when the module has it (`HYDO_HVX_EXIT_WINDOW=0` turns it off).
When a phase runs out of its host time, the engine summarizes the phase's last tenth of host
time. The summary is the one of the Mac and KVM engines for a used-up exit budget (Milestone
484). The verdict becomes
`TIMEOUT <phase> (the guest was busy)` or `TIMEOUT <phase> (no timer interrupt reached the guest:
likely a hydo bug)`, and the controller adds the services not ready yet. Only the side module
`hvxew` has the flag until the main module is reloaded (open item 287). Details:
`docs/HISTORY.md` Milestone 491.

**The Mac engine.** `hydo/crates/hydo-hvm` runs arm64 Linux 6.6.35 through Hypervisor.framework,
with two guest kernels: `Image-explore`, and `Image-explore-netns` for `network: bridge`. An image
built at the fingerprint epoch 3 or later boots their builds with cgroups, `Image-explore-cg` and
`Image-explore-netns-cg` (M234, `docs/design/guest-cgroups.md`). An image built at epoch 7 or
later boots their builds with `/proc/<pid>/io` too, `Image-explore-io`, `Image-explore-netns-io`
and `Image-explore-containers-io` (M376). Its clock counts VM exits. The program is signed with `hv/hvm/hv.entitlements` before it runs.
An image's root file system is its initramfs, in guest RAM. With `guest.root: disk` (M284, a
format-1 addition, the default with `browser:`) the root is a read-only ext4 file system on the
disk, which a small initramfs mounts. `hydo build` makes it in a helper VM of the Mac engine.
From the fingerprint epoch 4 the disk's part of a fingerprint is a tree of 4 KiB block hashes
(M290, `hydo_hvm::disk`, also on KVM). The base's hashes are made once per process while the
guest runs, and a fingerprint hashes again only the blocks the run wrote. From the same epoch
the RAM's part is a tree of 4 KiB page hashes, made on half of the cores (M294,
`hydo_hvm::ramtree`). The KVM engine takes the hashes of the pages that the guest did not write
since its RAM base from the base. An older image keeps the byte-wise hash of every disk byte and
one chain of the word-wise mix over RAM. Since M335 a snapshot is a RAM base: a file in
`HVM_SNAP_DIR` named by its length and tree hash. Guest RAM is mapped from it privately, so the
kernel copies a page at its first write. The workers of one exploration find one another's bases
and share them, a restore maps the base again, and guest RAM is no longer locked. The explorer
counts half of the guest RAM once, and half of it and 256 MiB per worker. It lets as many workers
boot at once as fit. `HVM_RAM_SHARE=0` turns it off (`docs/design/mac-cow.md`). On macOS 27 and
later it is off unless `HVM_RAM_SHARE` is set, because the kernel panics on that mapping with
`[SPTM] VIOLATION_ILLEGAL_DOWNGRADE` (M395). Without RAM bases each snapshot keeps its own copy of guest RAM
in a sparse file. Since M487 (tentative number) the engine notes which pages of that file it
wrote. A snapshot and a restore then never read the file's holes, and a restore makes the
instruction cache coherent only over the pages it wrote. Before, every snapshot and restore read
the whole guest RAM, whatever the guest used. The resource account's dump of guest RAM at a run's
end now compares pages word by word and writes runs of pages at once. An exploration of Redis with
8 seeds and one worker took 89 s at 3,072 MiB and 39 s at 1,024 MiB. It now takes 30 s and 14 s,
with the same fingerprints. The engine raises the guest's IRQ line only at an
exit where the guest has interrupts unmasked. Since M459 (tentative number), a timer interrupt
can wait one tick period (4 ms of virtual time) for such an exit. Then the engine single-steps
the guest to the instruction that unmasks, where the guest takes it. Before, a guest whose only
exits came with interrupts masked never took it: MySQL 8.4's busy loop on `times()` at its start
spun until the exit budget ran out. An image built at the fingerprint epoch 7 or before waits one
second, so its recorded values stay (`hydo_image::EpochDefaults::prompt_timer_irq`). The details are
in Milestones 48, 51, 99, 143, 147, 284, 290, 294, 335, and 459.

**The guest's CPU on the Mac engine (M549, tentative number).** Hypervisor.framework shows the
guest other CPU features by the macOS SDK version in the engine program, which comes from the
Xcode of the build machine. With SDK 15.x it hides BTI (`ID_AA64PFR1_EL1`), and up to SDK 26.2 it
hides I8MM (`ID_AA64ISAR1_EL1`). So a `hydo-hvm` built on a GitHub runner (SDK 15.5) gave other
fingerprints than the release's build (SDK 26.5). The engine sets both fields from the host's CPU
(`sysctl hw.optional.arm.FEAT_BTI` and `FEAT_I8MM`) when it creates a vCPU. The program's
`build.rs` also writes SDK 26.5 into it. Every build then gives the values that 0.15.0 recorded,
also a runner's build, and runner builds can record Mac values again. A Mac whose CPU lacks a
feature still shows the guest another CPU.

**The KVM engine.** `hydo/crates/hydo-kvm` runs the x86_64 images on stock Linux KVM, without the
module or root, with one vCPU and a patched guest kernel (`bzImage-kvm`). With `--vcpus N` it runs
2 to 8 vCPUs in turns of counted exits with the SMP kernel `bzImage-kvm-smp`
(`docs/design/kvm-vcpus.md`, M219). An image built at the fingerprint epoch 3 or later boots their
builds with cgroups, `bzImage-kvm-cg` and `bzImage-kvm-smp-cg` (M234; `hydo_kvm::kernel` picks by
the image's epoch). An image built at epoch 7 or later boots their builds with `/proc/<pid>/io`,
`bzImage-kvm-io` and `bzImage-kvm-smp-io` (M376). `hydo explore --turns` and `--sweep turns`
draw and search those turns (M227). Since M464 (tentative number) the clock jumps to its next
event when every vCPU that can run spins in a loop that the spin observer proved. Before, the
vCPUs took turns forever and the clock stood still. The stack's reproducers then gave their
verdicts on 2 and 4 vCPUs (`docs/design/kvm-vcpus.md`, "The parking rule"). The vCPU is at the
x86-64-v2 level, or at x86-64-v3 for `guest.cpu: v3` on a host whose KVM has AVX2 (M189;
`hv/kvm/v3-check.sh`). It runs on Intel and on AMD (GitHub's ubuntu-24.04 runners, 2026-11-08).
Its fingerprints are its own. They differ between CPU vendors, because the guest's FXSAVE writes
other bytes into its RAM on AMD. On Intel they differed between CPU models only in DR6's host
bits, which leave the fingerprint of an image built at epoch 3 or later (M252). The AMD EPYC
7763, 9V45, and 9V74 agree, and the recorded KVM values are theirs since M244, and at epoch 4 since M302. The verdicts are
the same. Since M457 (tentative number) `HYDO_KVM_PORTABLE_FP=1` gives portable fingerprints, which
are the same on AMD and Intel hosts. A run makes the same exits on both. The portable form reads
each of the bytes that the CPU writes otherwise as one value. These are the mask of MXCSR, the x87
pointers, the flags that MUL leaves undefined, the hidden parts of unusable segments, and DR6. At
x86-64-v3 they include the x87 and SSE bits of each XSAVE header. Since M460 (tentative
number) this holds on 1, 2 and 4 vCPUs and at x86-64-v3. `hydo run` and `hydo explore` record the form
(`--fp portable`), and `hydo repro` repeats a run in it. A KVM run of the host's form from a CPU
of the other vendor is compared by its verdict. The explorer's result cache keys a portable run
by its form instead of the CPU, and `hydo explore --merge` treats portable parts from both vendors
as one machine. For an image of the epoch 8 or before the host's form stays the default, so every
recorded value stays (open items 258 and 261). For an image of the epoch 9 the portable form is
the default since M474 (tentative number), and `HYDO_KVM_PORTABLE_FP=0` keeps the host's form.
Since M497 (tentative number) the epoch is 9, and its pass gave the same KVM list on AMD and Intel
runners (docs/REBASELINE.md section 45). The view also reads saved RFLAGS in a general
register alike since M474. On GitHub's runners the 19 recorded KVM schedules and two more gave one
portable fingerprint each on AMD EPYC and Intel Xeon CPUs, with epoch-9 copies of the images. The
voting app's image gave one value per vendor at the epoch 9 (M538, tentative number). Intel's x87
pointer stayed in what glibc's lazy binding left of an FXSAVE image on the .NET worker's stack.
The stack's next frames had covered the image's mask. From the epoch 10 the view reads such
blocks alike (`hydo_image::EpochDefaults::kvm_stale_fxsave`), and the voting app's exploration of
the seeds 1 to 40 gives one list on AMD and Intel runners. The rule moves every KVM value of the
epoch 10 (open items 105 and 261). Pulsar's runs still give one value per vendor, with the same
`ctl` and verdicts. HotSpot's FXSAVE64 images keep Intel's x87 pointer where later frames covered
their control words. M548 (tentative number) found no fix at the source on stock KVM, and guest
kernels that zero freed memory did not make the runs one value (open item 261). The KVM guest
kernel never reads the CMOS clock, so the epoch 9 does not change its boot (open item 270). Details:
`docs/design/kvm-engine.md`, Milestones 159, 161, 175 and 189, and open item 45 in
`docs/HISTORY.md` Milestone 187. Some guest loops make no VM exits and store to memory, for
example TigerBeetle's polling of io_uring. The full-state cycles prove such a loop by the whole
vCPU state and a dirty-page compare (M194; `hydo/explore/RESEARCH-kvm-exit-free.md`). With them
TigerBeetle's single replica gives one fingerprint per schedule on Intel and on three AMD EPYC
models. Since the fingerprint epoch 2 (M204) they are on by default. Every KVM fingerprint now
leaves out what KVM keeps of a finished event. `HYDO_KVM_SPIN_STATE=0` turns the cycles off. An
image built at epoch 1 runs as it did then (`hydo-kvm --image-epoch 1`). Since M451 (tentative
number) KVM has run the image-service keys of M428 and M431, `writable: overlay` (M434) and
`pid_namespace: true` (M443) with Redis, and `hydo onboard --auto` on Directus, on GitHub's AMD
and Intel runners. An s6-overlay image under `pid_namespace: true` did not finish its boot there.
M452 (tentative number) found the cause in Syncthing, not in s6-overlay. Syncthing measures its
hashing speed for a fixed time of its own clock at start. The KVM engine's clock moves only at
exits, so the measurement took about an hour. The engine now writes one line to `engine.log` when
the guest's clock moves less than a thousandth as fast as the host time of its computing. After
`HYDO_KVM_CRAWL_SECS` (300 s) of it the run ends as a SPIN that names the cause. `HYDO_KVM_ECHO` works under `hydo run` since M452 (open item
253).

**Speed on KVM (M472, tentative number).** `HYDO_KVM_PHASES=1` writes a line per boot and run into
the engine's log with where the host time went (`docs/design/kvm-engine.md`, "Where a run's host
time goes"). A full-state look of the spin observer turns KVM's dirty-page log on only at an
arrival in the kick's whole state. So the looks that prove nothing no longer write-protect guest
RAM. A `DUMP` for the resource account writes runs of pages. On GitHub's runners Twenty's run
without faults took 285 s to 392 s instead of 714 s to 1,242 s, with the same fingerprints.
Vaultwarden's `hydo onboard --auto` took about 97 s instead of 117 s. The recorded KVM values did not
move (open item 272). Since M469 (tentative number) the Mac engine has the same watcher (`HVM_CRAWL_SECS`), shared
in `hydo_engine_proto::crawl`, and both engines measure each phase afresh. Since M471 (tentative
number) one window of 30 s in which the clock moved pauses a crawl, and two in a row end it. A
guest kernel gets no timer tick while the guest computes between exits, so its work that waits
for the tick piles up. On the Mac its records of a shell loop's unmapped memory waited for ticks,
until the kernel's reclaim ran 10 s without an exit. Such a SPIN after a crawl now comes with
the watcher's own SPIN line, which names the crawl.

**An x86_64 image's own files read with two `debugfs` starts (M490, tentative number).**
`hydo` reads the files of an x86_64 image's `/etc/hydo`, and of its client partition's `.plan`,
with one listing and one batch of `cat` commands per process. Other files are read once per
process. Before, each read started a `debugfs`, and each start calls `fsync` on the whole image. A
`hydo run` of the 16-service example `hydo/onboard/examples/many-services` on hvx started 67 of
them, 9 s of a 55 s run on the loaded bare-metal machine; it now starts 3. Runs took 29.6 s to
33.3 s instead of 32.9 s to 55.0 s, with the same fingerprint. On GitHub's KVM runners a start
costs 3 ms, so a run gains about 0.17 s there. The guest's own work is most of the rest (open
item 278). Details: `docs/HISTORY.md` Milestone 490.

**An arm64 image's own files read once (M486, tentative number).** `hydo` reads the files under
`/etc/hydo` and the client archive's `hydo/` folder out of an arm64 image in one pass per process,
and answers later reads from that pass. Before, each read decompressed the whole initramfs. A
`hydo run` of the 16-service example `hydo/onboard/examples-mac/many-services` (a 1.1 GB root)
made about 46 such reads, 42 s of host time. Two runs took 57.3 s and 40.8 s instead of 101.8 s
and 105.8 s, with the same fingerprint. An exploration of three seeds named its first problem
after 72.7 s instead of 189.8 s, and its report came after 581 s instead of 703 s. Most of the
rest of such a run's host time is in three parts (open item 282):

- the guest's own work, where MySQL's first start is 84% of the boot's exits;
- the snapshots S0 and S1, with guest RAM in files;
- the resource account's dump of guest RAM, gone since M511 (tentative number): the engine reads
  the account from guest RAM itself.

Details: `docs/HISTORY.md` Milestone 486.

**Loops without VM exits (M274).** The Mac and KVM engines deliver interrupts at exits, so a
loop without exits gets no timer interrupt. The spin observers resolve loops that repeat the
whole machine; on the Mac the observer also looks at the return address since M274, so
TigerBeetle boots there. `guest.branch_tick: true` (a format-1 addition) makes the KVM engine
count the guest's user-mode conditional branches with a host performance counter. After 2^26 of
them without an exit it stops the vCPU at the exact count. Trap-flag steps from the counter's
overflow reach the count, and the timer comes there as at an idle HLT. It needs an Intel host whose counters count a
guest; of GitHub's runners only the Xeon 6975P-C hosts do. The Mac engine refuses the key, and
hvx ignores it. The design and the measurements are in `docs/design/exit-free-loops.md`.

**Loops through system calls on KVM (M498, tentative number).** A system call is no VM exit,
so a thread that loops through calls that neither block nor read the clock gets no timer tick.
Erlang's auxiliary thread `erts_aux_1` loops like this while the schedulers wait for the CPU, so
RabbitMQ ended as a SPIN on KVM, with or without `+sbwt none`. The KVM engine's system-call clock
stops the vCPU at the guest kernel's system-call entry with a hardware breakpoint. In a stretch without
an exit, each call whose count reaches 64 moves the clock by 8 steps, as an exit does with one. It is the
default for images of the fingerprint epoch 10 (`EpochDefaults::kvm_syscall_clock`), and
`HYDO_KVM_SYSCALL_CLOCK=64:8` turns it on for older images. With it one RabbitMQ node and a
three-node cluster pass on KVM, twice with one fingerprint. AMD and Intel hosts give the same values. Zulip and Plane, which
use RabbitMQ, run too. A
RabbitMQ boot takes about 40 per cent more host time. RabbitMQ's streams replicate on the KVM
and Mac kernels only from the fingerprint epoch 10, whose kernels have SYN cookies (M510, open
item 295). The design is in
`docs/design/exit-free-loops.md`.

**Loops through system calls on the Mac engine and hvx (M507, tentative number).** The Mac engine
has the same clock since M507: a hardware breakpoint at the guest kernel's vector for exceptions
from user mode counts each `SVC`. It is the default for images of the fingerprint epoch 10
(`EpochDefaults::hvm_syscall_clock`), and `HVM_SYSCALL_CLOCK=64:8` turns it on for older images.
With it one RabbitMQ node and a three-node cluster pass on the Mac, each twice with one
fingerprint. Without it both end as a SPIN. hvx needs no such clock, because its clock counts the
guest's branches: both pass there unchanged. M507 also fixed the one divergent run of the KVM
engine's clock. On AMD hosts a full-state look at a kick where the vCPU had RF set proved a cycle
of no length. The look now gives up there, and 4,800 runs of the schedule on AMD and Intel hosts
gave one value.

**Speed on the Mac (M572, tentative number).** `HYDO_HVM_PHASES=1` writes a line per result into
the Mac engine's log with where the host time went, by the type of exit. In explorations at the
epoch 11 the system-call clock's stops took 36 % of Redis's engine time and 46 % of the voting
app's. Most of Redis's stops were page faults at the kernel's vector. From the fingerprint
epoch 12 the breakpoint is at the kernel's call of `el0_svc`, which only system calls reach
(`EpochDefaults::hvm_svc_call`, `HYDO_HVM_SVC_CALL`, docs/design/exit-free-loops.md). A snapshot's
own copy of guest RAM is written and read back on several threads at every epoch
(`HVM_COPY_THREADS`), with the same bytes. Explorations of Redis, redis-bridge and the voting app
took 21 %, 19 % and 18 % less time at the epoch 12 than with `main`. The values of the epoch 11
did not move, and each example gave one set of values at the epoch 12. The next cut is a clock
page in the guest kernel, as on KVM (open item 291).

**The clock page on the Mac (M574, tentative number).** The Mac guest kernels of the fingerprint
epoch 12 are `Image-explore-io-sc-pv` and its two twins. They read the clock from a page that the
engine keeps, and count their system calls there (`EpochDefaults::hvm_clock_page`,
docs/design/mac-clock-page.md). The n-th read since an exit gives the value of a trapped read. The
room for reads in memory ends before the timer's deadline, a device's completion, a preemption
point and the exit budget, so every interrupt comes at the same read. The 8250 driver moves the
console's strings and up to 256 bytes of typed input through the same page, one exit each.
Lock-step stops and typed input come at the next real exit after their exit count. Explorations of
Redis, redis-bridge and the voting app took 25 %, 39 % and 48 % less time than with Milestone
572's epoch 12. `HYDO_HVM_CLOCK_PAGE=0` and `HYDO_HVM_CONSOLE_STRINGS=0` turn the parts off. The
values of the epoch 11 did not move.

**Restores and fingerprints from the pages written (M576, tentative number).** After a snapshot
is taken or restored, the Mac engine makes guest RAM read-only at stage 2 and lists the pages
that change. The guest's first write to a group of four pages stops the vCPU once, without an
exit of the guest. The devices name their writes. A restore of a snapshot's own copy rewrites
only the listed pages. A fingerprint takes the other pages' hashes from a cache of the
snapshot's (docs/design/mac-cow.md, "The pages a run wrote"). At the epoch 11 a Redis restore took
3.3 ms instead of 13.8 ms. A fingerprint took 0.9 ms instead of 11.3 ms. Explorations of Redis, redis-bridge and the
voting app took 33 %, 17 % and 4 % less time at the epoch 12. Every value stayed the same at the
epochs 11 and 12. `HYDO_HVM_WRITTEN_PAGES=0` turns it off. `HYDO_HVM_WRITTEN_CHECK=1` compares
each restore and fingerprint with the full work. RAM bases and the function contracts keep the
full work. On KVM, `HYDO_KVM_WRITTEN_PAGES=1` makes a restore to the base that guest RAM is mapped
from give back only the pages that the page map names. It is off by default: the measurement of
M578 (tentative number) found no gain, and the voting app's explorations took up to 7 % longer
with it (open item 291).

**Loops in user code without system calls (M514, tentative number).** A thread that spins in user
code while it waits for another thread of the same vCPU makes neither an exit nor a system call,
so no timer tick comes. The schedule's host token `loop=<hex>[,<hex>...]` names up to 32
addresses of such loops. From the start of the conversation the KVM and Mac engines count the
arrivals there with hardware breakpoints. Each arrival whose count reaches 64 in a stretch
without an exit moves the clock by 8 steps. At most two addresses are in at a time: those that
the running process maps as code. Both engines choose them at the context switch (M517). An
engine that ends a run as a SPIN in user code names the loop, and the host runs the schedule
again with the address added to `loop=`. That is the default for images of the fingerprint
epoch 10 (`EpochDefaults::loop_clock`), and `HYDO_LOOP_CLOCK=1` turns it on for older images.
hvx refuses `loop=`, because its clock counts the guest's branches. The section "The loop clock"
of `docs/design/exit-free-loops.md` has the design.

**One run finds every loop (M517, tentative number).** Until M546, a SPIN at a loop
did not end the run with the loop clock on. The engine counted at the loop from there on and went
on to the next. The
run is invalid, its verdict names every loop, and the host runs the schedule again once with all
of them. A worker's run that spins after S1 runs again from a fresh boot with `loop=`, as `hydo
run` does. The guest kernels of the epoch
10 boot with `norandmaps` (`EpochDefaults::norandmaps`). With it, Pulsar's boot on KVM needs one
search run and the run again. With the epoch 9's layout it needs five runs, not nine. The Mac's
`ledger-loop` now spins at three loops in three processes per request: one search run names all three, and 32 runs with them in `loop=`
gave one value per schedule. The example `rocketchat` gives its recorded finding
(`ea3ea1b0681552d1`).

**The guest's debug registers on KVM (M515, tentative number).** A kick at the guest's first `MOV`
to a debug register can come while KVM has given the guest the hardware's debug registers. A
full-state look's breakpoint then became the guest's own. One boot of 600 ended as a SPIN in
`cpu_init`. Frequent kicks made 22 of 1,600 boots end as a SPIN or with another value. The look
now gives up at such a kick, and the contracts' and the system-call clock's breakpoints wait
for the next run. From the fingerprint epoch 10 the engine keeps KVM's guest debugging on for
the whole run (`EpochDefaults::kvm_guest_debug`, `HYDO_KVM_GUEST_DEBUG`). The design is in
the section "The guest's debug registers" of `docs/design/kvm-engine.md`.

**The search's cost and the reported `loop=` (M524, tentative number).** A search run ends at the
end of the phase in which it found its loops. With `norandmaps`, the command for Pulsar's base
run on KVM took 1,625 s instead of 2,482 s, with the same fingerprint. An exploration's pool keeps
the loops that any run found. Each worker boots again once with them. Runs of the state search
and of shrinks that spin at a new loop run again the same way. An exploration of `ledger-loop`
took 33 s to 41 s instead of 81 s to 94 s on KVM. On the Mac it took 92 s instead of 329 s. The
values stayed the same. Every reported schedule carries its `loop=`: `hydo explore`'s records, and `result.json`
of `hydo run`. `hydo run` of each recorded schedule gave the explorer's value.

**A failure's run again with the loop clock (M536, tentative number).** On KVM at the epoch 10
the explorer's runs again of the failures of Pulsar and of the example `rocketchat` ended as a
SPIN or counted as not repeated. A worker's boot that finds a loop now boots again with it in
`loop=`. A worker's run records the schedule with its `loop=`, so its `ctl` value is the run
again's. A run again runs the reported schedule as given, and one without `loop=` runs from a
fresh boot. The KVM engine leaves the host's time at a stop and between runs out of a stretch
without exits. On GitHub's runners all 21 failures repeated: `rocketchat` on 1 and 2 workers,
Pulsar on 1 worker. `hydo run` of 6 recorded schedules gave the explorer's values.

**One loop per round (M546, tentative number).** At the epoch 10 one AMD KVM host gave a Pulsar
schedule two values: one search run named one loop and another named two. The loop search's run
after its first loop follows the host's timing, so the further loops that it names can differ
from run to run. The engines now end a run at its first SPIN at a loop, and the host runs the
schedule again from the start with that loop added. A further loop makes one more round. So the
loops that a schedule ends with are the same in every run on a host. `HYDO_LOOP_CLOCK=search`
keeps the old search. Pulsar and the example `rocketchat` spin at one loop and keep their
values, and Pulsar's search run ends at 32 s instead of 157 s. The Mac's `ledger-loop`, with
three loops, makes three rounds instead of one, and gives the values of the search
(`2f5ddb4bf82a69e6` for `disk=none | run` on the Mac).

**Room for three loops of one process (M557, tentative number).** The KVM engine counted at two
addresses of `loop=` per process, because the system-call clock and the context switch take two of
its four debug registers. Kestra's Java virtual machine spun at three loops on 4 vCPUs with turns,
and its run with all three in `loop=` still ended as a SPIN at the third. With the room, a process
that maps more addresses than fit beside the context switch's breakpoint gets that register too.
The engine then chooses again at the next exit or system call. It is the default from the
fingerprint epoch 12 (`EpochDefaults::kvm_loop_room`), and `HYDO_KVM_LOOP_ROOM` turns it on or
off for any image. The section "Room for three loops of one process" of
`docs/design/exit-free-loops.md` has the design.

**A limit of host time on every engine (M461 and M462, tentative numbers).** hvx ends a phase of
a run (the workload, the checks, the recovery) after 900 s of host time. The KVM engine
(`HYDO_KVM_WALL_SECS`) and the Mac engine (`HVM_WALL_SECS`) have the same limit since M462. Since
M469 (tentative number) its default there is 7,200 s, a limit for a run that would never end.
The longest real runs there took up to 2,268 s (Twenty on KVM). The crawl watcher ends a crawling
clock after 300 s. `--run-limit SECS` of `hydo run`, `hydo repro` and `hydo explore` sets it on every engine.
A phase that runs out of it ends with `TIMEOUT <phase>`, or with `ERROR host time <phase>` when the
engine made it slow. On hvx the cause is a turn `q=` shorter than the default on several vCPUs.
On KVM and the Mac it is a guest clock that moved less than a hundredth of the host time. The explorer counts the ERROR
as not run (`hydo_engine::is_host_time`). On KVM a workload that computed between reads of its
clock ended after 123 s with `--run-limit 120`, where it had not ended in an hour. Proof:
`docs/HISTORY.md` Milestones 461, 462 and 469 (tentative numbers); open items 262 and 263.

**Programs that time their own work (M454, tentative number).** `guest.clock_jitter: true` (a
format-1 addition) moves the guest's clock by a seeded amount at each read. On hvx that is 0 to
1,023 units of the TSC (`HVX_VM_TSC_JITTER`, a hash of the vCPU and its count of reads). On KVM
it is 0 to 1,023 ns at each read of the engine's clock port. Go's and AWS-LC's FIPS modes then start, each
schedule with one fingerprint (the example `fips-entropy`). The main module on the bare-metal
machine has the flag since M478 (open item 255). `guest.work_clock: true` moves the
KVM engine's clock by 2 ns for each user-mode conditional branch since the vCPU's last exit. The
branch tick's counter counts them, so the key needs the same Intel hosts. Syncthing's LinuxServer
image then starts in 5 to 8 s of host time on a Xeon 6975P-C, where it ended as a SPIN after
about 745 s. Other hosts refuse the image before the boot. hvx ignores the key, and the Mac
engine ignores it too. The design is in `docs/design/guest-clock.md` and
`docs/design/exit-free-loops.md`.

**Seeded counter reads on the Mac engine (M481, tentative number).** With `guest.clock_jitter:
true` each read of the Mac guest's counter `CNTPCT_EL0` first moves it by 0 to 63 ticks of 24 MHz,
a hash of the count of reads before it. Recent AWS-LC needs the key also outside FIPS mode: a Rust
program on rustls' default provider `aws-lc-rs` (aws-lc-sys 0.48) aborts with status 134 and
prints nothing without it. The example `rustls-entropy` then starts on all three engines, each
schedule with one fingerprint. A service that ends by SIGABRT with a log that names no cause gets
its program read in the image's root tree. When the program has AWS-LC's `jent_` functions, the
diagnosis names the cause and the key.
Recorded Mac values do not move (open item 284).

**Programs that gather entropy from the clock, found at the build (M489, tentative number).**
`hydo build --check` reads each program of `root.files` and each image service's program in its
image's layers. It warns about a manifest without `guest.clock_jitter: true` when a program has
AWS-LC's jitter source, AWS-LC's source paths, or Go's FIPS mode from Go 1.26 on. The answer for an
image is kept in the build folder's `clock-entropy/`; on `mysql:8.4` the first check spent 1.1 s on
it. `hydo onboard --auto` and `hydo compose` set the key, with a comment, in a manifest that they
write; an existing manifest gets only the warning. When a workload's shell ends with status 134,
the diagnosis reads the programs that its text names.

**The guest's clock on hvx (M319 and M323, tentative numbers).** Without a word on its command
line, hvx's guest kernel keeps time with `refined-jiffies`, which counts a tick as 999,848 ns.
Its periodic tick sets each next tick 1 ms after the one before. After t seconds of uptime a tick
is due 1 ms + 0.152 ms × t ahead on the virtual TSC. A busy guest late in a long run then needs
that much virtual time per tick. Its clock nearly stops, as in the ClickHouse runs that ended
`TIMEOUT workload` at 900 s (open item 157). Since M323 `guest.exact_tick` (a format-1 addition)
is on by default for an x86_64 image built at the fingerprint epoch 5. The hvx engine then boots
the guest with `tsc=reliable` and a virtual TSC that moves 1 µs per step. The guest's clocks are the
virtual TSC, 1.000003 s per second of it at every uptime. A clock read costs 2 µs of guest time,
and a program sees steps of 2 µs.

`tsc=reliable` with the old step of 41 µs made a read cost 82 µs, and ClickHouse then missed its
readiness deadline. M319's `clocksource=jiffies` stays for images built with its key: exact
ticks, but a busy guest's clock at 0.44 of the virtual TSC and steps of 1 ms. An image built
before epoch 5 boots as before. The Mac and KVM guest kernels read one counter for the clock and
the timer, so they have no gap. The reference is the section "The guest's timer tick on hvx" of
MANIFEST.md; the comparison of the four ways is in `docs/HISTORY.md` Milestone 323.

## The guest and its images

**The cgroup2 mount (M283, tentative number).** From the fingerprint epoch 4 the host controller
mounts the cgroup2 file system on `/sys/fs/cgroup` at the start of every boot, before the S0
snapshot, with the agent's existing `mount` primitive. So the agent and its pin stay, and an
image's bytes do not change with it. A recovery boot and a reboot start from S0 and have it too.
`guest.cgroup2: false` (a format-1 addition) turns it off, and an image built before epoch 4
mounts nothing, as before (`hydo_image::defaults`, `cgroup2`). A program that reads
`/proc/self/cgroup` at start (Seastar, Dragonfly) finds its `0::/` line, so the Dragonfly and
Redpanda examples no longer mount cgroup2 in `setup:`. A pause of threads uses the mount and
mounts nothing more. An image service's root of an image built before epoch 5 gets `/sys` by a
bind that is not recursive: its programs see the `0::/` line but no cgroup2 files. From epoch 5
the bind is recursive, so they see the files too (M338). hvx, the Mac engine and KVM (four Intel
runners) ran it; a second KVM run of the one-off workflow `tmp-cgroup2-kvm` is open item 144. The reference is MANIFEST.md "The cgroup2
mount"; the design is the last section of `docs/design/guest-cgroups.md`.

**The CPU's caches (M203, the default since M204).** The key `guest.cpu_cache` (a format-1
addition) makes the CPUID leaves 2, 4 and `0x80000006` describe one fixed hierarchy on hvx and
KVM. It has 32 KiB L1 data and instruction caches, a 256 KiB L2, and an 8 MiB L3. The values are
the same on every host and on both engines. Without it, the glibc 2.28 of Red Hat Enterprise
Linux 8 and its rebuilds crashes in its AVX `memcpy` at `guest.cpu: v3`. It is on for x86_64
images built at the fingerprint epoch 2 and later, and `false` turns it off. An image built at
epoch 1 keeps it off unless its manifest says `true`. On hvx it needs the module flag `HVX_VM_CPU_CACHE` and the
ioctl `HVX_GET_CAPS`, which the main module has since 2026-11-08. The details are in the section
"The CPU's caches" of `hydo/onboard/MANIFEST.md` and in `docs/HISTORY.md` Milestones 203 and 204.

**An image service's system folders mounted once (M317, tentative number; fingerprint epoch
5).** An image service's launcher and each of its `hydo-oci` helpers bound `/proc`, `/sys`,
`/dev`, `/tmp` and `/data` into the service's root on every start, outside the lock of its
`mounts:`. A readiness check that started with the service could bind `/dev` a second time over
the service's `/dev/shm` tmpfs, as in the user's recovery boot (open item 162). From the
fingerprint epoch 5 the launcher and the helpers bind the shared tree, the system folders and the
`mounts:` in one block per boot under that lock, and `/proc/mounts` decides each
(`hydo_image::defaults`, `oci_mounts_once`). An image built before keeps its launcher and its
values. On hvx a project of seven PostgreSQL image services showed the race before the fix and
not after it. Every image built at epoch 5 has new bytes, and the values wait for the pass before
0.5.0 (open item 105). The details are in `docs/HISTORY.md` Milestone 317.

**Each image service's own `/tmp` (M331, tentative number; fingerprint epoch 5).** An image
service of an image built at epoch 5 has a `/tmp` of its own, as a container has. It is the
guest's folder `/tmp/oci/<service>` (`hydo_image::defaults`, `oci_own_tmp`). The guest's
`/tmp/hydo` is bound at its `/tmp/hydo` (the run files), and the guest's `/tmp` at `/.hydo/tmp`. Before, every
image service bound the guest's own `/tmp`, so services of one image met each other's lock files
there, with `root.share_images` and without it (TiKV's address lock, open item 147). `hydo
compose` writes `root.share_images: true` again for services of one image. On the Mac, with three
services of one Dragonfly image, the guest's root took 126 MiB of guest RAM with it and 362 MiB
without. The reference is MANIFEST.md "Services from a Docker/OCI image"; the details are in
`docs/HISTORY.md` Milestone 331.

**Hard links, the root's room, `/sys` and the pause of threads (M338, tentative number;
fingerprint epoch 5).** Four fixes, each its own commit and each keyed on the image's epoch in
`hydo_image::defaults`:
- An arm64 root keeps an image's hard links as links (`cpio_hard_links`). The busybox image's
  initramfs fell from 259 MB to 6.4 MB, and its root from 446 MiB of guest RAM to 14 MiB.
- `hydo build` and `--check` count the whole root against the Mac's guest RAM: the trees, hydo's
  own files, and the compressed root. The kernel holds the compressed root while it unpacks it
  into a tmpfs of half the RAM left (`oci::initramfs_room`). PostgreSQL 16.4 in 1,024 MiB now warns and names
  1,280 MiB; the build also measures the staged root.
- An image service binds `/sys` recursively, so it finds the cgroup2 files (`oci_sys_rbind`).
- A timed pause of threads takes the workload's largest session and leaves out a thread that
  ended before its move (`pause_largest_session`), as a reaction's freeze does.

The details are in `docs/HISTORY.md` Milestone 338.

**Reboots and added disks (M263, tentative number).** Two format-1 additions for devices
(`docs/design/devices.md`; MANIFEST.md "Reboots" and "Added disks"):
- `guest.reboot: true`: a guest program asks for a reboot with the console line `HYDO-REBOOT`.
  hydo shuts the guest down cleanly with SIGTERM, SIGKILL 2 s later, `sync`, and a disk flush.
  The engine's new command `REBOOT` then starts a new boot from S0 with the disks' bytes. The next
  conversation (`reboot <n>`) carries the clock and `$HYDO_ACKED` and `$HYDO_OUTCOMES`, starts
  every service and goes on with the next workload step; each step is its own call. A reboot in a
  recovery boot gives a new recovery boot. Built on hvx (no module change), the Mac, and KVM.
- `guest.disks`: up to 4 disks beside the main one (`/dev/vdb` and on), each with a write cache of
  its own (`cache: volatile | none`); a power cut drops every volatile cache. The Mac and KVM
  engines; the hvx engine refuses them before any VM (open item 128).

Without the keys nothing changes: the pinned reproducers gave their values on hvx. The SWUpdate
example's `hydo-devices.yaml` puts the slots on an eMMC and the environment on SPI NOR flash. With
a real reboot and those disks, M259's SWUpdate candidate holds: `disk=cut | run C=4`
boots v1 on the Mac engine and on KVM, and with the loop model on hvx. RAUC held.

**Kubernetes in the guest (M246, an experiment on hvx).** k3s v1.37.2+k3s1 runs as one hydo
service on hvx, with no change to hydo, the module, or the guest kernel. The image carries the 57
kernel modules that k3s needs, from the same nixpkgs build as hvx's `bzImage`. The node is Ready
about 8 s of guest time after k3s starts, and a StatefulSet of 3 pods is ready about 22 s later.
Two fresh boots of a schedule give one fingerprint. In `hydo/onboard/examples/k3s-lease` the
pods elect a leader on a Lease. A forward clock step gives two leaders at once, and a leader that
crashes in a loop hands over. The explorer found that a step back of more than an hour leaves no
leader, because the clock goes before the cluster's certificates.

**The guest kernel for containers (M256).** `guest.kernel: containers` (a format-1 addition)
gives an image a guest kernel with what containers and Kubernetes need, all built in: the Mac
engine's `Image-explore-containers` and the KVM engine's `bzImage-kvm-containers` and
`bzImage-kvm-smp-containers`. The image's record names the variant (`kernel_variant`), and an
image without the key keeps its bytes, so nothing recorded moves and the epoch stays 3. On hvx
the key changes nothing: its kernel has the options, the network ones as modules. On the Mac
and KVM engines runc runs a container with memory and pids limits, and NAT, conntrack, and ipsets
work. kine loops without VM exits, which an exit clock cannot interrupt, so k3s does not start
on the Mac. On KVM with `guest.branch_tick` and 2 vCPUs it does since M274: the node is Ready, the
pods elect a leader, and a schedule repeats its fingerprint (open items 13 and 119). The example is
`hydo/onboard/examples/k3s-lease/containers`; `docs/design/k3s-in-guest.md` (open item 119).

**Image builds that read each byte once (M450, tentative number).** `hydo build` makes the same
bytes as before. Without volumes it assembles the disk in one pass. That pass reads each file system
once and writes no chunk of zeros. It hashes the file systems and the disk (with a client partition,
the part before it) from the bytes it copies. The build keeps the trees' sizes that the disk's check
counts from the layers in `<build folder>/tree-bytes/`. So `hydo build --check` and the build after
it count them once. `HYDO_BUILD_TIMES=1` prints each step's seconds. The Chatwoot example's image
has a root of 3,328 MiB. With this change it kept its bytes, and two builds took 196 and 173
seconds; two builds of `main` in the same folder took 558 and 254 seconds. Unpacking the layers (69
seconds) and `mke2fs` (56 seconds) are now most of the time. The details are in `docs/HISTORY.md`
Milestone 450 (open item 251).

**Kept layers and file systems made in the disk (M453, tentative number).** An x86_64 build of the
Linux release keeps the unpacked layers in its folder, in `layers/<the layer's uncompressed digest>/`.
Each file there is a second name of a file in the root tree, and the next build links them. `HYDO_LAYER_CACHE=0` turns that off.
`root.fix_pyc` and `tls:` write new files, so no step rewrites a kept file. On the Linux release and
without volumes, `mke2fs` and `debugfs` make the root and data file systems in their partitions of
the disk file (`-E offset=`, `<disk>?offset=`). The disk is then read once for its hashes, and the
`*-ext4.img` and `*-data.img` files are gone. The images keep their bytes. The Chatwoot example's builds with kept layers took 164.7 s and 173.7 s. Three builds of the branch before took 257.6 s to 311.0 s. Unpacking went from 64 to 109 s to 8 s. On the Mac,
the voting example's build took 102 s, 90 s of it the initramfs's deflate at level 9 on one thread
(open item 254). The details are in `docs/HISTORY.md` Milestone 453.

**Builds without waits for the disk (M456, tentative number).** On Linux x86_64, `mke2fs` and
`debugfs` run under a seccomp filter that answers `fsync` and the other calls that wait for the
disk at once; they change no byte. The layers of an image are decompressed and checked in up to
four threads, for the build and for `hydo build --check`'s count, and applied in order. On an
x86_64 CPU without the SHA instructions the long hashes use `ring`'s SHA-256 and `sha2-asm`'s
compression. The last build's root tree is renamed aside and removed in a thread. Four builds of
the Chatwoot example's image took 108.0 s, 38.8 s, 106.2 s and 127.4 s. Four builds of the base
branch took 128.0 s to 160.8 s. All eight gave the disk `3ce7fb36…`. `hydo-build --check` without
`--build-dir` no longer writes `build/tree-bytes/` into the current folder. The details are in
`docs/HISTORY.md` Milestone 456 (open item 257).

**The Mac's arm64 build in parallel (M473, tentative number).** `HYDO_BUILD_TIMES=1` prints each
step of an arm64 build. The root's archive goes to zlib in pieces while it is made. For a root in
memory, a thread makes the disk (the helper VM's data file system, the volumes, the hash) while
the initramfs is compressed. The trees of image services that share no tree are unpacked on up to
four threads. The images keep their bytes: two builds of the voting example took 193 s instead of
233 s. zlib's level 9 on one thread still takes 86 s of each. From the fingerprint epoch 9
(`hydo_image::EpochDefaults::cpio_parallel_gzip`) the initramfs is one gzip member made from
pieces of 1 MiB at level 6 on every thread, 0.5% larger. The arm64 guest kernels read only gzip.
A test build at the epoch 9 built the voting example twice in 30 s and repeated its runs. The
epoch is 9 since M497 (tentative number), so every arm64 image built since has the parallel gzip. The details are in `docs/HISTORY.md` Milestone 473.

**The Mac's empty file systems without a helper VM (M475, tentative number).** `hydo build` on the
Mac writes the empty data file system and each volume itself (`hydo_build::emptyfs`), with the
bytes that the release's `mke2fs` 1.47.0 gives in the helper VM. It does so for 35 MiB to 6,144
MiB, the sizes that the ignored test `mac_datafs::` compared: 312 sizes gave the same bytes. Other
sizes and a root on the disk still use a helper VM. The arm64 disk is assembled without writing
chunks of zeros. All 21 recorded Mac images keep their bytes. The voting build's disk thread takes
about 1 s instead of 6 s to 12 s. At a test epoch 9, two builds of three images took 31 s instead
of 40 s to 47 s. The details are in `docs/HISTORY.md` Milestone 475.

**The guest kernels with SYN cookies, for the fingerprint epoch 10 (M510, tentative number).** A
listener with a backlog of 0, such as each RabbitMQ stream replica, gets its connections only
through SYN cookies, and the KVM and Mac guest kernels had none. So a stream never got its
replicas on those engines. Seven new kernels add `CONFIG_SYN_COOKIES=y` to the kernels of the
epoch 7: `bzImage-kvm-io-sc`, `bzImage-kvm-smp-io-sc`, `bzImage-kvm-containers-io-sc`,
`bzImage-kvm-smp-containers-io-sc`, `Image-explore-io-sc`, `Image-explore-netns-io-sc` and
`Image-explore-containers-io-sc`. Each was built twice to the same bytes, and docs/BUILD-PINS.md
"The guest kernels with SYN cookies" has the pins. `hydo_image::EpochDefaults::syn_cookies`
chooses them for an image of the epoch 10 or later, and M522 raised `hydo_image::EPOCH` to 10.
The 0.14.0 release does not ship them; 0.15.0 ships them, with their symbol files. hvx's kernel has the option
already. On KVM and on the Mac, an image of the epoch
10 gave a stream its three replicas on three RabbitMQ nodes. The RabbitMQ example's provisioning
passed too. At the epoch 9 both failed with `Possible SYN flooding` in the guest's log.
The milestone also listed the options of a Docker host that the KVM and Mac kernels lack. It
added none of the others, because no real system has needed them yet. The details are in
`docs/HISTORY.md` Milestone 510.

**A container's kernel settings and host name variable (M512, tentative number).** Docker writes
`net.ipv4.ip_unprivileged_port_start=0` and `net.ipv4.ping_group_range=0 2147483647` into every
container's network namespace and gives every container `HOSTNAME`. `guest.container_sysctls`
makes the host controller write the two settings in each service's network namespace before the
services start, and `guest.hostname_env` gives an image service `HOSTNAME` (its launcher). Both
are defaults of the fingerprint epoch 10 (`hydo_image::defaults`, `container_sysctls` and
`oci_hostname_env`), and `EPOCH` stays 9, so no recorded value moves. A service's `sysctls:` (a
format-1 addition) writes its own settings: `net.` ones in its namespace, the others in the
guest's. `hydo compose` carries Compose's `sysctls:` and `shm_size:` over, and writes
`guest.container_sysctls: true` for a service whose user is not root and whose port is below
1024. `hydo build` warns about such a service without the key. On KVM, LinkAce 2.6.5's run without faults stopped with `listen tcp :80: bind: permission denied` and passed with `guest.container_sysctls: true`. The compose-voting and Ghost examples passed with both keys. The reference is
MANIFEST.md "Kernel settings" and "The host name variable"; open item 297 has what is left.

**48 bits of virtual address in the Mac kernels of the fingerprint epoch 10 (M519, tentative
number).** The Mac guest kernels gave a program 39 bits, 512 GiB, of address space, the default
of `allnoconfig` with 4 KiB pages. TCMalloc, the allocator of MongoDB 8.0, places its memory at
addresses up to 2^47, so `mongo:8.0` aborted at its start with `MmapAligned() failed`. The three
Mac kernels of the epoch 10 now also have `CONFIG_ARM64_VA_BITS_48=y`
(`hydo_image::EpochDefaults::arm64_va48`), and each was built twice to the same bytes. At the
epoch 10 `mongo:8.0` passed a read and write test twice with one fingerprint on the Mac. On KVM
and hvx it passes at the epoch 9, because x86_64 guests give a program 47 bits. At the epoch 9 the
diagnosis names the cause and `mongo:7.0` as the way around. The details are in
`docs/HISTORY.md` Milestone 519.

## One service's own clock

**One service's own wall clock (M372, tentative number; a prototype on hvx).** `services[].clock:
own` (a format-1 addition, x86_64 images) starts the service under `/bin/hydo-clock`, which
`hydo build` stages from `HYDO_CLOCKBIN` (`hydo/crates/hydo-clock/build.sh`, its own lock file).
`T=<svc>@<at>:<change>` then steps that service's clock alone (`T=n2@3:5`, `1500ms`) or makes it
drift (`200ppm`); the other services, the workload and the checks keep the guest's clock.
hydo-clock traces the service's tree with ptrace and a seccomp filter. It hides the vDSO at
every `execve`, so glibc, musl and Go read the clock by system calls, which it answers with the
offset. It also moves absolute realtime waits. A read costs 40.5 µs of guest time against 4.4
µs. The example `hydo/onboard/examples/service-clocks` holds a lease by each node's clock:
`T=n2@3:5` gives two leaders at once, and `T=3:5` passes. Images without the key keep their
bytes, and the pinned reproducers kept their values. The design and the options (time namespaces
offset no wall clock; a kernel variant is the second step) are `docs/design/service-clocks.md`;
the details are in `docs/HISTORY.md` Milestone 372 (open item 190).

**One service's own clock in the explorer and on real systems (M375, tentative number).**
`hydo explore --service-clocks` draws `T=<svc>@<at>:<change>` for the services of `clock: own`
from a stream of its own. It draws steps of 250 ms to 5 minutes and drifts of 200 and 50,000
ppm, either way, and a quarter of them put two services apart. The shrinker removes and halves
them.
Without the option the explorer draws what it drew before; its corpus goldens did not change.
`hydo rules scan --kind clock` proposes `own-ahead` and `own-behind` for a place that a service of
`clock: own` runs. The TiKV, Typesense, and Prometheus examples have a `skew/` folder whose
manifest gives the nodes `clock: own`, so the recorded images stay. They ran on hvx:
- TiKV: when the leader of PD runs 5 minutes ahead and is then killed, every writer of a crashed
  transaction's keys waits. The new leader goes on from the saved timestamp window. That is
  finding 1, known as pingcap/tidb#44822. A store 5 minutes behind or ahead held.
- Typesense: one node's clock 30 s or more behind makes it run a delete by a filter's later
  batches after later writes. So it lacks an acknowledged document for good (finding 4, new, a
  clock effect). Finding 3 needs both followers' clocks behind.
- Prometheus: a sender more than 10 minutes ahead of the server loses every sample
  (`maxAheadTime`), by design; an exploration of 20 seeds with the option found nothing.

The details are in `docs/HISTORY.md` Milestone 375 (open item 190).

**One service's own clock on KVM (M379, tentative number).** The KVM engine runs `clock: own` for
an image of `guest.kernel: containers`, whose kernels have seccomp filters, and refuses any other
image with the key before any VM. No KVM kernel has `process_vm_readv`, so `hydo build` stages for
such an image the build of hydo-clock with the cargo feature `words` (`hydo-clock-words`,
`5ac4dcdc…`, from `HYDO_CLOCKBIN_WORDS`). It falls back to `PTRACE_PEEKDATA` and `PTRACE_POKEDATA`
when the calls answer `ENOSYS`. The default build keeps Milestone 372's bytes (`de24fd93…`), so
every other image keeps its bytes. On hvx the example's nine schedules gave Milestone 372's
fingerprints, and Typesense's finding 4 Milestone 375's. On GitHub's KVM runners, four Intel and
two AMD hosts, the example's `hydo-kvm.yaml` gave hvx's verdicts with one fingerprint per vendor:
`T=n2@3:5` gives two leaders, `T=3:5` does not. Prometheus's `skew/` with the kernels for
containers gave its by-design loss at 15 minutes ahead. A read costs 21.2 µs of guest time on KVM.
The Mac engine needs an arm64 port (the design page). The details are in `docs/HISTORY.md`
Milestone 379 (open item 190).

**Two nodes' clocks milliseconds apart on Weaviate (M403's follow-up).** The Weaviate example's
`skew/hydo.yaml` gives the three nodes `clock: own`. A client deletes an object through w2 and
inserts it again 9 ms later through w1, while the link between w1 and w3 is cut. With w2's clock
20 ms ahead of w1's, asynchronous replication later removes the acknowledged re-insert on every
replica; with 10 ms it stays. The details are in the example's RESULTS.md, finding 3.

**The nodes' own clocks on ScyllaDB (M417, tentative number).** The ScyllaDB example's
`skew/hydo.yaml` gives the three nodes `clock: own`. Its client gives every plain write its own
timestamp, so the clocks change only the lightweight transactions' ballots and the tombstones'
times.
With n2's clock 20 ms or 1.5 s behind, or n2 and n3 100 ms apart, every check held. The section
about the nodes' own clocks of the example's RESULTS.md has the details.

## Guest control and the product

**Guest control.** Every image is an agent image. The guest agent `hydo-agent` (0.3.0) is PID 1
and runs only primitives. The host controller (`hydo/crates/hydo-control`) drives services,
workload, faults and checks under lock-step control of the engine. Every run leaves a control
transcript. Details: `docs/design/guest-control.md`, Milestones 116–145. Since M222 a message
that does not fit in the Mac or KVM engine's 4,096-byte receive queue waits until it fits. A run
holds at most 65,536 messages (`hydo_engine_proto::MAX_SENDS`).

**The product.** The Rust workspace is in `hydo/crates/`. `docs/ARCHITECTURE.md` lists the
crates. The project format (`hydo/schema/project-v1.json`), the results format
(`results-v1.json`), the agent protocol (`agent-v1.json`) and the image records
(`image-v1.json`) are versioned; additions only, checked by `hydo-schema-compat` against
`hydo/schema/released/`. `hydo-config` owns every environment variable
(`hydo/crates/hydo-config/INVENTORY.md`).

**The run's faults for the checks.** With `guest.faults_file: true` (M415, tentative number)
every command gets `$HYDO_FAULTS`. The file has one line for each fault that the host controller
made so far in the run and for each end of one. A line has the kind, the target, the step, and
the guest's wall clock and uptime just before and just after the fault. A power cut carries the lines into the
recovery boot, and the host prints each line as `HYDO-FAULT <line>` for host-side checks
(`hydo_history::faults`). The key is off by default, and an image without it runs as before. The
Prometheus example's rules read the file instead of the build parameter `powerloss`. Open item
216 lists what the file leaves out.

**Files of the run's folder after a power cut (M528, tentative number).** The recovery boot after a
power cut starts from the snapshot before provisioning, so `/tmp/hydo` is empty there. With
`guest.files_after_cut` a power cut carries every file and folder of `/tmp/hydo` that the test
writes out by name: a sign-in or a token that a `first_` command keeps for the checks. `hydo build`
finds the names in the commands, checks and helpers of `hydo/workload/` and `hydo/checks/` and in
the manifest's own commands (`hydo_manifest::carry`), and writes them into the image
(`/etc/hydo/carry`). At the cut the host controller reads the files and reports them on the line
`hydo-explore-files:`. The recovery boot writes them back before its services start. At most 64 KiB
of UTF-8 text is carried. The key is on by default from the fingerprint epoch 10
(`hydo_image::EpochDefaults::files_after_cut`); an image built before carries nothing unless its
manifest sets the key. `hydo build --check` names what a cut carries. It warns when an image
carries none of the files that its test names. It also warns of a file elsewhere in `/tmp` that
the workload keeps for a check. The reference is the section "Files after a power cut" of
MANIFEST.md.

**Finding and explaining failures.** The explorer is `hydo-explore`; the bug benchmark is
`hydo/bench/` with `hydo-bench`. `hydo diff` and `hydo explain` compare runs
(`docs/design/explain.md`). `hydo inspect` and the diagnosis in `result.json` show why a run
failed (`docs/design/inspect.md`).

**Why a failing run differs from a passing one (M412, tentative number; hvx and KVM).** `hydo
explain --why` aligns the events of a failing run and a passing run as `hydo inspect events` lists
them. It names where the schedules' difference first acts. It names the first thing the system did
differently, with hydo's own commands, faults, and notes left out, and again with numbers left
out. Each service's log gets the place where it first differs in words, and the lines that only
one run's log has. Every thread's stack at the stop of the system's difference is read in both
runs, and a run with a value history also gets the first values that differ. The passing run is
given with `--with`, or hydo runs the schedule without each fault and takes the closest passing
run. Each run without kept logs is replayed once to its end, and each run once more to the stop.
`diff.json` keeps the result as `why`, and `why.txt` is the view. The design is the section "Why:
the first difference of the system" of `docs/design/explain.md`, and the how-to is `hydo guide
inspect` section 6 (open item 212). Since M421 a log shows up to six lines that only one run has,
or N lines with `--lines N`. When a log has more, the first half come first. The rest are the
lines that name what the other run's own lines name, for example a node.

**Exit statuses (M506, tentative number).** `hydo run`, and `hydo repro` with a schedule, exit
with the status of the run's final verdict: 0 OK, 1 VIOLATION, 2 ERROR. A stop before a verdict
is 2, and a refusal for memory stays 5. Before, a finished run exited 0 whatever its verdict.
`--exit-zero` and `HYDO_RUN_EXIT_ZERO=1` keep that status for a finished run. A stop of `hydo
repro` and of `hydo explore`, also an explorer that stopped after it had run schedules, is 2, not
1. Status 1 of these three commands means only a broken property, or for `hydo repro` of
recorded runs, a run that did not come out as recorded. `hydo explore` still exits 0 when it ran,
and `hydo ci run` keeps its statuses 0, 1, and 2. The reference is the section "Exit statuses" of `hydo guide
workflow`.

**One status contract for every command (M520, tentative number).** Every command exits 0 when
it did what was asked and found nothing wrong, 1 when its check failed, and 2 when hydo could not
do what was asked. Only the commands that check something exit 1: `run`, `repro`, `explore
--fail-on`, `ci run`, `ci merge`, `ci compare`, `check-history`, `fuzz`, `compare-versions`,
`perf compare`, `doctor`, `setup --check` and `--verify`, and `migrate --check`. Every other
command turns its status 1 into 2 (`main.rs`, `of_command`). The default status of a stop
(`ctx::STOP`, `hydo_explore::DIE_CODE`, `hydo_history::cli::STOP_STATUS`) is 2. Since M532 the
libraries behind `hydo compose`, `hydo k8s` and `hydo fake` return 2 for a stop themselves
(`hydo_compose::STOP_STATUS`), and the stand-alone `hydo-compose` does too. `hydo explore
--configs` exits 2 when a combination was not explored, and `hydo onboard --auto` exits 2 when a
step stopped. `HYDO_STOP_STATUS=1` gives every stop the status 1 of hydo 0.14. `hydo explore
--fail-on new[,reappeared,present]` exits 1 when the exploration found a problem that the project
does not know: `hydo/known-findings.yaml` does not accept it. The findings store never recorded
it for the project on any branch either (`findings::fail_on`). It decides before `--record-findings` records
the exploration, and `hydo explore --configs` takes it for each combination. Since M531
(tentative number) a finding seen only with a failing disk fails it only with
`--fail-on-failing-disk`; the last line counts it (`not failed on: 3 new only with a failing
disk`).

## Faults

**Faults on several services (M195).** A manifest's `groups:` names a set of services, with an
optional `primary:` command that prints the current primary. `K=`, `P=` and `X=` take a list
(`K=n1,n2@5+2`) or a selector over a group (`K=nodes.majority@5+2`, `K=nodes.primary@5+1`), and
`N=` takes a partition (`N=n1/n2,n3@...`) or a group's shape (`halves`, `isolate`, `ring`,
`bridge`, `primary`). The control transcript records each resolution. `hydo explore
--cluster-faults` draws them from their own stream. The reference is the section `Groups of
services and partitions` of `hydo/onboard/MANIFEST.md`.

**A restart while a service it needs is unavailable (M513 and M518, tentative numbers).** A
restart before a step (`K=`, and `G=` or `L=` with `+<down>`) starts the service's process at its
step, as before. Its readiness check waits while a service that it needs is inside a fault window
of the schedule. The services it needs are its `depends_on:` and theirs, or without the key the
services before it in the start order. The windows are:

- a pause by `P=<svc>@<at>+<n>` (M513);
- a service that is down: killed and not started again yet (M518). `K=`, `G=` and `L=` keep it
  down until their restart, and `X=` and a reaction's kill until the heal's restart pass. A
  service that the same `K=` restarts later in its list counts too;
- a path cut off by an `N=` or `O=` fault with `loss` or `corrupt` (M518);
- a timed pause or a timed link cut, which the check waits for in place (M518).

A service with a `setup:` command starts whole when the windows end. A check that fails after the
windows end is a failed restart. Before, the check ran at once, and a server whose readiness needs
its database ended in a false `ERROR <svc> restart failed`. A schedule without such a restart
sends the same commands as before, and no recorded run has one, so nothing recorded moved. The
reference is the section "A restart while a service it needs is unavailable" of
`hydo/onboard/MANIFEST.md`; details: `docs/HISTORY.md` Milestones 513 and 518.

Milestone 526 (tentative number) closed the edges of that rule:

- A check that fails while a fault window could explain the failure is not judged until the
  window ends, and then runs again on the same process. Such windows are those of the services it
  needs, and in a manifest without `depends_on:` those of every other service. A network fault that
  drops packets on its own `port:` counts too, because its readiness check asks through that port.
- In a manifest without `depends_on:`, a restart waits only for the services before it that its
  commands and environment name (a host name, an `addr:`, `127.0.0.1:<port>`). A service that names
  none waits for every service before it. The Compose import reads `links:` as such names.
- A restart that waited for a service that stayed down after the heal (`restart_may_fail`), or that
  a power cut ended, is noted as not judged (`HYDO-RESTART-UNJUDGED`). The run's warnings say so.

Milestone 529 (tentative number) covers the faults that slow a path and the restarts of a
policy:

- A delay fault (`N=` or `O=` with `delay`) can slow a path that a restarting service needs. Its
  readiness check then gets more time once it ends at its limit: 500 round trips of the largest
  delay, at most 600 s more. A check that still fails is `ERROR <svc> restart failed (while the network
  between <svc> and <dep> was delayed by <ms> ms)`.
- A pause, or a fault that drops packets to a service it may need or on its own port, could
  explain a failed check. A check that runs under such a window gets 10 s at first. If it does not pass, it is judged
  when the window ends, instead of after its whole `ready_timeout`.
- A restart by a service's own `restart:` policy is held as a restart of the schedule: its
  readiness check waits while a service it needs is in a fault window.

**Upgrades (M238, tentative number).** A service may list the versions it can run
(`services[].version` and `services[].versions`, a format-1 addition). The guest token
`U=<target>@<at>[/<gap>][+<back>]:<version>` switches it during a run. hydo stops the service with
a SIGTERM and a SIGKILL 10 s of guest time later, and starts the new version on the same data. A list or a group selector is a
rolling upgrade, and `+<back>` rolls back. A member that does not start on its new version ends
the run with `VIOLATION [upgrade.started]`, and a power cut carries the versions to the recovery
boot. `result.json` lists the switches as `upgrades` (a results addition), and `hydo explore
--upgrades` draws them (class `upgrade`). The example `hydo/onboard/examples/etcd-upgrade`
reaches etcd issue 19557 on hvx with `U=etcd1@5:3.6.0`, and etcd's documented path through
3.5.26 passes. Design: `docs/design/upgrades.md`; guide: `hydo guide faults`, "Upgrades and
rollbacks"; details: `docs/HISTORY.md` Milestone 238.

**Upgrades of image services, also while a walk's pages are open (M392, tentative number).** A
service with `image:` gives each of its `versions:` an image of its own (a format-1 addition).
hydo-build unpacks it into `/oci/<service>@<version>` with its own launcher. `U=` starts it on
the service's data, mounts, settings and `/tmp`, and `hydo-oci` runs in the root that runs. `hydo
compose --upgrade-to <service>=<image>:<tag>` pins the second image in the lock file and
`fetch-images.sh`. `U=<target>@<at>~<off>:<version>` makes the switch `off` ms into its step
while the step runs. So a walk's pages of the old version stay open and talk to the new one.
For a manifest with `browser:`, `hydo explore --upgrades` draws half of its upgrades so. An image
without versions of an image service keeps its bytes, and a `U=` without `~` its commands.
`hydo build` stops at an x86_64 disk past 4,096 MiB. The example is
`hydo/onboard/examples/vikunja/upgrade` (Vikunja 2.7.1 to 2.8.0 on hvx). The upgrade 8 s and 12 s
into a step, with the page of 2.7.1 open, held, each schedule twice with one fingerprint. A switch
1.5 s into the step met a page opened while the server was down. Its unhandled promise rejection
(`Error while refreshing user info`) comes with a plain kill too, a small candidate of the
downtime. The references are the section "Versions of a service and upgrades" of MANIFEST.md,
`hydo guide faults` and `hydo guide web-apps`. The details are in `docs/HISTORY.md` Milestone 392
(open items 109 and 199).

**Several nodes' storage faults and the strict power loss (M245).** `G=` takes a list or a
group's selector (`G=n1,n3@...`, `G=nodes.majority@...`), and `hydo explore --storage-faults
--corrupt-several` draws them. `L=<svc>@<at>+<down>:strict` turns the guest's periodic writeback
off from the run's start and sets the node's bridge port down while it is down
(docs/design/storage-faults.md). On hvx the NATS example's `blocks/` reaches Jepsen's 3.2. Its
stream has three 8 MB blocks per node. Flipped bits in the first block of two nodes leave the
replicas different for good, and with the intact node killed 2,456 acknowledged messages are
lost. The details are in the section "Several nodes' corrupted blocks" of its RESULTS.md.

**Faults of the disk's blocks (M313, tentative number; the Mac and KVM engines).** Four host
tokens make faults that a real disk makes, on the data disk, decided from `dseed=` and from the
requests counted from the workload's start:
- `torn=<p>[:any]` (with `disk=cut`) keeps a prefix or a subset of the sectors of unflushed
  writes at a power cut;
- `mis=<k>[:<sectors>]` sends the k-th write to another place;
- `lse=<sector>+<count>[:rot]` makes reads of sectors fail or return damaged bytes;
- `hang=<k>[+<ms>]` leaves the k-th request without an answer, or fails it after `<ms>`.

`G=<svc>@<at>:bad|rot` puts bad sectors under a range of a file of a service's storage. The
controller maps the file's ext4 extents through the agent's `read` and sends the engine's new
command `DISK lse=...`; no agent or image changed. A workload that times out in a run with
`hang=<k>` ends it with `VIOLATION [disk.hang]`, and a guest that waits 120 s on such a request
ends it with an ERROR. The faults' state joins a fingerprint only when a token armed it, so the
release's Redis example gave its 7 recorded values. `hydo explore --block-faults` draws them
(class `damaged-disk`); hvx refuses them before any VM. The example
`hydo/onboard/examples/disk-faults` (RESULTS.md) shows each fault breaking a careless record
store and a careful one passing. The design is `docs/design/block-faults.md`, the how-to `hydo
guide faults`, "Faults of the disk's blocks" (open item 160).

**Several vCPUs and flaky tests (M205).** With several vCPUs the hvx engine
reads the host-call port's records at every return of a run call and ends a call every 8,192
exits. Before, such a run never ended, because the in-kernel scheduler does not end a call at a
record. `hydo run`, `repro` and `explain` take `--vcpus N` and `--turn-margin N`, and
`result.json` records them. An exploration's "by hand" lines carry them. `hydo explore --vcpus N
--sweep turns` searches the turn lengths `q=` of one schedule for verdict boundaries
(`exploration.json` `turn_sweep`, a results addition). The format-1 addition `workload.kind:
test` makes a test program first class: one step, no fault kinds unless `faults:` lists them,
and the class `test-failed`. The guide topic is `hydo guide flaky-tests`; the example is
`hydo/onboard/examples/nats-flaky-8363`. Proof runs: `docs/HISTORY.md` Milestone 205. Since M206 an
entry of `hydo/onboard/recorded.json` can name `vcpus` (and `turn_margin`), and the example's
turn-length pair on 2 vCPUs is recorded there.
Since M211 the example `hydo/onboard/examples/etcd-flaky-22796` has a test that fails only
when its whole process gets no CPU for about 40 ms. hydo's timing tokens alone never reach it.
It fails on hvx under a CPU limit in the guest (the manifest's `limit` and `busy`), and so does
the test outside hydo.

**Flaky tests of real projects (M461, tentative number).** `hydo explore` of a test program
(`workload.kind: test`, no `faults:`) on one vCPU draws `--preempt --timing` when the command
names no option that varies the timing, and prints a line that says so. Before, every seed drew
the same schedule. On DataFusion's flaky doctest (`hydo/onboard/examples/datafusion-flaky-20027`)
`hydo explore --seeds 1-30` failed in 5 schedules, the first after 8 s. `hydo guide flaky-tests`
starts with that setting and has a section for a Rust test program. On hvx a phase that runs out
of host time with turns `q=` shorter than the default ends with `ERROR host time <phase>`, which
names the turn. The explorer counts such a run as not run (`hydo_engine::is_host_time`). The
option `--run-limit SECS` on `hydo run`, `hydo repro` and `hydo explore` sets the limit (default
900 s). Each explorer worker prints a run that takes longer than 60 s. A build with
`hydo build --set` and without `--out` whose values differ from the manifest's goes into
`params-<name>-<value>` of the output folder, and `hydo run --set` and `hydo explore --set` take
it. Proof: `docs/HISTORY.md` Milestone
461; open item 262 keeps the rest.

**Refused schedules and the preemption record (M208).** An engine refuses a host part it
cannot arm before any VM: `hydo_engine::refusal`. For hvx this is the module's rule in
`hydo_hvx::sched::refusal`: no tick-jitter delay of a tick period or more, so not `tjmax=500000`
with `pp=65536`. For the Mac and KVM engines it is the hvx-only host tokens. `hydo run` stops with
the reason. The explorer records such a run with the class `refused` and counts it in the
results addition `Summary.refused`, never as a failure. On hvx, `--timing --preempt` keeps the
drawn jitter below half of `pp=`'s period, so it draws no refused combination. With
`HYDO_PREEMPT_RECORD=1`, the KVM and Mac engines write `<tag>.preempt.jsonl` for a `pct=` run. It
has one record per forced preemption point: its exit, what it did, and the guest's PC, mode,
page table, thread pointer, and stack pointer there. The engines only read registers, so no
fingerprint moves. `hydo inspect events` shows the points (kind `preempt`, `Timeline.preempt`),
and `hydo diff` names the first point where two runs' records differ (`Diff.first_preempt`). hvx
has no such record yet (open item 77). Proof: `docs/HISTORY.md` Milestone 208.

**Pauses of the workload (M216).** The timed pause may name `workload`, the workload's own
process tree. For example, `P=workload@0~4:45` stops every process of the test program for 45 ms,
4 ms of guest time after step 0 starts. A container's CPU limit does the same. The guest's clock
measures both times, so such a pause means the same on every engine. `hydo explore
--pause-workload` draws them from their own stream. The guide topic is `hydo guide faults`,
section "Pause the workload"; the example is `hydo/onboard/examples/etcd-flaky-22796`. Details:
`docs/HISTORY.md` Milestone 216.

**Pauses of threads (M226).** `P=workload/<thread>[#<k>]@<at>~<off>:<dur>` stops only the
workload's threads of that name (`/proc/<pid>/task/<tid>/comm`), or the k-th of them, and the
other threads run on. The guest kernel's cgroup v2 freezer stops them; the agent and the images
are unchanged. Since M234 it runs on every engine for an image built at the fingerprint epoch 3
or later. On the Mac and KVM engines an older image boots kernels without cgroups, and the pause
is refused before any VM with a message to rebuild the image. `hydo explore --pause-thread
<name>` draws it, with `--pause-min` and `--pause-lengths`. On hvx `P=workload/tests::wal_reco@0~4433:500` fails Qdrant's flaky test on
every run. The guide's section is "Pause threads of the workload" in `hydo guide faults`, and
the details are in `docs/HISTORY.md` Milestone 226.

**A kill at the moment of a console event (M305, tentative number).** The reaction action
`kill-now-<svc>` (`A=<event>[@<step>][+<ms>]:kill-now-<svc>`) kills a service before any of its
threads runs on after the event's record. `kill-<svc>` acts when the host has seen the record and
the agent has run. Before the step, the host starts a relay through the agent. It is a busybox shell at
`SCHED_FIFO` 99 that reads a FIFO bind-mounted over `/dev/console` and the console device. The
record's write wakes it in the writer's own system call. With one vCPU nothing else runs until
it has slept the delay and sent SIGKILL to the service's processes, with builtins only. A
forwarder at normal priority writes every line to the console. No engine, agent, kernel, or image
changed, so the code is the same on hvx, the Mac, and KVM. `hydo explore --reactive fault
--kill-now` draws it, with delays of 0 to 50 ms. On the Mac engine
`A=meili.swap_acked@20+14:kill-now-meilisearch` runs Meilisearch's index swap twice on every run
(finding 1), and so does `+13`. `kill-meilisearch` at the same delays passes. On hvx
`A=meili.swap_acked@30+<ms>:kill-now-meilisearch` runs the swap twice at 34 to 40 ms, and
`kill-meilisearch` at 30 to 40 ms passes.
Old schedules gave their fingerprints and control transcripts on both engines. Since M309 half
of `--kill-now`'s fault reactions, drawn from a stream of their own, kill any service, and the
schedule's `K=` or `P=` on that service is left out. On Meilisearch, which has one service, 101 of
360 schedules carried such a kill. The exploration found finding 1 blind at seed 101 and shrank
it to `A=meili.edit_acked:kill-now-meilisearch` with no other fault. The reference is MANIFEST.md
"Reactions"; the details are in `docs/HISTORY.md` Milestones 305 and 309 (open item 154).

**Aimed reactions, refused options, and one list of several explorations (M345, tentative
number).** Three host-side changes; nothing recorded moved:
- `hydo explore --reactive-at <event>[#<k>][@<step>][,...]` tries a grid instead of drawing.
  The grid is each event, each delay of `--react-delays` (default `0..50` ms), and each action
  of `--react-actions`, one schedule per seed in that order. The default actions are
  `kill-now`, `kill` and `cut`, where the manifest and the engine keep them. A seed of the
  first round is the plain workload with that one reaction, and later rounds add the seed's
  composition. Without `--seeds` it runs the grid once. `A=<event>#<k>` acts at the k-th record
  of the event. On the Meilisearch example on the Mac engine, at epoch 5, `--reactive-at
  meili.swap_acked@20` ran the swap twice first at schedule 29 of 153. The blind `--kill-now`
  exploration did so first at seed 101 of 360.
- `hydo explore` refuses an option whose first 64 draws the engine's own rule
  (`hydo_engine::refusal_on`) refuses. It also refuses one that has nothing to act on:
  `--storage-faults` without `storage:`, and `--block-faults` without a data disk. Each gets one
  line, and the exit status is 5.
- `hydo report A B C` and `hydo report --html A B C` list the problems of several explorations
  of one image once each, by class and signature, with every exploration and seed that showed
  it.

The references are the section "Reactions" of MANIFEST.md, `hydo guide faults` and `hydo guide workflow`; the
details are in `docs/HISTORY.md` Milestone 345 (open item 173).

**What a power cut keeps, and zero bytes at a file's end (M554, tentative number).** With
`disk=cut` the disk keeps what it had at the last FLUSH, a state that a real disk with a volatile
write cache can leave. hvx also writes a request of more than 8 KiB, or one that finds its 256
cache entries full, straight to the disk. An appended file can end in zero bytes inside its size
after a cut, at most its last 4 KiB block. Real ext4 in `data=ordered` mode does the same: a
journal commit can store the new size before the block's appended data. The example `append-sync`
shows it on hvx, on KVM, and on a real Linux 7.0 kernel over dm-log-writes. No synced record was
lost in any run or replayed point. `data.mount: "rw,data=journal"` removes the zeros, and Redis
stops at them (redis/redis#5177). Open item 316 has what stays.

## Onboarding, imports, and SDKs

**Onboarding and SDKs.** `hydo onboard` starts a repository's `hydo/` folder and installs the
skill (M229). The skill `onboard` in the Claude Code plugin `hydo` (`plugin/skills/onboard/`;
`/plugin marketplace add kakoc/hydo`, `/plugin install hydo@hydo`, then `/hydo:onboard`) holds
the process; every hydo fact is in the guide `hydo/guide/`, printed by `hydo guide <topic>`.
docs/ONBOARD.md is the user's page. `docs/ONBOARDING-PLAYBOOK.md` is the process for an onboarding
of a real project, from the choice of a target to the upstream report (M281). `hydo guide
strategies` lists the checks and faults that found bugs, each with its evidence, so that an
onboarding chooses them from what worked (M293). M330 (tentative number) added four entries
from a user's second onboarding round, which found two bugs where the first round found none.
They are production's topology, the features behind a flag, the checks of how each unknown
outcome ends, and pauses past a failure detector. The skill copies
production's shape from the deployment manifests and marks promises that no owner confirmed. It
reads the build's RAM warnings before the first run and asks for a second round before it
reports no bugs. Its version stays until the lead sets it. Since M386 (tentative number) the
playbook, the skill, and `hydo guide strategies` follow the measured yields of M380's findings
ledger. The section "The first hour of exploring" of `hydo guide workflow` gives the order to a
user without the skill:
- production's shape with its durable settings, and the default checks before the first run;
- 20 seeds of `--strategy process --cluster-faults --no-shrink`, and directed runs that judge
  each failure, with a shrink only for the one to report;
- the operator's actions in the workload, aimed reaction grids, and the sync and clock audits as
  reading aids.

Business rules are for the promises that the default checks cannot see. Each rule's wait and its
result under a clock step are reviewed before the first exploration. The strategies page ranks
its entries by yield, and each entry has a line of its counts. A section of the page says which
check noticed each bug. The assertion SDKs are in `sdk/`
(Rust is the reference), with the shared cases in `sdk/cases/`. `sdk/README.md` is for SDK
maintainers: the shared cases, and the Go module with its frozen copy in `hydo/stack` (section
"The Go module and the frozen copy in `hydo/stack`"). Every code example on the package pages is a
test in its language (M188). The examples are in `hydo/onboard/examples/`;
`hydo/onboard/MANIFEST.md` is the project format's reference.

**One command updates everything (M315, tentative number).** `hydo update [--check] [--yes]
[--version V]` takes the newest `v<x>.<y>.<z>` release of the release list and updates hydo the
way its own program's path says it was installed. A Homebrew keg gets `brew upgrade
kakoc/tap/hydo`, a cargo install `cargo install hydo --locked --version V --root <its root>` and
the new `hydo setup`. An `install.sh` tree gets only this platform's archive and `SHA256SUMS`,
checked by sha256, and the new `install.sh --prefix <tree>`, with `--no-module` on Linux unless
hvx is loaded. A version of the install cache gets the new hydo's `setup --archive` and `--get`.
A checkout's build changes nothing and gets the commands. Then the skill is updated in four
kinds of places:

- every copy that `hydo skill update` knows;
- the `skills/hydo` of each Claude Code configuration folder (`CLAUDE_CONFIG_DIR`, `~/.claude`,
  any `~/.claude*` with `plugins/` or `settings.json`);
- every copy in the registry `~/.hydo/skill-copies.txt`, which `hydo skill install`, `hydo skill
  update` and `hydo onboard` write (not for a copy in the temporary directory);
- the marketplace install `hydo@hydo` of each folder: `claude plugin marketplace update hydo`,
  then `claude plugin update hydo@hydo --scope <scope>`, with `CLAUDE_CONFIG_DIR` set. Since
  M485 the installed version is read back. Claude Code installs what its copy of the
  marketplace lists, which follows the repository's `main` branch. An install still below the
  release is a failure line with the listed version and its source, and the exit status is 1.
  `sh hydo/dist/registries.sh marketplace <version>` checks the published `main` after a
  release.

 Only the hydo
plugin's entries and the skill's version are read in those folders. The plan names each part
with its versions and the "Before you upgrade" notes. `--check` exits 0 or 3, and without
`--yes` a non-terminal gets the plan and the exit status 3. `hydo doctor` names a newer release
once a day (`HYDO_UPDATE_CHECK=0` turns it off). The reference is `hydo guide update`; the skill
2.4.0 runs `hydo update --check` in its step 0. Since M322 the release list is read once per
command, kept for 10 minutes in `~/.hydo/update-check.json` (a day for `hydo doctor`), and
asked with `GH_TOKEN`, `GITHUB_TOKEN` or `gh auth token` when one is there. The token goes to
`https://api.github.com` only. At GitHub's limit for requests without a login, `hydo update` and
`hydo skill update` say so in one line with the reset time. They exit 4 (could not check), and
the doctor stays quiet until the reset. Since M332 the skill comes from hydo's own release: `hydo
update` takes the skill of the release it installs, `hydo skill update` that of the newest
release, both from `<release URL>/v<version>/hydo-skill-<version>.tar.gz`, checked by the
release's `SHA256SUMS`. A copy or a plugin install of the old line 1.0.0 to 2.4.0 counts as older
than any hydo version (`hydo_agents::release::skill_lt`). hydo 0.4.1 reads only `skill-v`
releases, so a user of 0.4.1 runs `hydo update` twice to reach 0.5.0's skill.

**Compose services built locally (M214).** For a service with `build:`, `hydo compose` builds
the image with Docker (`docker`, else `podman`, or `--docker CLI`) for this machine's guest, with
Compose's build settings. It reads the image's settings from the saved file and pins the file's
digest in the lock file (`local_build: true`). fetch-images.sh builds a missing file with
`hydo-fetch-image build` and stops at a digest other than the pin until `HYDO_ACCEPT_REBUILD=1`.
`--no-build` leaves the builds to the script. Since M557 (tentative number) the import never
looks up the tag of such a service in a registry. Before, it asked the registry first, and a
stale login on the importing machine put a warning that named that machine's credential file
into `hydo.yaml`. A lock entry that pins a published image of the tag stays in use. Reference:
`hydo guide workflow`.

**Images in private registries (M320, tentative number).** `hydo compose`, `hydo k8s` and
`hydo-fetch-image` take the credential that `docker login` saved, found as Docker finds it in
`$DOCKER_CONFIG/config.json` (default `~/.docker/config.json`, `hydo_compose::creds`). The order
is a `credHelpers` helper for the registry, then the `credsStore` helper, then an `auths` entry
(a password or an identity token). The registry gets it in its token flow or as basic
authentication. No secret is printed or written. A 401 names the registry and where hydo
looked, and suggests `docker login <host>` or `--from-docker`. With `--from-docker`, an image
whose registry refuses or does not answer is saved from the local Docker (`docker save
--platform`) and pinned in the lock file (`from_docker: true`). fetch-images.sh saves a missing
file again with `hydo-fetch-image docker` and stops at another digest until
`HYDO_ACCEPT_REBUILD=1`. Since M482 it also compares a file that is there with the local Docker's
image under the name, and `hydo build` warns when they differ. Since M488 it builds the file of a
Compose `build:` service again when it is there, and `hydo build` warns of changed sources. A registry on the loopback is reached over plain HTTP, as Docker does.
The proof is a registry in the test process and Docker's `registry:2` with htpasswd, never a
real registry. Since M347 an image with only a linux/arm64 build is imported without
`--from-docker`, and its settings come from that build. `hydo compose` warns that it runs on
the Mac engine only, and fetch-images.sh stops on an x86_64 machine with that reason. `hydo compose
--help` names `--from-docker`. Reference: `hydo guide workflow`.

**A second import keeps the person's edits (M483, tentative number).** `hydo compose` and `hydo
k8s` keep a copy of the manifest they wrote, `.<name>.generated` beside it
(`hydo_compose::reimport`). An import over an existing manifest is a three-way merge of that copy,
the manifest, and the new import:
- A key that only the person changed, added or deleted keeps the person's version. A key that
  only the import changed takes the import's.
- A key that both changed is a conflict. The file holds both versions between `<<<<<<<` and
  `>>>>>>>` lines, and the import exits with 1. hydo-build's YAML reader names such a line.
- The items of a list match by `name:`, `id:` or `dst:`. A text value merges line by line, a flow
  list as a set, and `guest.ram_mib` and `data.size_mib` take the larger value. When the import's
  old and new values both hold `TODO`, the person's version stays.
- A manifest without the copy is not overwritten. `--base FILE` names the earlier import's file,
  and `--replace` keeps the old file as `<name>.before-import`. `hydo init`'s skeleton is
  replaced as before.

The import prints each kept edit, each applied change, and each conflict. Reference: the section
"When the Compose file changes" of `hydo guide workflow`.

**What Docker starts without being told (M435, tentative number).** Docker Compose starts every
service at once, and hydo starts them one at a time. `hydo compose` now writes what a Compose file
leaves to Docker:

- A service without `depends_on` gets `depends_on` on the services that its environment, command
  or entrypoint names as a host (`mongodb://mongodb:27017`, `DB_HOST: db`, `--host=db`). Services
  of one image, such as a cluster's nodes, get no order from their words.
- A one-shot container that no service waits for is a job (`job: true`). It has no port, no
  healthcheck, and a restart policy that lets it end. Its name has a word such as `init`,
  `setup`, `migrate`, `seed`, or `fix`. Its command runs in the `setup:` of the services that need what it
  makes, else in `provision:`. It runs once for the data disk, as Docker never runs a finished
  one-shot container again.
- MongoDB 5.0 and later get `guest.cpu: v3`, because they stop with SIGILL without AVX. An
  arm64 build leaves the setting out with a warning (M519, tentative number).

With one bind mount for its air-gapped restriction, `hydo onboard --auto` on `Rocket.Chat`'s own
Compose files passed its run without faults (33 commands). Its 20 schedules found the example's
uncounted message once, 41 minutes from the start. The details are in `docs/HISTORY.md` Milestone 435.

**Process 1 of a PID namespace, and the Mac's guest RAM under `--auto` (M443, tentative
number).** `pid_namespace: true` starts an image service as Docker starts a container. The
program is process 1 of a PID namespace of its own and sees a `/proc` of its own. Its parent stays
in the guest's namespace, where the faults reach it. So s6-overlay's `/init` starts, which stops
unless it is process 1. Karakeep's image and the images of the LinuxServer project start it.
`hydo compose` writes the key for an image that starts `/init` or sets `S6_` variables. `hydo
build --check` warns about such an image without the key. Such an image boots the Mac and KVM
kernels for containers. An image with `writable: overlay` now does too, which M434 meant and the
kernel choice missed. On the Mac, `hydo onboard --auto` raises `guest.ram_mib` by itself when the
check says that the root does not fit. The new value is what the root needs at boot, or the
import's value with the root on top. Since M452 (tentative number) `--auto` also reads the services'
resident memory after its run without faults passed (`resources.json`). When they need more than
their room, half again and 256 MiB for the kernel, it raises `guest.ram_mib`. Then it builds, and
it runs once more. A run without faults that ended as a SPIN at the import's guess doubles the services'
room once. Twenty's server and worker took about 2,000 MiB beside the import's 1,280 MiB, and
every restart after a kill then ran out of memory. On KVM `--auto` went from 1,280 to 3,584 MiB
in three runs, and the kill of the server then passed (open item 253). On the Mac a root on the disk
no longer carries a Compose file's bind mounts in its initramfs, so `--auto`'s switch to
`guest.root: disk` after the engine's `the kernel or the initramfs does not fit` helps. On Karakeep's own Compose file `--auto` passed both and
booted all three services. Its run then stopped at the trial write of the route that the scan
chose. With that resource taken out of the plan, 10 schedules of `--strategy process` found no
failure, and 4 of them killed Karakeep's s6 tree. The details are in `docs/HISTORY.md` Milestone
443, and open item 242 has what is left.

**The s3 emulator and the shell assertion SDK (M329, tentative number).** Three gaps of a
user's onboarding with 0.4.1, each fix its own commit; none moves a recorded value:
- An `http` proxy keeps the service's `Content-Length` and forwards whole request bodies (up to
  512 MiB). Before, a `HEAD` through the s3 proxy had no size, so rclone deleted each object it
  had uploaded and `object_store` failed; bodies were cut to 1 MiB (open item 162).
- rclone 1.76.0 answers `If-None-Match: *` and `If-Match` as S3 does (412). The s3 proxy's
  routes `put_if_absent` and `put_if_match` (the route key `if_header:`, and `errors:` on an
  `http` proxy's route, format-1 additions) let `H=s3.put_if_absent@3-6:status=412` make a lost
  race, and `--protocol-faults` draws 412 there.
- Both releases ship the shell assertion SDK as `hydo/sdk/hydo_assert.sh`, and `hydo guide
  hydo_assert.sh` prints it; `hydo guide sdks` puts it into an image with `root.files`. Its
  records reach the property table of `result.json` (a Mac engine run).

**The s3 emulator across a power cut (M354, tentative number).** rclone 1.76.0 answers a write
before its file reaches the disk, and no option of it syncs. So a power cut of the guest lost
objects that the s3 emulator acknowledged. `durable: true` on an `s3` entry (a format-1 addition,
default `false`) ends the emulator's `setup:` with `chattr +S` on its data folder and buckets.
ext4 then writes each write, rename and unlink below to the disk before the call returns, so
before rclone answers. On the Mac engine `checkout/hydo-s3-cut.yaml` lost 10 to 13 acknowledged
writes at `C=3`, `C=4` and two `A=s3.acked` cuts without it, and none with it (PUTs, copies,
completed multipart uploads, DELETEs). An image without the key keeps its bytes. The reference
is MANIFEST.md "Ready-made emulators"; the details are in `docs/HISTORY.md` Milestone 354.

**Fakes from OpenAPI descriptions (M249).** `hydo fake from-openapi <spec>` writes a `fakes:`
entry from an OpenAPI 3.0 or 3.1 description (the module `openapi` of `hydo-compose`). It writes
one route per operation, with the spec's example or a body made from the schema, and no random
value. Templates (`{seq}`, the new `{uuid}`, `{path:x}`, `{json:x}`, `{form:x}`) stand where the
schema allows. `--stateful` adds `save:`/`load:` to create-then-read pairs. The idempotency header
gives `idempotent: true`, and the spec's error answers fill the route's `errors:`, a format-1
addition that an `H=` rule `status=<code>` answers. The command prints, writes (`-o`) or adds
(`--add-to`) the entry, and refuses unmappable operations with one line each. Goldens: the OAI
Petstore and Adyen's Transfers API. On the Mac engine the example
`hydo/onboard/examples/openapi-payouts` showed its planted retry bug, and every replay gave its
fingerprint. The design is `docs/design/openapi-fakes.md`; the details are in `docs/HISTORY.md`
Milestone 249.

**From Kubernetes manifests (M243).** `hydo k8s <files | folder | chart | kustomize folder>`
writes a starting `hydo.yaml` from Kubernetes manifests, a Helm chart (`helm template`) or a
Kustomize folder (`kubectl kustomize`); `hydo onboard` runs it when there is no Compose file. It
converts the objects into a Compose-shaped document with `x-hydo-*` keys and hands it to the
Compose importer (the module `k8s` of `hydo-compose`, so no new crate). A StatefulSet gives one
service per replica and a group; init containers, Jobs and Helm hooks become one-shot jobs;
Services become names in `/etc/hosts`; probes become `ready:`. Secret values go to a git-ignored
`k8s-import/secrets/` and reach the image through the format-1 addition `services[].env_file`.
The mapping and the refusals are in `docs/design/k8s-import.md`; the proof is in
`docs/HISTORY.md` Milestone 243.

**Ready-made emulators of outside services (M242).** One `emulators:` line gives a project Stripe
(stripe-mock), SMTP (Mailpit) or S3 (`rclone serve s3`). The validator expands each entry into a
service `<name>_emulator` from the emulator's image and a fault proxy `<name>` in front of it, so
`H=`, the record and `hydo-world check` work as for a fake. `hydo build` fetches the images by
pinned digests into `emulators/` beside the manifest; hydo ships none of them. The explorer
draws no fault on an emulator's service. An `http` proxy route takes `idempotent: true`: a
repeated key gets the first answer, recorded as a replay. On hvx the example
`hydo/onboard/examples/checkout` found its planted double charge blind (5 of 200 schedules), and
every replay gave its fingerprint. The design is `docs/design/emulators.md`; the details are in
`docs/HISTORY.md` Milestone 242.

**The test client on its own partition (M409, tentative number).** With `client.partition:
true` the folder's `workload/` and `checks/`, the test composer's plan and `client.files` are on
a file system of their own. The guest sees it read-only on `/hydo`. It is partition 4 of an
x86_64 disk, or a second archive in an arm64 initramfs. A build whose inputs other than those
files did not change keeps the rest of the last image and writes only the client part. The image
is byte for byte a full build's. A new command or check can build every part, when it changes
the compiled manifest in the root, and so does `hydo build --full`. The key is off by default, so no image built without it changed. The reference is
the section about `client:` in `hydo guide manifest`; the timings and the proofs are in
`docs/HISTORY.md` Milestone 409.

**An image whose supervisor must be process 1 (M423, tentative number).** The Paperless-ngx
example (`hydo/onboard/examples/paperless`) runs an image whose `/init` (s6-overlay) must be
process 1. Its three long-running programs run as three services of the one image
(`root.share_images: true`), each with the command of the image's s6 script, sharing the
volumes as directories of the data disk. Each service needs its own `env:` and a `/dev/shm`.
The Immich example (`hydo/onboard/examples/immich`) runs the server without its
machine-learning service. Open item 225 has what is left.

**A Rust program in FIPS mode and programs that signal their parent (M426, tentative number).**
The authentik example (`hydo/onboard/examples/authentik`) cannot run the image's entrypoint
`ak`: its AWS-LC library in FIPS mode fails its CPU jitter entropy test in the guest, as Go
programs in FIPS mode do. The server and the worker run the Python programs that `ak` starts.
gunicorn and the worker process signal their parent when they are ready, so a shell script stays
their parent. The Plausible example (`hydo/onboard/examples/plausible`) runs the Community
Edition's `compose.yml` with ClickHouse. Open item 228 has what is left.

**A guest without a DNS server (M425, tentative number).** The Plane example
(`hydo/onboard/examples/plane`) runs RabbitMQ, whose Erlang looks a name up during every AMQP
handshake. The guest has no DNS server, so a name that `/etc/hosts` lacks waits 5 s for musl's
resolver, and Celery's broker timeout of 4 s failed. The example makes Erlang look names up in
`/etc/hosts` only (`ERL_INETRC`), runs RabbitMQ's readiness probe as its user, and renames the
Compose services with a hyphen. The NocoDB example (`hydo/onboard/examples/nocodb`) runs the
server and the worker of one image with a shared data directory. Open item 227 has what is left.

**A Rails app that needs a seed, and an app without an image (M430, tentative number).** The
Mastodon example (`hydo/onboard/examples/mastodon`) runs the Compose file's five services. The
first start's `rails db:setup` and a seed script of users with fixed access tokens run once in
the web service's script, behind a marker on a volume. The Strapi example
(`hydo/onboard/examples/strapi`) builds its image without Docker: `mkimage.py` adds the app that
`npx create-strapi` made as one layer to `node:22-bookworm-slim`. Open item 232 has what is left.

**A chat server that needs its vendor's cloud, and an image larger than hvx's disk (M433,
tentative number).** The `Rocket.Chat` example (`hydo/onboard/examples/rocketchat`) runs MongoDB 8,
which needs `guest.cpu: v3`. `Rocket.Chat` 7 and later refuse every message of an unlicensed
workspace without network access, so the example mounts a changed `AirGappedRestriction.js`
over the bundle's. The Zulip example (`hydo/onboard/examples/zulip`) removes the image's build
tools with `slim-image.py` and mounts each folder that the entrypoint writes as a tmpfs with
`copy_up: true`, so that the disk fits hvx's 4,096 MiB. RabbitMQ blocks every publisher while
its volume has less than 50 MB free, so its volume has 128 MiB. Open item 235 has what is left.

**Four self-hosted apps from their Compose files (M436, tentative number).** The examples
`vaultwarden`, `uptime-kuma`, `chatwoot` and `twenty` (`hydo/onboard/examples/`) each have a
client in Go with the standard library only. The Vaultwarden client registers a Bitwarden
account with keys in the client's format. The Uptime Kuma client speaks `Socket.IO` over its own
WebSocket code, and it waits for the server's first event before it sends one. Chatwoot's first
account comes from `rails runner`, and its one-time `rails db:chatwoot_prepare` is a job service.
Twenty's client signs up through GraphQL with a session cookie and writes through an API key.
Each client keeps its writes' outcomes in a synced journal on the data disk, so a write answered
just before a power cut is judged. `hydo onboard --auto` reached no exploration on these apps
(open item 239).

**What `--auto` lacked on those four apps (M437, tentative number).** Open item 239's gaps,
each closed in a general form:

- The route scan reads Rocket's `mount` prefixes. Settings, first-start pages (`settings`),
  credentials (`session`) and an AI model's computations (`compute`) rank after the data routes.
- A guessed route, or an OpenAPI operation that needs a credential, is a comment of the plan
  when other resources are there. Its refused trial write then does not stop them.
- `hydo compose` reads an example `.env` (`.env.example`, `example.env` and the like) when the
  `.env` or an `env_file` is missing. It gives an unset secret of the program a test value,
  and leaves out a service that only holds settings for others (a YAML anchor). A worker gets no
  port from its image's `EXPOSE`, and an image that works in `/data` gets a folder of its own.
  Uptime Kuma gets `UPTIME_KUMA_DB_TYPE=sqlite`, and a PostgreSQL image without a password gets
  `POSTGRES_HOST_AUTH_METHOD=trust`.
- `services[].ready_while_output: <s>`: the readiness check goes on, a minute at a time, while
  the service's output grows. The import writes 600 for each service with `depends_on`.
- `--auto` checks the build again after it fits the disk, so it adds the tmpfs that the build's
  warnings name. After a run whose service wrote to its read-only root, it adds a tmpfs there
  and runs once more.
- Vaultwarden is a known web app: `hydo-drive` signs in with a form (`form <body>`), a re-pin.

On the apps' own Compose files, `--auto` reached its exploration on three of the four apps.
Vaultwarden passed its run without faults 63 s from the start, and 6 of its 20 schedules found
the acknowledged items that a power cut rolls back. Chatwoot passed 26 minutes from the start and
Twenty 13 minutes from the start; 4 of 20 of Twenty's and none of Chatwoot's schedules failed.
Uptime Kuma, whose writes go through `Socket.IO`, stops at step 1. Open item 240 has what is
left. The details are in `docs/HISTORY.md` Milestone 437.

**Four SQLite apps on the Mac engine (M442, tentative number).** The examples `actual`,
`karakeep`, `mealie` and `linkding` (`hydo/onboard/examples/`) run on the Mac engine. Each has a
client in Go with the standard library only, which keeps a synced journal of outcomes. The Actual
Budget client writes the sync server's protobuf messages by hand, with a hybrid logical clock that
all commands share. It checks the server's Merkle trie against the stored messages. The Karakeep
example runs the image's three s6-overlay services from a shell, and its search check prints what
Meilisearch's document holds. The Linkding client makes its API token with Django's shell
through `hydo-oci`. `hydo onboard --auto` ran on the Mac for the first time; on each app it
stopped at step 4 or before it (open item 244).

**Four self-hosted apps from their Compose files, campaign L (M438, tentative number).** The
examples `firefly-iii`, `listmonk`, `ntfy` and `windmill` (`hydo/onboard/examples/`) each have a
client in Go with the standard library only. Firefly III's image starts s6-overlay's `/init`.
So its service runs the image's entrypoint, php-fpm and nginx, with a writable root
(`writable: overlay`). Its client registers on the page `/register` and makes a personal access
token, and a final check reads the ledger's legs from MariaDB. Listmonk's example has a service
of the client itself, an SMTP server that keeps each email. ntfy's client holds a subscriber's
stream open and judges what it delivers. Windmill runs its server and one worker with `drop:`
lists, so that the image fits hvx's disk. `hydo onboard --auto` reached its exploration on
Firefly III and ntfy only after fixes by hand (open item 248).

**Four more apps from their Compose files (M444, tentative number).** The examples `gotify`,
`trilium`, `navidrome` and `grafana` (`hydo/onboard/examples/`) each have a client in Go with
the standard library only and a synced journal of outcomes. The Trilium client makes the new
document and the password of the first start and signs in to ETAPI. The Navidrome client writes
eight WAV files into the music folder and makes the first administrator. The Grafana client saves
dashboards with the version that it read, and a final check finds two acknowledged saves from one
version. `hydo onboard --auto` reached no exploration on these apps (open item 243).

**What `--auto` lacked on campaigns L and M (M445, tentative number).** The gaps of open items
248, 244 and 243, each closed in a general form:

- The route scan reads more routers and their prefixes:
  - the Express routers that another router mounts (`app.use('/p', router)`);
  - FastAPI's `include_router(..., prefix=...)`, and routers named after `APIRouter`;
  - Django's path converters (`<int:id>` reads as `{id}`), and REST framework routers with
    their `include`;
  - Laravel's `routes/*.php` with their groups (`/api` for `routes/api.php`);
  - a gin route at the end of a group's chain.

  An OpenAPI 3 description's routes start with its `servers:` path.
- `--auto` reads an OpenAPI description from any JSON or YAML file whose top level has the
  `openapi` or `swagger` key.
- Listmonk, Mealie, Linkding, ntfy and Windmill are known web apps with a sign-in that `--auto`
  makes. `--auto` fills Listmonk's empty administrator variables, and Linkding's token comes
  from a first command with Django's shell. ntfy's loss at a restart without a cache file is a
  documented loss, a known finding. Grafana's plan signs in as its documented default
  administrator.
- `hydo-drive` takes a login that answers a redirect with its cookie, and a `documented` line
  with `kill`, `stop` and `restart` of the resource's service. The re-pin is `abe63d48…`
  (x86_64) and `2678b450…` (arm64).
- `hydo compose` leaves out a service with `deploy.replicas: 0`, warns about a command that
  installs packages at each start, and starts the `setup:` of a service that runs as a user
  other than root with `touch "$HYDO_LOG" && chmod 0666 "$HYDO_LOG"`.
- A folder that the image gives to its user and that holds the working directory gets
  `writable: overlay` from `--auto`, not a tmpfs that copies the program into RAM.
- When an image alone does not fit hvx's disk, the build names it and its largest folders for
  `drop:`, and `--auto` names the services that the test may leave out.

On the apps' own Compose files, `--auto` now reaches its exploration on four of campaigns L and
M's eight apps, through each app's own API. ntfy passed its run without faults 52 s from the
start, and its documented loss showed as known in 18 of 20 schedules. Listmonk, Mealie, and
Linkding found nothing in 20 schedules each. Actual Budget, Firefly III, Windmill, and Karakeep
still stop before it (open item 245). The details are in `docs/HISTORY.md` Milestone 445.

**Four apps with concurrent writes from their Compose files (M448, tentative number).** The
examples `metabase`, `baserow`, `payload` and `appsmith` (`hydo/onboard/examples/`) each have a
client in Go with the standard library only and a synced journal of outcomes. In each, one
command sends two requests at once on one object: a public link, a link to a counted row, two
fields of one document, or a new name. The Metabase client makes the first user with the setup
token, and the Baserow client signs up with `authenticate`. The Payload client logs in with the
first user's token. The Appsmith client keeps a session cookie and sends `X-Requested-By:
Appsmith`.
The Payload example builds its app on the host and copies it into the root. `hydo onboard --auto`
reached no exploration on these apps (open item 249).

**Three apps that hydo had never seen, timed (M477, tentative number).** The examples `umami`,
`docmost` and `photoprism` (`hydo/onboard/examples/`) each have a client in Go with the standard
library only and a synced journal of outcomes. The Umami client sends page views and counts them,
and makes a website and a link with one id at once. The Docmost client appends to one page from
two clients at once, and the PhotoPrism client edits two fields of one album at once. `hydo
onboard --auto` stopped at step 4 on all three, after 2.5 to 5 minutes. Its image builds took 40
to 140 s for roots of 1.6 to 3.7 GiB. Umami's stop was an imported Compose healthcheck with
`chpst -u`, which never passes at the fingerprint epoch 8; M472 (tentative number) fixed the import
(open items 272 and 277).

**The run without faults on apps that `--auto` has never seen (M479, tentative number).** Each fix
addresses a cause that many apps share; none names an app.

- The import gives a secret of the app a test value when the Compose file or its example
  `.env` leaves a placeholder (`REPLACE_WITH_LONG_SECRET`, `change-me`) or requires it unset
  (`${APP_SECRET:?}`). The value has the form that the placeholder, a comment, or the README
  names (`openssl rand -hex 32` gives 64 hexadecimal digits). The import reads an example `.env`
  only for a file that uses a variable, and its `/etc/hosts` names the guest's host name with
  M482's line `127.0.1.1 hvm (none)`.
- A failed run without faults gets one more build and run for each of these fixes:
  - a tmpfs for each service whose own log names a folder of its read-only root;
  - `writable: overlay` for a write to `/etc` or the root's top, or for an exit without a named
    cause;
  - a test secret for a variable that the end of the log refuses;
  - more guest RAM after an out-of-memory error, at most twice.
- The client signs in as an account that the Compose file names: `<P>_ADMIN_USER` and
  `<P>_ADMIN_PASSWORD`, or a password with the user `admin`. It uses the description's sign-in
  operation or the basic authentication that the description declares. A Swagger 2.0 description is read. A
  `POST` that makes items comes before a `PUT` of a client's id, and the id is the field that the
  read's parameter names.
- The route scan reads Next.js's route files and NestJS's global prefix. The trial write takes a
  route that makes an item, never one that removes an item, and an account's routes come last.

With `--workers 1` on hvx, Umami 3.5.1 passed after 104 s, where the import had stopped on its
required secret. Docmost 0.98.1 passed after 216 s (before: step 4 after 154 s), and Gotify 3.2.0
after 43 s (before: 61 s). Metabase 0.66.1 passed after 590 s (before: 162 s). PhotoPrism passed after 178 s, signed in as the administrator of its Compose file (before: step 4 after 337 s). The details are in
`docs/HISTORY.md` Milestone 479; open item 279 has what stays open.

**The first user of an app that `--auto` has never seen (M493, tentative number).** The Compose
file may name no account. Then the plan takes the first of these: a setup or sign-up operation of
the OpenAPI description, such a route of the write scan, or the README's default account. A user that the plan makes has test values only (`hydo-drive`,
`hydo-drive@example.com`, `Hydo-drive-pass-1`). Each account is a `login` line after its
`firstuser` request, and `hydo-drive init` keeps the first sign-in that works. `token auto` takes a
usual token field or the answer's cookies. The bodies of these requests and of the trial write
come from the code that validates them: a NestJS `@Body()` class or a zod object. The trial write
prefers a collection whose item the API reads back, also by a `POST <col>/info` with the id in
its body (`read POST`). A description's `PUT` of a collection makes an item where no `POST` does.
With `--workers 1` on hvx, Umami 3.5.1 passed after 106 s, signed in as its README's `admin`
and writing links. Docmost 0.98.1 passed after 402 s, with its first user made through
`POST /api/auth/setup`, writing groups. PhotoPrism, Gotify, and Metabase still pass. The details are in `docs/HISTORY.md` Milestone 493; open item 288 has what
stays open.

**A service's own data folders, and create bodies without the server's fields (M495, tentative
number).** A mount takes `owner: user` (or `<uid>[:<gid>]`): the launcher gives its `src:` folder
to the service's user while the folder is empty, after `copy_up`. The build reads the user's
numbers from the image's `/etc/passwd` and `/etc/group`. The import writes the key on each
data-disk folder of a service that is not root. Docker makes a missing bind folder as root, and
an app's documentation has a person `chown` it. A mount without the key is the same as
before. The body that the plan builds from an OpenAPI description leaves out what the server
sets. That is a `readOnly` field, the item's numeric id, a time named like `created` or
`updated_at`, and a field whose description says that it cannot be changed. Optional nested
objects and optional texts with a format or too short for the item's value stay out too. A required nested object takes its required fields.
With `--workers 1` on hvx, Vikunja 2.8.0 passed its run without faults after 23 s with no hand
edit (before: stopped after 61 s), writing labels through its own API. Umami 3.5.1 (114 s) and Gotify 3.2.0 (95 s) still pass with the same plans. The details
are in `docs/HISTORY.md` Milestone 495; open item 288 has what stays open.

**A setup token from another request, the app's main item, and owners after a user switch (M496,
tentative number).** A description's setup body that requires a token reads it first, with up to
three `GET`s that `hydo-drive init` tries in turn, each with a `keep` of the field. Metabase's
`setup-token` comes from `GET /api/session/properties`, and its first user signs in with its
address. The trial write takes the collection with the highest score. Its routes, the README's
words, a top-level path and its fields count for it. An account's or a part's collection counts
against it. A required reference to another item gets that item from a `setup` line with
`keep`, so Docmost's plan writes pages in a space that it makes. `hydo build --check` reads a
root service's entrypoint script from the image's layers. When the script switches to another
user (`gosu`, `su-exec`, `setpriv`, `chpst`), `--auto` gives that user's numbers to the service's
empty data folders. With `--workers 1` on hvx, Metabase 0.66.1 passed after 489 s writing
dashboards, where its plan had no write of its own. Docmost 0.98.1 passed after 457 s writing
pages (before: groups). Umami 3.5.1 passed after 108 s writing websites, and Vikunja 2.8.0 passed after
21 s writing projects. A Redis 7.4 service with its data in another folder passed after 25 s. Before,
it stopped with `Permission denied`. The details
are in `docs/HISTORY.md` Milestone 496; open item 288 has what stays open.

**Items inside other items, a setup token without a description, and user switches in called
scripts (M501, tentative number).** A create under one or two path parameters gets its parents
from `setup` lines with `keep`, and a required reference of a description's body gets its item the
same way. An item that the README names scores higher than the item that holds it, so Vikunja's
plan writes tasks in a project. When a setup route of the route scan takes a token, the scan lists
the code's `GET` routes, and the plan reads the token first. `hydo build --check` follows the
entrypoint through an init and two levels of scripts that it starts, also a supervisor's `run`
scripts. On GitHub's KVM runners with `--workers 1`, Vikunja 2.8.0 passed after 78 s with 10
seeds, and 32 acknowledged tasks were read back. Dragonfly with its snapshots in a bind folder
passed after 62 s (before: `Permission denied`). hydo's own `notes` example passed after 51 s
(before: a wrong setup token). Umami, Docmost, and Metabase still pass. With its tag's whole tree, Metabase's plan had taken databases, whose create needs an engine; a `database` collection scores as a connection now. The details are in
`docs/HISTORY.md` Milestone 501; open item 288 has what stays open.

**The run without faults on 12 apps that `--auto` had never seen (M499, tentative number).** On
GitHub's KVM runners, with `--workers 1 --no-explore` in fresh clones of the release tags, the
run without faults passed on 7 of 12 apps, against 1 of 12 with `main`. The import now fills in
what a guide has a person write:

- a Compose secret from an environment variable, as a file of the root;
- the example `.env.docker` first, and `.env-sample`;
- an empty secret that the documentation calls required, in Laravel's form when it names
  `key:generate`;
- a required variable that is no secret, and a database URL that points at the Compose file's
  database service;
- an env file's values that name other variables, and an empty MySQL root password.

`--auto` takes a local build that its own files changed, fits the disk again after a retry, and
sets `guest.cpu: v3` after a SIGILL that the diagnosis explains. The plan reads the body that an
Express handler takes from `req.body`. Audiobookshelf's plan writes libraries through its own
API, and the six other passing plans drive their database through `hydo-sql`. The details are in
`docs/HISTORY.md` Milestone 499; open item 293 has what stays open.

**Own-API writes on the same apps (M503, tentative number).** The plan signs in where the app
needs no person:

- a sign-up without a password that answers a token, which the sign-in takes (Ghostfolio);
- a first administrator that the Compose file leaves in comments (Planka);
- a step before the sign-in that takes a pending token (Planka's terms);
- an OpenAPI description in `@swagger` comments, and NestJS's URI versions.

An image's working folder `/data` keeps its files, and an empty value that the program refuses
gets a test secret or is left out. On GitHub's KVM runners the run without faults passed on 9
of Milestone 499's 12 apps, against 7, and Planka's, Ghostfolio's and Audiobookshelf's plans
write through their own APIs. On 12 more apps that hydo had never onboarded, 4 passed before and
after, and none writes through its own API. The details are in `docs/HISTORY.md` Milestone 503;
open item 293 has what stays open.

**The held-out apps' causes and a third set (M505, tentative number).** `--auto` gives a secret
that a log lists under `Missing environment variables:` a test value, and PostgreSQL 18 under an
older Compose file `PGDATA: /var/lib/postgresql/data`. The import finds an env example by the
Compose file's words (`.env.docker.production`). It binds a missing env file as the example's
text on the data disk, and fills a `.env` that the guide writes line by line. The plan reads Flask's
blueprints and converters, marshmallow bodies, Fastify's prefixes, and Express routers that only
mount others. Its first user is `hydodrive`. A build for the KVM or the Mac engine takes disks up
to 32,768 MiB. On GitHub's KVM runners Milestone 503's held-out set passed 7 of 12 against 4, and
KitchenOwl's plan writes through its own API. Milestone 499's set stayed at 9 of 12 with 3
own-API plans. A third set of 12 apps that hydo had never seen stayed at 2 of 12, with no own-API
plan. The details are in `docs/HISTORY.md` Milestone 505; open item 294 has what stays open.

**A coding agent with the onboarding skill (Milestone 509, tentative number).** Claude Code ran
in headless mode, with the release's plugin as its only skill and hydo 0.14.0 on the Mac engine.
It onboarded 20 of the 36 apps of Milestones 499 to 505 from fresh clones of their release tags.
Each of the 14 sessions that ended by itself passed the run without faults after 70 s to 533 s of
active time, writing through the app's own API. `--auto` had passed on 5 of these apps. For such
agents `hydo guide TOPIC --outline` lists a topic's headings, and `hydo guide TOPIC <heading
words>` prints one section. A failed provisioning quotes its failed command's output, and a
failed setup command quotes its own output, kept as `logs/<service>.setup.log`. `--auto` writes
hydo-drive's commands into a kept folder whose plan gained a resource. `hydo run` suggests a
smaller guest only after a run that passed, and counts an initramfs root in whole pages. The
details are in `docs/HISTORY.md` Milestone 509; open item 300 has what stays open.

**Plan gaps of three or more apps, and false build warnings (M523, tentative number).** `--auto`
puts the plan's API on the service that serves it. A one-shot job and a service on a store's
port come last, and a service whose image is named after the repository comes first. The route
scan gives a router mounted in another file its prefix: a gin group passed to a function, class
controllers mounted with `this.use`, and a Hono router mounted with `app.route`. `hydo-drive`
fails a write, a sign-in or a `setup` line whose `2xx` answer refuses it in its JSON body. A
redirect to an install page names the install step at once (MANIFEST.md, "An app with an install
step"). `hydo build --check` no longer warns about PostgreSQL's writable `/var/lib/postgresql`
around a mounted data folder, nor about a data folder that the entrypoint gives to its user. Its
arm64 root fit counts the measured tree once, and the archive as the tree's share of the layers.
Error logs read a line in color without its color codes, with zerolog's `ERR`, when it does not
match as it is. The details are in `docs/HISTORY.md` Milestone 523; open item 303 has the gaps of
one app each.

**A plan that the app refuses no longer stops `--auto` (M540, tentative number).** `--auto` with
origin/main passed the run without faults on 19 of the 36 apps of Milestones 499 to 505.
The first cause of the 17 failures was a plan that the app refused, in 7 apps. The app answered
a write with an error, refused every sign-in, asked for an API key or an install step, or had no
resource at all. Such a resource now goes out of `hydo/workload/helper_drive.conf` once, as
comments after a line that quotes the app's answer, and the run goes once more. A folder without
a resource loses hydo-drive's commands. Without hydo-sql's workloads it then runs `workload.run:
"sleep $((HYDO_TO - HYDO_FROM))"` and the invariant `services_answer`, which needs each service's
port to answer within 180 s after the heal. The last line says that no write is read back, and
which `resource` to add. The 7 apps passed after the change on GitHub's KVM runners. The details
are in `docs/HISTORY.md` Milestone 540; open item 309 has the causes of fewer than 3 apps.

**A Compose variable that a service needs, and the image's files under a writable folder (M543,
tentative number).** The import gives a variable that nothing sets one test value in every use
when the Compose file shows that a service needs it. The signs are a required form
(`${NAME:?}`), the argument of an option in a command (`--from $HOST`), a URL's host, or a
command that checks the value and stops (`[ -z "$$NAME" ]`). A host gets `localhost`. Another
value comes from the project's documentation, a number for a count or a time, or the test value
of its name. `hydo onboard` lists each made-up value with its reason. `--auto`'s repair of a
refused empty value changes every service with the same key and value. From the fingerprint
epoch 10 the service's own `/tmp` starts with the image's `/tmp`. A tmpfs with `copy_up` is an
overlay on the image's folder when the guest kernel has overlayfs, and a home over 32 MiB keeps
its mount for it (`oci_tmp_copy_up`, `oci_tmpfs_overlay`). DocuSeal and Flagsmith passed their
first run on KVM after the change. Formbricks and Joplin Server got past these causes. The
details are in `docs/HISTORY.md` Milestone 543; open item 309 has what stays.

**A Compose volume on `/data`, writes from the guide's examples, and a pass that never used the
app (M551, tentative number).** Three problems of bug campaign X, fixed for every project:

- The import mounts every Compose volume on `/data`, named or anonymous, as a folder of its own
  (`{src: /data/vol/<name>, dst: /data}`). Before, one service's only volume there was the data
  disk's root, and Dufs served the root's `lost+found` and hydo's own folders.
- `--auto` takes a write that the README or the docs show as a `curl` command or an HTTP request,
  when no OpenAPI description and no route of the code scan gives one. Dufs's `curl -T` upload
  became its plan's write, read back with a `GET` of the same path.
- A run that passed while no write went through the app's own API says so in its last line. Such
  a workload writes only to a database through hydo-sql or to a store by its own protocol.
  `Easy!Appointments` passed that way before, with a readiness check `nc -z`.

The details are in `docs/HISTORY.md` Milestone 551; open item 314 has what stays.

**Every port answers, a documented prefix stays, and hydo-drive judges short reads (M545,
tentative number).** Every folder that `--auto` writes has the invariant `services_answer`: each
service with an address and a port answers on it within 180 s after the heal. A port that does
not is named with its service, and `--auto`'s failed first run prints the end of that service's
log. Before, Hi Events passed with a dead web server, because its readiness probe asked PHP-FPM
and its plan wrote only to Redis. The import keeps the text that the documentation glues before
`$(openssl rand ...)`, such as Laravel's `base64:`. hydo-drive's reads judge an answer that ends
before its `Content-Length` and follow a redirect on the same server. A file that a power cut
emptied is then a lost write, not `ERROR check could not be evaluated`. That change waits for the
re-pin of `hydo-drive` after 0.15.0. The details are in `docs/HISTORY.md` Milestone 545; open item
312 has what stays.

**A sign-in for a token, accounts in code blocks, Rust setup wizards and API key files (M550,
tentative number).** `--auto` signs in through a description's token operation that alone takes
basic authentication, and sends the token after it (SFTPGo's `GET /api/v2/token`). Basic
authentication goes with every request only when the description's own `security` names it. A
default account may be in a code block after the line that names it (Shiori's `docs/Usage.md`). A
write that a description documents as refused without a sign-in (`401`, `403`) signs in as an
account, also when the description declares no security. A setup wizard's finishing step (`POST
/.setup/api/complete`) is a first-user route, with its body from the Rust handler's serde struct.
A route of another service's sign-in or an OAuth 2.0 client registration never is. An API key that
the code reads from a file goes with every request when the Compose file binds that file.
hydo-drive's session header takes the place of the plan's header of its name from its next pin.
The details are in `docs/HISTORY.md` Milestone 550; open item 313 has what stays.

**Overlayfs on every engine for a tmpfs with `copy_up`, from the epoch 11 (M547, tentative
number).** From the fingerprint epoch 11 (`EpochDefaults::oci_overlayfs`) an image whose image
service has a tmpfs with `copy_up` gets overlayfs on all three engines. The x86_64 image carries
hvx's module `/lib/modules/overlay.ko` (486,832 bytes), which the launcher loads. The Mac and KVM
engines boot their kernels for containers, also with `network: loopback`. Before, on hvx the
launcher copied such a folder into RAM, and a home over 32 MiB stayed read-only. On hvx at the
epoch 11, Joplin Server's home of 501 MiB is an overlay, and the server gets past it to its
check of the clock, as on KVM. M553 raised `hydo_image::EPOCH` to 11. The details are in
`docs/HISTORY.md` Milestone 547.

**The retry tester (M566, tentative number).** An HTTP resource of hydo-drive's plan can send each
write without a clear answer again after the faults. The retry has the same body and the same
idempotency key or event id (`idempotency header`, `retry`, `dup`, `effects`; MANIFEST.md,
"Retries with the same key"). The assertion `drive.<resource>.retry_answers` breaks when a key
still answers 409, 429, or a 5xx when the 60 s window ends. The read-back counts each key's effects for the claim `effects:
at-most-one`. `hydo onboard --auto --retries` writes the lines for a `POST` with a key, and from
the fingerprint epoch 12 they are the default (`EpochDefaults::drive_retries`). On KVM it found
Pretix's key that stays locked in 10 of 40 seeds, and Svix's keys that answer 500 for good,
without a hand-written client. Formance Ledger and Meilisearch gave no false alarm in 80 seeds.
The details are in `docs/HISTORY.md` Milestone 566 and `docs/design/retry-tester.md`; open item
325 has what stays.

**Workloads from a recorded session (M573, tentative number).** `hydo onboard --from-har FILE`
and `--from-postman FILE` turn a recorded session of the app into hydo-drive's plan
(`docs/design/traffic-workloads.md`). The session's sign-in is made again without its recorded
token. The ids that one answer gave a later request become `setup` and `keep` lines, and each
write route that a later read shows becomes a resource with the item's own value. A check makes
the pages read without a sign-in answer `2xx` again after the faults. On a folder with
`hydo/hydo.yaml` it writes the workload; on a new folder it implies `--auto`. The plan uses only
lines of the pinned hydo-drive. On five onboarded web apps, Gotify, Mealie, and ntfy ran with no
hand edit, and Gotify found its known loss of users and apps after a power cut. Navidrome's
session header and Trilium's first-start redirect need plan lines that hydo-drive cannot say
(open item 330); hand variants of both found their known power-cut losses. The access log is
designed and not built (open item 331).

**The steps of a recorded session (M575, tentative number).** hydo-drive's plan says the steps that
Navidrome and Trilium needed, and `--from-har` writes them (`src/steps.rs` of hydo-drive;
MANIFEST.md, "The steps of a recorded session"):

- a `firstuser` request that answers with a redirect is done;
- `token json <path> as <Header> <Scheme>` sends `x-nd-authorization: Bearer <token>`;
- a `header` whose value is a kept name, left out until the name has a value;
- the `csrf` line reads the page of the session's CSRF token after each sign-in, or before it,
  and `{csrf}` sends the token;
- a `multipart` body on `login`, `firstuser` and `setup` lines.

A recorded `Idempotency-Key` becomes the retry lines of M566. With hydo-drive's new build
(`HYDO_DRIVE_BIN`), Navidrome and Trilium ran from their recordings with no hand edit. Each run
without faults passed, `disk=none | run C=20` lost acknowledged writes as before, and 7 and 6 of
20 seeds found the same losses. The pinned hydo-drive of the epoch 11 refuses the new lines, and
the epoch 12's re-pin (M578, `f72e324a…`) reads them. The details are in `docs/HISTORY.md` Milestone 575; open item
330 has what stays.

## Fixes from onboardings and trials

**A user's onboarding with 0.4.0 on the Mac (M316, tentative number).** Five fixes, released in
0.4.1, each its own commit; none moves a recorded value, and the epoch stays 4:
- `hydo.yaml` reads YAML anchors, aliases and `<<` merge keys, and drops top-level `x-` keys
  (MANIFEST.md "YAML subset").
- An image's FIFOs are FIFOs in the service's root; device nodes stay left out. No recorded
  image has a FIFO.
- `emulators:` works with `network: bridge`: the service gets `addr:` (a format-1 addition, or
  the first free 10.89.1.x) and listens on 0.0.0.0, and a `root.text` `/etc/hosts` gets the
  names.
- A service that its environment stopped in a recovery boot keeps its verdict. When its log
  has `Permission denied` and no damaged file, the diagnosis says that the run shows no lost data.
- MANIFEST.md no longer says that `hydo compose` passes `--no-addr` on a Mac. The explorer's
  memory warning on the Mac and KVM no longer counts the image beside the guest's RAM.

The user's tmpfs that was missing in a recovery boot was not reproduced then. Milestone 317 fixes
the race that hid it, at the fingerprint epoch 5.

**Three gaps of a user's onboarding with 0.4.0 (M324, tentative number).** Each fix is its own
commit; none moves a recorded value:
- `hydo compose` writes `root.share_images: true` for services of one image, with a comment of
  what it does (commented out from M324 to M331, open item 147).
  `hydo build` estimates each image's unpacked size from its layers, also with `--check`. It
  warns when the roots exceed half of `guest.ram_mib` on the Mac. On hvx it warns when the root
  and the data disk exceed 4096 MiB (MANIFEST.md, "Limits of v1").
- `report.md` and `hydo report` print, for each problem, the `hydo run` command that makes its
  run directory, `runs/seed-<n>` of the exploration's folder.
  `hydo inspect diagnose <explore dir> --problem N` reads that folder, the explorer's replay, or
  the exploration's own transcripts, and `--run` makes the folder (`hydo guide inspect`).
- The clock audit leaves out test code inside source files. It ranks first the code of the
  Cargo and Go programs that the manifest's services run. Its schedules name the one service
  that runs a place (`hydo guide faults`).

**Small fixes from a user's second onboarding round (M328, tentative number).** Each fix is its
own commit; none moves a recorded value:
- `hydo explore` exits with status 5 when it stops before it runs a schedule. Such a stop is a
  refusal for memory, a missing image, options that do not go together, or a failed engine.
  With `--json` it prints one JSON line with the reason (`hydo guide workflow`).
- `hydo inspect stop --all` stops every session of the user. A refusal of `hydo run` or
  `hydo explore` for memory names each session with its memory and age. A session ends after
  300 s without a call (900 before). `hydo inspect start` gives the id also at `.id`.
- The second one-shot `hydo inspect` call on one run folder within 10 minutes prints a hint to
  start a session.
- A failure without a power cut and with the safe settings has a class named for its fault
  families (`process`, `network+clock`, `no-fault`), not `durable-defaults`. The explorer still
  shrinks one failure per signature among them, as before.
- `hydo save`'s note on `W=@<key> (unconfirmed)` says what it means and how to confirm it.
- A boot whose kernel could not unpack the initramfs ends with its own ERROR, with the root's
  size and `guest.ram_mib`.
- A run that uses up the engine's exit budget names the check or the workload steps that ran.
  An `eventually_` check that failed 3 tries or more gives its violation instead (`hydo guide
  checks`, "The exit budget").

**Seven gaps of the Kvrocks onboarding (M355, tentative number).** Each fix is its own commit;
none moves a recorded value:
- A reaction that never fires leaves a note that no hash covers, and the run gets the warning
  `the reaction <token> never fired: ...` in `result.json`, `hydo run` and `hydo report`. An
  exploration counts such runs (`unfired_reactions`, a results addition) apart from the passes
  that checked nothing.
- With `--reactive-at` a seed is one cell of the grid, as Milestone 345 defined it: `--seeds 1-3`
  runs three cells. The guide, MANIFEST.md, `--help` and the explorer's first lines say so, and
  seeds that are not whole rounds of the grid are named.
- The clock audit reads a C++ project's own wrapper of the clock (namespaces, template
  arguments, `duration_cast` of `system_clock::now()`). It names Kvrocks's finding 2 place
  (`replication.cc:670`) among 22 functions; Valkey, Temporal, River, and Garage keep their
  reports byte for byte.
- `hydo rules scan --kind writes` reads the command tables of Redis-compatible servers in C and
  C++, by their shape, as routes `CMD <NAME>`: 142 write commands of Kvrocks, each with its
  handler. M344's six projects and Garage keep their reports byte for byte.
- The diagnosis of `ERROR <svc> restart failed (after its power loss)` names the service and
  quotes its log, as after a whole-guest cut.
- A regression file's `# params: k=v` (a format-1 addition, `params:` in `test.regressions`)
  names the build parameters it needs. `hydo build` checks the names and warns of other values,
  and `hydo repro --regressions` replays it only on an image built with them and prints `SKIP`
  with the build command otherwise.
- The reaction `powerloss-<svc>` (a format-1 addition) is one service's power loss at an event,
  as `L=` makes it before a step; `--react-actions powerloss` aims a grid at it.

The proofs ran on the Mac engine; the details are in `docs/HISTORY.md` Milestone 355 (open item
180).

**The features of `main` since 0.5.0 on hvx and KVM (M358, tentative number).** hvx and KVM (run
45612798752, Intel and AMD hosts) ran the features that had run on the Mac engine only. They used
this tree's programs over the 0.5.0 release's guest files. Each held, with one fingerprint over two
runs per engine and host:
- the epoch-6 Redis quickstart's `C=12` (the list's values), with the first boot's outcomes in
  the recovery boot;
- `PATH` in every command, which a Go program used to run `hydo-oci`;
- on hvx, `ERROR agent lines full check` after 35 s, where the 0.5.0 engine waited 900 s;
- `durable: true` of the s3 emulator at `C=`, `A=s3.acked` and (on hvx) `cf=` cuts, and 8 to 13
  lost writes without it;
- the note of a reaction that never fired, `powerloss-<svc>`, `# params:` with `hydo repro
  --regressions`, and the diagnosis after one service's power loss;
- Meilisearch's `acked_outcome`, its `HYDO-CMD-OUT` notes and command logs, and the refusals.

The aimed grid at Meilisearch's index deletion found nothing in the default 0 to 50 ms on hvx.
It found the deletion that runs twice at 112 to 116 ms (`kill`) and the creation that runs twice
from 192 ms (`kill-now`). On KVM the creation ran twice at 4 to 8 ms (`kill-now`) and 10 to 11
ms (`kill`). No first run counted as a vacuous pass. One fix: a hydo built in a checkout started
the release's `hydo-hvx` under sudo; it now takes the one built next to it. The details are in
`docs/HISTORY.md` Milestone 358 (open item 182).

**The frictions of the 0.6.0 trial (M360, tentative number).** Nine fixes for what the trial of
M359 ranked, each its own commit; none moves a recorded value:
- A named group of a messages check has to receive every message it received, also one sent
  before its first receive. When no message can be judged, the ERROR names the cause and the
  `sub ... from=start` record to write, and a held `no-loss` names the messages it did not judge.
- With a `lease`, `no-loss` counts a received message that no acknowledgement accepted and that
  never came back after its lease as lost; an `info` acknowledgement leaves it undecided.
- `hydo save` writes `# params: name=value` for an image built with `--set`, and gives a second
  finding of one filename the next free name (`<name>-2.schedule`).
- A problem of the class `process` shows its minimal schedule as its command and its steps.
- The property table reads a host check's violation records longer than 1,023 bytes.
- `hydo stats A B` is refused with one line, and a reaction's `powerloss-<svc>` counts as a power
  loss of that service.
- A build in a target folder outside the checkout (`CARGO_TARGET_DIR`) is the checkout's build,
  so `HYDO_RELEASE_DIR` works for it.
- `hydo ci run` reports a regression of other build parameters as left out, in its counts,
  `report.md` and `junit.xml`.
- `hydo explore --reactive` draws `powerloss-<svc>` for a service with `storage:`, from a stream
  of its own.

The proofs ran on the Mac engine with the trial's NSQ project and in the tests; the details are
in `docs/HISTORY.md` Milestone 360 (open item 183).

**The guide's topics and the trial's smaller frictions (M363, tentative number).** Each its own
commit; none moves a recorded value:
- The test `hydo-agents::guide_topics` fails when a topic of `hydo guide --list` prints nothing
  or less than three quarters of its size in `tests/guide-sizes.txt` (`HYDO_BLESS=1` records it).
- `hydo compose` gives a volume its `data.dirs` folder only when its mount was added. The
  workload's placeholder names a service with a port that depends on the first one, if any,
  so NSQ's import names `nsqd`, not `nsqlookupd`.
- The clock audit names the one service that runs a place when hydo.yaml has no database.
- The Go SDK's `hydohist` has `Drained`, in files of the public module only.
- `hydo inspect diagnose --text` prints lines, and `acked-outcome` names no `(no error code)`.
- The report keeps a project's own spelling of its name from its README (`NSQ`).
- A problem names the faults written after a long `W=` word in its command.
- `hydo save` writes `# params:` with the defaults too when the manifest has `params:`.

The details are in `docs/HISTORY.md` Milestone 363 (open item 183).

**The gaps of the NSQ and SeaweedFS onboardings (M367, tentative number).** Each fix its own
commit; none moves a recorded value:
- `hydo build` and `--check` count the services' own file systems (`storage.size_mib`) on the
  disk beside `data.size_mib`, and refuse before any image is unpacked when the known parts pass
  the 4,096 MiB an engine maps.
- A stop of `hydo explore` by SIGINT or SIGTERM stops its engines. Each gets SIGTERM through
  `sudo`, then a kill, a root engine with `sudo -n kill`. No run counts as failed by the stop. While engines
  run, the exploration's folder has `engines.txt` with each engine's pid (`hydo guide workflow`,
  "Stop an exploration and its engines").
- `hydo save` keeps one regression per class and finding, as the configurations table counts.
- `hydo rules scan --kind writes` reads gorilla/mux chains with the matchers first, their
  queries and headers, and a handler that switches on the request's method (SeaweedFS's S3
  router and filer).
- A passing run's verdict names the first check that judged something.
- `hydo stats` counts the `disk=cut` of a power cut as part of the cut when `faults:` has `cut`.
- A failed check's run keeps every service's log, and the log before its last restart, in
  `logs/` (the diagnosis replay).
- `hydo inspect exec --service` of an image service runs inside its root (`--guest-root` keeps
  the guest's).
- The guide names the FIPS limit of Go and where a `sub ... from=start` record has no effect,
  and `hydo compose` warns when services of one image share its first `EXPOSE`.

The details are in `docs/HISTORY.md` Milestone 367 (open items 184 and 186).

**The gaps of the Typesense and Pulsar onboardings (M368, tentative number).** Each fix its own
commit; none moves a recorded value:
- hvx keeps 64 KiB of a VM's console. A run that fills it now ends its console with a
  `HYDO-CONSOLE-CUT` line, and `hydo run`, `result.json`, `hydo report` and an exploration warn.
  A messages claim that the missing records break is an ERROR that names the cut, not a loss.
  Before, the engine waited for a count past the buffer, which the module never gives.
- A history record's process token `<process>#<op>` names one operation of a process. So a
  client may have several in flight; the messages claims that compare processes take the part
  before `#` (the Rust SDK's `op_proc`).
- A group's `primary:` command is asked 30 times a second apart, enough for an election after a
  kill of the primary, and its ERROR names the likely cause.
- After its rounds the shrinker tries to leave out each storage fault (`G=`, `L=`, a block
  fault), so the minimal schedule's class names only the faults the failure needs. A reaction's
  delay shrinks towards `+0` only while the failing check's first line of output stays the same
  (open item 184's guard).
- `hydo rules scan --kind writes` reads C and C++ registrations such as Typesense's
  `server->post("/collections", post_create_collection)`.
- Of several images in one folder, `hydo run` and its kin take the one built from `hydo.yaml`,
  else the newest, and say which.
- `hydo compose` says nothing of an `ipv4_address` that the service keeps.

The details are in `docs/HISTORY.md` Milestone 368 (open items 181, 184 and 188).

**The gaps of the rqlite, RabbitMQ and Garnet onboardings (M374, tentative number).** Each fix
its own commit; none moves a recorded value:
- A `checks/list_append_*` or `linearizable_*` file beside a `checks:` section of `hydo.yaml` is
  declared and judged; before, the controller dropped it without a word.
- `groups[].restart: together` (a format-1 addition) starts a group's killed members at once and
  checks each one's readiness after all are started, at the end of a `K=` and in the heal.
- `groups[].links: all` (a format-1 addition) lets the explorer cut the links between the
  members with `network: bridge`. `hydo compose` writes such a group for the services of one
  image and one command, and says so.
- The diagnosis counts a SIGKILL that hydo sent from the guest (a `kill-now-` reaction's relay)
  as hydo's, not the out-of-memory killer's.
- `hydo guide messages` names the Go SDK's v0.7.0 for `Drained` and gives the order of a run's
  end; a messages check without `final:` takes another messages check's drain.
- `T=<step>:+<secs>` is `T=<step>:<secs>`, and prints so.
- `hydo build` and `--check` warn when an image's non-root user cannot write its own `storage:`
  file system, and name the `chown`.
- The image input key (`hydo explore --configs`, `hydo ci`) reads no build folder, run or
  exploration of the `hydo/` folder.

The details are in `docs/HISTORY.md` Milestone 374 (open items 97, 147, 157, 189, 191 and 192).

**Three fixes that ten onboardings asked for (M407, tentative number).** Each fix is its own
commit; none moves a recorded value:
- `hydo compose` gives a service without `ports:` the port that the project names, before the
  image's first `EXPOSE`. It looks at four places in order:
  - the port that a service of the same image and command publishes;
  - the `<name>:<port>` that other services use;
  - the `EXPOSE` ports that the service's command, environment or mounted files name;
  - its healthcheck.

   Of 117 imported
  services whose example has a hand-written `port:`, 112 match it now, and 81 did before.
- `hydo build` and `--check` size the whole x86_64 disk as the build does before anything is
  unpacked. The disk is the 1 MiB partition table, the root with hydo's own files, the data disk
  and the own file systems. A disk larger than the 4,096 MiB that hvx maps is refused, with each part's size.
- A fault aimed at `<group>.primary` while the group has no primary hits no service, and the run
  goes on to its checks. Its ERROR is the verdict only when the checks hold; a power cut still
  ends the run with it.
- The Linux release's message for a store path still in `guest/store.tar` names `hydo setup`.

The details are in `docs/HISTORY.md` Milestone 407.

**Two gaps of the n8n onboarding (M413, tentative number).** Each fix is its own commit:
- `hydo build` reads zstd-compressed layers as it reads gzip ones, with the pure-Rust decoder
  `ruzstd` 0.7.3 (MIT), so the static Linux release needs no C library. A layer may hold several
  frames and skippable frames. `--check` counts a zstd layer by decoding it. The image of
  `n8nio/n8n:2.49.9`, which has five zstd layers, gives the same disk byte for byte as the same
  image made plain first.
- A service's `restart:` policy is in force while hydo starts it again after a fault. The heal's
  restart pass restarts a process that ends during its `ready:` check in place, as the boot
  does. A restart before a step (`K=`, `L=`, `G=`) leaves such a process to the service's
  supervisor, which starts it again after Docker's delays while the steps go on. A plan without
  a policy gives the same commands as before.

The reference is MANIFEST.md, sections "Services from a Docker/OCI image" and "Restart
policies"; the details are in `docs/HISTORY.md` Milestone 413.

**Four gaps of the Kafka and Mattermost onboardings (M420, tentative number).**
- A group's member whose restart fails alone, while other members of its group are down, is
  stopped, and the members that are down start together. This holds before a step and in the
  heal's restart pass. `hydo guide faults` names `restart: together`, which starts them so at
  once.
- An hvx engine line with `(os error 12)` turns the next harness error into the verdict `ERROR
  host out of memory (...)`. The explorer runs such a schedule twice more (`HYDO_HOST_RETRY_S`,
  default 60 s) and then counts it as not run (class `not-run`). The diagnosis names the cause.
- A thread that writes to an engine blocks SIGPIPE, so an engine that ended no longer ends an
  exploration with exit status 141.
- Every run keeps each composed command's output in `commands/<entry>-<command>.log`, the last
  16 KiB of each, from the reads the host made anyway.

The details are in `docs/HISTORY.md` Milestone 420.

**What the Lago onboarding lacked (M225).** Six additions, each a format-1 or results addition
that changes nothing for a manifest without it:

- An `eventually` check with `after: commands` (`# hydo: after=commands`) counts from the end of
  the `eventually` commands, which then run before it.
- `test.first_records: true` keeps the `first` commands' `$HYDO_ACKED` and `$HYDO_OUTCOMES` lines
  in the run.
- A failing check's lines before its last one go into a `HYDO-CHECK-OUT` console note, which no
  fingerprint covers. They reach `result.json` (`findings[].details.output`), `hydo report` and
  `report.md`.
- `hydo explore --shrink-causes N` shrinks several failures of one signature with other fault
  kinds (`Shrink.fault_kinds`).
- `services[].job: true` keeps the explorer's faults off a one-shot job; `hydo compose` writes it.
- `T=<at>:@<point>` sets the clock to a time of day or a calendar boundary (`@:10-2s`,
  `@month+10m`, UTC), and `clock_points:` lets the explorer draw such steps.

The references are four sections of MANIFEST.md (Liveness, Command kinds, One-shot jobs, and
Clock steps to a time) and `hydo guide checks`, `composer` and `faults`.

**What an onboarding of a project's own binaries lacked (M239).** An agent onboarded a user's
own system, built from source, on a Mac with 0.3.1 and named its friction. The fixes, none of which moves a
recorded value:

- `ready: tcp:<port>` (or `tcp:<host>:<port>`), a format-1 addition: a connect check, run as
  `nc -z -w 2 <addr> <port>` with the guest's busybox (`hydo_manifest::ready_command`).
- A failed run's diagnosis replay writes the last 64 KiB of each service's log, without color
  codes, to `<run>/logs/<service>.log`. The `hydo: diagnosis:` line quotes whole last lines and
  names the file.
- `hydo run --memory` prints each service's peak memory at the run's end, read by one more replay.
- `hydo run`'s refusal for memory names the running `hydo inspect` sessions, and `hydo inspect
  start` says that its session holds the guest's memory.
- `hydo build --check` warns about missing `root.files` sources.
- From the Valkey onboarding:
  - `hydo report --details <run dir>` prints what each check said the last time it held;
  - the property table tags a project's check `[the project's own check]`;
  - the lock file names `hydo compose`;
  - the commit advice comes only in a git repository;
  - `hydo setup` says so before it moves `~/.hydo/bin/hydo` to another version.
- The guide has the topic `minimum-path`, the static musl recipe for Rust on a Mac, and the
  messages records' value rules. The skill (2.0.1) finds an installed hydo that is not on `PATH`.

The details are in `docs/HISTORY.md` Milestone 239.

**What a user's first explorations of a message queue taught (M240).** Three of four failed
explorations came from the plan, and the guides now say how to avoid each:

- `hydo guide messages`, "Write the drain": the drain outlasts every lease and the system's
  recovery after a power cut, retries on errors, and fits inside `workload.timeout`, which
  bounds every `final:` read-back. The guide has a shell drain to copy.
- An `eventually_` command runs once and retries by itself; hydo polls an `eventually_` check
  (`hydo guide composer`, `checks`, and the skill's step 3).
- A system that measures leases or timeouts on the wall clock fails under a backward clock step.
  That is a bug of the system: keep the finding and keep `clock` in `faults:` (`hydo guide
  faults` and `messages`). `guest.clock_after_cut` is for systems that record leases too.

The report shows a long clock step also in hours and minutes. The skill is 2.0.2. Nothing
recorded moved. The details are in `docs/HISTORY.md` Milestone 240.

**Format-1 additions of M202.** `services[].start_after: started` starts a cluster's members
before their readiness checks run. `services[].logs` names a service's own log files for the
diagnosis and `hydo inspect logs`. `root.fix_pyc` makes Python's bytecode caches match the image's
fixed file time; it is on by default since the fingerprint epoch 2 (M204), and `false` turns it
off. With `guest.clock_after_cut`, a `cf=` cut now carries the first
boot's clock too. `hydo init` and `hydo compose` write `guest.clock_start` as the day they ran
(`HYDO_INIT_CLOCK_START`). Details: `docs/HISTORY.md` Milestone 202. Since M204 `hydo compose`
writes `start_after: started` for Compose's short form of `depends_on` too (Compose's meaning,
`service_started`), and it prints how each service starts and why. A service's `restart:` policy
is in force from its start: a process that ends during its readiness check is started again.

**0.5.0's features on more engines (M341, tentative number).** hvx and KVM (a one-off workflow
on GitHub's runners) ran, with the published 0.5.0, the features that had run on one engine only,
and each held:
- `stats.json` and `hydo stats` of the Redis example's exploration, and the merge of two shards,
  which gave the curve, the runs and the faults drawn of one exploration;
- the repeats (9 of 82 runs answered, the same records with `--rerun-repeats`) and the shrinks of
  `ERROR redis restart failed` and `ERROR restart after the faults`;
- the shrinks of `TIMEOUT workload` on hvx, which is the engine's wall limit
  (`HVX_EXPLORE_WALL_SECS`, 900 s), so each candidate that keeps the error runs that long, and of
  KVM's `exit budget exhausted`;
- the recursive `/sys` bind of an image service (`redis-oci/hydo-sys.yaml`);
- the s3 proxy's request shapes and conditional routes (`checkout/hydo-s3.yaml`), also on the
  Mac engine;
- on KVM, web-shop's filmstrip, its copy before a power cut, and `browser.read_back`.

A run that passed its engine's limit has the fingerprint `0000000000000000`, and `report.md` and
the web page now say that its confirmations repeat the verdict only. `hydo guide faults` no longer says that `hydo
explore --schedule` shrinks. The Mac engine did not run the walks: the build of a `browser:`
image needs about 7 GB of free disk, which this Mac did not have. KVM ran Vikunja's
read-back too, and its power cut `C=5` lost no task, where hvx's lost three. The details are in
`docs/HISTORY.md` Milestone 341.

**The fixes of the 0.4.0 trial (M301, tentative number).** What hydo tells a user is true again
where M297's trial found it false (`docs/design/0.4.0-user-trial.md`, "After the fixes of M301"):

- A busy element of a page ends with its document (a `doc` event of `hook.cjs`), so a walk that
  goes back while a page loads is no stuck spinner. The trial's walk problem 1 was such a false
  finding. A recording replay whose run did not fail says so in `hydo explore`'s line, and
  `hydo report` and its page show and link each problem's `replays/rec-<k>/`.
- Every user-facing place names a workload step by the schedule's number, from 0 (`@3-4` is
  "during step 3"); a count stays a count ("after 12 steps").
- `hydo ci page`'s headline counts the open findings of every line and names them, and each run
  shows its start, `ci-run.json`'s `started` (a results addition).
- `hydo explore`'s first line lists the kinds its options draw, and the class `test-failed`
  speaks of the schedule's faults when it has some.
- `hydo setup` names a pinned guest file that a release lacks and does not call the release
  damaged. `HYDO_RELEASE_DIR` gives a hydo built in a checkout a release tree of its own.
- An exploration prints a progress line every 30 s. `hydo fuzz --vm --help` is the VM's help, and
  no guide topic names a milestone.

**Five gaps of recent onboardings (M348, tentative number).** Each fix is its own commit; none
moves a recorded value:
- `guest.path: true` (a format-1 addition) gives every command that hydo starts `PATH`, so a
  program that a workload command starts finds `hydo-oci` by name. The variable is in guest RAM,
  so an absent key means off up to the fingerprint epoch 5 and on from epoch 6, which M353 made
  (`hydo_image::EpochDefaults::command_path`).
- A composed command that fails leaves its last lines in `one.log`: a `HYDO-CMD-OUT` note, or for
  a violation the `HYDO-CHECK-OUT` note of `compose.<id>.no_violation`, which `result.json`
  keeps. The diagnosis replay writes the workload's output to `logs/workload.log` and
  `logs/command.<id>.log`.
- On hvx a boot whose agent lines pass 16 MiB ends at once with `ERROR agent lines full
  <phase>`, which names the error-log scan, instead of waiting for its wall limit.
- `hydo explore` refuses an option whose first 64 schedules are the same without it, with the
  exit status 5. `--new-faults` with `--strategy process` or `swarm-pos` gets a warning only.

The references are `hydo guide inspect`, `hydo guide error-logs`, `hydo guide workflow` and the
section "Services from a Docker/OCI image" of MANIFEST.md; the details are in `docs/HISTORY.md`
Milestone 348.

**Gaps of the ScyllaDB and Outline onboardings (M422, tentative number).** Four fixes from
campaign E (M417). No recorded value moves, and the epoch stays 7:
- A reaction's power cut (`A=<event>+<ms>:cut`) in a composed plan comes when it is due. Since
  M139 the composer's wait for its round did not watch the reaction, so the cut came after the
  composition's last round. The main sequence now freezes the composition's running commands
  with the services. Only composed schedules with a reaction `:cut` change, and no recorded
  value has one.
- A service that dies of SIGILL is named with the guest's CPU. At `guest.cpu: v2` the diagnosis
  says to set `v3`. At `v3` it names the features that no level of hvx or KVM lists (AVX-512,
  PCLMULQDQ, AES-NI, RDRAND, RDSEED, ADX). A program's own CPU check that names a missing feature gets the same words.
- A service's own file system (`storage: {dir:, size_mib:}`) has an empty root: hydo-build
  removes `lost+found` from the new ext4 image, as debugfs's `rmdir` would, so the Linux and Mac
  builds give the same bytes. Redis 8's entrypoint then takes the directory without a `setup:`.
  No recorded image has such a file system.
- `hydo guide workflow` says how to replay a finding of an older client: build that client
  again, which writes only the client partition.

The details are in `docs/HISTORY.md` Milestone 422; open item 223 has what is left.

**Gaps of the Immich and Paperless-ngx onboardings (M424, tentative number).** Seven gaps of
campaign F (M423, open item 225). The epoch stays 7:
- A graceful stop (`K=<svc>@<at>+<down>:term`, `term-<svc>`) sends SIGTERM to the service's main
  process only, as `docker stop` does, and kills the rest of its session when it has ended.
  Runs with a graceful stop send other commands, so their values can move (open item 105).
- `hydo build --check` warns about four traps of image services. It names the keys of a
  top-level `env:` that a service lacks, and a service without `/dev/shm`. It names a folder
  that an image declares as a volume or makes writable for all, outside the mounts. It names a
  PostgreSQL storage smaller than `max_wal_size`. It refuses a storage under 40 MiB, which mke2fs refused late in the build.
- An image service's own `/dev/shm` of 64 MiB comes from its `mounts:`. The launcher gives one
  by default from the fingerprint epoch 8 (`oci_dev_shm`).
- A run's `commands/` folder also keeps the output of the `eventually_` and `finally_`
  commands, each check's last output, and a failing `first_` command's output.
- `hydo repro --regressions` names each `regressions/*.schedule` that the image's saved
  regressions lack.
- `hydo guide services` says how to split an image whose supervisor must be process 1.

The details are in `docs/HISTORY.md` Milestone 424; open item 226 has what is left.

**Gaps of the Plausible and authentik onboardings (M428, tentative number).** Four gaps of
campaign H (open item 228). The epoch stays 7:
- `own_parent: true` starts an image service's program under a parent process of its own, as
  the service's user. The parent ignores the signals a program sends its parent and passes
  SIGTERM, SIGINT, and SIGQUIT on. gunicorn in authentik then runs unchanged. It is the default
  from the fingerprint epoch 8 (`oci_own_parent`).
- `ulimits:` sets a service's resource limits before its process starts, and `hydo compose`
  writes it from Compose's `ulimits:`. Plausible's ClickHouse gets its 262,144 open files.
- `guest.violation_logs: true` keeps the last 16 KiB of each service's log in `logs/` after a
  verdict that is not OK, also of a service that started before the run's snapshot. It is the
  default from the fingerprint epoch 8 (`violation_logs`). A run also keeps the logs that the
  error-log scan reads. From the epoch 12 (`log_head`, M558, tentative number) a longer log keeps
  its first 8 KiB too. It also keeps the lines between that name an error, which a busybox `awk`
  prints in the guest. A log that the error-log scan read whole keeps the same parts at every epoch.
- `hydo inspect logs` keeps the end of an output longer than `--max-bytes`.
- `hydo guide hazards` names AWS-LC's FIPS mode beside Go's, and the diagnosis names both FIPS
  messages and a program that may not signal its parent.

The details are in `docs/HISTORY.md` Milestone 428; open item 230 has what is left.

**Gaps of the Plane and NocoDB onboardings (M431, tentative number).** Six gaps of campaign G
(open item 227). The epoch stays 7:
- `guest.resolv_conf: true` writes `/etc/resolv.conf` with `options timeout:0 attempts:1` into
  the guest and every image service, so a name that `/etc/hosts` lacks fails at once instead of
  after musl's 5 s. It is the default from the fingerprint epoch 8 (`resolv_conf`).
- `guest.ready_as_user: true` runs a readiness check's `hydo-oci` of its own service as the
  service's user, as Docker runs a healthcheck. It is the default from the fingerprint epoch 8
  (`ready_as_user`).
- `aliases:` puts more names of a service, such as a Compose name with a hyphen, into the default
  `/etc/hosts`, and the refusal of such a name says what to write.
- A mount may take an image service's `/tmp`, and `hydo compose` keeps Compose's mounts there.
- `hydo repro --regressions` replays a regression of other build parameters on their build in
  a folder `params-...` beside the image, and names the command that makes it.
- `effects: at-most-one`, a claim of `type: messages`, breaks when the read-back counts two or
  more records of one request id (`f=<count>`).

The details are in `docs/HISTORY.md` Milestone 431; open item 233 has what is left.

**Faults of hydo itself on the Mac engine (M449, tentative number).** Four faults of hydo itself
that campaign O met (open item 246). The epoch stays 7:
- A SPIN at which the engine proved no loop ends its run, and the host does not run the
  schedule again. The Mac and KVM engines give a counter loop its own verdict words, and only
  such a run goes again in the rewind mode, with a line that says so.
- An exploration goes on when a person stops an engine with `kill <pid>`. That run counts as
  the engine's error, and a new engine takes the next schedule. On macOS the engine's input pipe
  sends no SIGPIPE (`F_SETNOSIGPIPE`), so a write to a stopped engine no longer ends `hydo`
  with exit status 141.
- A run that the engine ends keeps the end of each service's log in `logs/`, also in its boot.
  The host reads the logs from the page cache in the state of the engine's last stop. The
  diagnosis names the files, and a log with `No space left on device` names a full file
  system.
- `hydo onboard --auto` names `hydo-drive`'s stop once, as one line of words.

The details are in `docs/HISTORY.md` Milestone 449; open item 250 has what is left.

**A user's onboarding with 0.13.1 on the Mac (M485, tentative number).** Fixes from a 16-service
system with MySQL, Kafka, and Rust services. None moves a recorded value; the epoch stays 8:
- `hydo update` reads the plugin's installed version back and reports an install that the
  marketplace left below the release (section "One command updates everything").
- `hydo build --check` names known large parts of an image that a server does not run, with
  their size and the `drop:` entry that leaves them out (`hydo_build::unused::PARTS`: MySQL
  Shell, C headers, documentation). MySQL Shell is 491 MiB of the 787 MiB tree of `mysql:8.4`.
- `hydo guide services` says how to seed a database whose first start is heavy: a derived
  image with the data folder initialized under a path that is not a volume, mounted with
  `copy_up`. MySQL 8.4 reached its workload after a tenth of the VM exits, and the run took 51 s
  instead of 63 s.
- `hydo run --memory` suggests a `guest.ram_mib`: the guest's use at the run's end, the peaks,
  the kernel's part, room, and on the Mac the root's unpacking at boot. A run of MySQL took 36 s
  at 1,024 MiB and 50 s to 54 s at 3,072 MiB on the Mac engine.
- Since M487 (tentative number) every run's resource account reads `MemTotal` and `MemAvailable`
  from the guest's memory at each stop (`resources.json`, `memory`), without a replay. `hydo run`
  and the end of `hydo explore` print the suggestion when the guest used far less than
  `guest.ram_mib`, and on the Mac how many workers the smaller size allows. `hydo onboard
  --auto` lowers `guest.ram_mib` of a manifest it imported itself, once, before any fingerprint
  is recorded.
- `hydo guide manifest` lists what an image service's process gets from hydo: the run's
  `HYDO_*` variables, `/tmp/hydo` and `/data`, besides the image's environment.

The details are in `docs/HISTORY.md` Milestone 485; open item 281 has what is left.

**The guest's host name and stale images from the local Docker (M482, tentative number).** Two
gaps of a user's onboarding of a 16-service system with MySQL, Kafka, and Rust services on the Mac.
The epoch stays 8:
- The guest's host name is `hvm` on the Mac engine and `(none)` on hvx and KVM, and `/etc/hosts`
  did not name it. Kafka's broker stopped with `java.net.UnknownHostException: hvm` for a
  listener without an address. `hydo compose` and `hydo k8s` now write `127.0.1.1 hvm (none)`
  into the manifest's `/etc/hosts`.
- `guest.hosts_own_name: true` adds `127.0.1.1 <host name>` to the `/etc/hosts` that hydo writes.
  It is the default from the fingerprint epoch 9 (`hosts_own_name`).
- `hydo build --check` warns when the manifest's own `/etc/hosts` lacks the host name. The
  diagnosis names a failed lookup of the guest's own host name (Java, glibc, musl, Go, Node,
  Erlang and sudo texts) and the line to add.
- fetch-images.sh compares an image file saved with `--from-docker` with the local Docker's image
  under the name, saves it again when it changed, and stops at the pin until
  `HYDO_ACCEPT_REBUILD=1`. `hydo build` warns about such a file with the command that saves it.

The details are in `docs/HISTORY.md` Milestone 482; open item 285 has what is left.

**Each service's own host name, and changed sources of Compose builds (M488, tentative number).**
The epoch stays 8:
- With `network: bridge` and `guest.service_hostnames: true`, each service runs in a UTS namespace
  of its own. Its host name is its `hostname:`, else its name, at its own address in `/etc/hosts`,
  as Docker gives each container one. Without `hostname:`, a manifest's own `/etc/hosts` gives
  the name: the service's name when the line of its address has it, else the line's first name
  (M492). Before, every service had the guest's one host name, and
  each broker of a three-broker Kafka cluster advertised the same name at a loopback address. It
  is the default from the fingerprint epoch 9 (`service_hostnames`). `network: loopback` keeps
  one host name.
- `hydo compose` writes `hostname:` from Compose's `hostname:` or from a Compose name that is not
  the hydo name. `hydo build --check` warns when a manifest's own `/etc/hosts` does not name a
  service's host name at its address.
- fetch-images.sh builds the image of a Compose `build:` service again when its file is there, and
  keeps the file when Docker's cache gives the same image. Another image is saved and stops at the
  pin until `HYDO_ACCEPT_REBUILD=1`. `hydo build` warns when the local Docker's image under the
  tag changed, or a file of the build context is newer than the image file, with the command.

The details are in `docs/HISTORY.md` Milestone 488; open item 285 has what is left.

**Four false results of bug campaign T (M521, tentative number).** Nothing recorded moves at the
epoch 9:
- A power cut carries each line of `$HYDO_ACKED` into the recovery boot as the workload wrote it.
  Before, a line of several words (`post 1 0`) became one word per line, and a check that reads
  whole lines found no acknowledged write. A file of one word per line gives the same ids, report
  lines and transcript as before.
- The workload's commands of `hydo-drive` write the kept names of `keep` lines into the run's
  `$HYDO_OUTCOMES`, so a power cut carries them without `test.first_records`. The new
  `hydo-drive` build is pinned at the 0.15.0 release commit.
- `fetch-images.sh` says what to do when this machine's Docker does not hold an image that `hydo
  compose --from-docker` saved: pull it, or build it from its Dockerfile. It names the folder's
  Dockerfiles and the `build:` key. `hydo compose --from-docker` warns when the folder has a
  Dockerfile.
- `hydo explore` warns, before the runs and after the first runs, when `faults:` lists pauses,
  clock jumps or one-way faults that the strategy draws only with `--new-faults`. The default
  stays, so that recorded explorations keep their schedules.

The details are in `docs/HISTORY.md` Milestone 521.

**Two gaps of bug campaign U (M535, tentative number).** Nothing recorded moves at the epoch 9:

- `hydo compose` expands `${VAR}` and its other forms in a value of the project's `.env`, as
  Docker Compose does. A value takes the preceding lines, and the shell's variables only with
  `--use-env`. A value in single quotes stays as written, and `$$` and `\$` in double quotes are
  a `$`. Novu's `.env.example` builds `MONGO_URL` from two preceding lines; before, the services
  got the text `${MONGO_INITDB_ROOT_USERNAME}`. A service's `env_file` keeps a value in single
  quotes as written too.
- `hydo build` on Linux takes the disk limit of the engine that `hydo run` takes on the machine.
  That is the engine of `HYDO_BACKEND` when it is set. Else it is hvx when its device is there,
  else KVM when `/dev/kvm` is open to the user. So a KVM host without the hvx module builds a disk of up to 32,768 MiB without
  `HYDO_BACKEND=kvm`. A build for hvx keeps the limit of its module (`disk_max_mib`).

The Novu example (`hydo/onboard/examples/novu`) is campaign U's. The details are in
`docs/HISTORY.md` Milestone 535.

**Three problems of bug campaign Y (M552, tentative number).** Nothing recorded moves at the epoch
10. M553 raised `EPOCH` to 11:

- From the fingerprint epoch 11 hydo's `/etc/resolv.conf` names `nameserver 127.0.0.11`, Docker's
  address of its DNS server, before its options (`resolv_nameserver`). Nothing answers there, so
  a name that `/etc/hosts` lacks still fails at once in glibc, musl, and Go. PgBouncer's libevent
  resolver stopped at its start without a nameserver in Svix's Compose setup.
- A `client.files` entry takes the place of a busybox applet's link in the guest's `/bin`, such as
  `/bin/svc`. A real conflict names the `root.text` or `root.files` entry, or hydo's own files.
- `--auto` sends the authentication that the Compose environment sets: a mode variable
  (`*_AUTH_MODE`), a pair whose names say `BASIC`, or the app's own token. It switches a
  resource once between a `login` line and basic authentication when the app answers that one
  of them is off. A create's answer without an id gives the field that the read's parameter
  names (Dagu's `name` for `{fileName}`).
  Dagu's `--auto` run passed with a resource that writes through its API with basic
  authentication, on a KVM runner.

The details are in `docs/HISTORY.md` Milestone 552; open item 315 has what stays open.

**Two problems of bug campaign Y and open item 316 (M555, tentative number).** Nothing recorded
moves at the epoch 10 or 11:

- A messages check's `effects: at-most-one` holds vacuously when no send was acknowledged and the
  read-back reported none of the ids (section "Messaging checks"). Dagu's seed 23 is OK, with the
  same fingerprint `d2e744461b82d51d`, where it was an ERROR.
- `hydo onboard --auto` gives its run without faults `--run-limit 900`. When that run ends with a
  busy guest (an exit budget, a SPIN, a phase's host time), `--auto` reads the run's directory
  first (`hydo-cli/src/busyrun.rs`). Take a service whose kept log is one line repeated, while
  nothing names memory. `--auto` then stops with the line, the log's size, the error scan's read
  of that log, and the service's `start_after: started`. Guest RAM is raised only when memory is
  named or no loop is seen. On a KVM runner campaign Y's BullMQ app ended `TIMEOUT check` after
  979 s, and `--auto` named the workers' loop after 1,026 s in all. Before, it ran 4,046 s, doubled
  the RAM, and named no cause.
- The diagnosis of a service that refused a file in the recovery boot after a power cut reads
  the file's end in a replay. Zero bytes there are the first likely cause: real ext4's
  `data=ordered` leaves them too (Milestone 554, redis/redis#5177), the verdict stands, and
  `data.mount: "rw,data=journal"` tests past it. Svix's cut `C=10` names 127 zero bytes at the end
  of Redis's 11,945-byte `appendonly.aof.1.incr.aof`, and with `rw,data=journal` the same
  schedule passes.

The details are in `docs/HISTORY.md` Milestone 555. Open item 317 has what stays.

**Five problems of bug campaign Z (M556, tentative number).** Nothing recorded moves at the epoch
11. Two defaults are on from the epoch 12:

- The diagnosis of a readiness check that did not pass names the whole wait, every check of the
  service's last start. For Pretix it says `960 s (960 tries, last status 1), in checks of 900 s
  and 60 s one after the other`: 900 s of `ready_timeout` and 60 s of `ready_while_output`.
  Before, it named the last minute only. It quotes up to three lines of the kept log
  (`logs/<service>.log`) that name the cause, by the words of an error in the environment or of a
  fatal level. A write to the read-only root names `writable: overlay` as the first likely cause.
  A known hazard is read from the whole kept log too, and `because the disk was full` names a
  full disk and `data.size_mib`.
- From the fingerprint epoch 12 (`client_fit`) the client partition is the smallest multiple of
  16 MiB whose room holds the tree after the file system's journal and inode tables. An image of
  the epoch 11 keeps the old size of 1.3 times the tree, and gets the new size only when its tree
  does not fit there. KurrentDB's 12 MiB client did not fit in 16 MiB.
- A second top-level `groups:` list merges with the first. A group with the same name or services
  takes the first one's place and keys.
- From the epoch 12 (`start_settle`) the services of a run of `start_after: started` start in
  turn, each 2 s after the one before it. From the same epoch `hydo compose` gives the nodes of one
  cluster `start_after: started`: services of one image without `depends_on` that name each other
  as hosts, next to each other in the start order. Dkron's HTTP API opens only when its three
  servers have formed their cluster. Started at one instant, they never formed it.
- `hydo compose` gives an `eventstore` or `kurrentdb` image 768 MiB of data disk and 768 MiB of
  RAM, for its chunk files of 256 MiB that it allocates whole.

The details are in `docs/HISTORY.md` Milestone 556. Open item 318 has what stays.

**Four problems of bug campaign AB (M558, tentative number).** Nothing recorded moves at the
epoch 11. One default is on from the epoch 12:

- An image service whose start starts its daemons with `service`, `systemctl`, `invoke-rc.d`, an
  init script or `apache2ctl start` needs `pid_namespace: true`. Without it systemctl sees process
  1 with another root, prints `Running in chroot, ignoring command 'start'`, and starts nothing.
  QloApps' image starts Apache so. `hydo compose` writes the key when the start that Docker runs
  has such a command. `hydo build --check` names an entrypoint script that has one, with its line,
  and `hydo onboard --auto` adds the key for that warning and for the log line. The diagnosis
  quotes the line and names the key.
- `hydo compose` lists the services that it renamed (`api_worker (Compose: api-worker)`) in one
  note at the top of `hydo.yaml` and in its output. Its messages name a renamed service so.
- From the epoch 12 (`log_head`) a failed run keeps the start of each service's log longer than
  16 KiB, and the lines between that name an error, besides its end. A log that the error-log
  scan read whole keeps the same parts at every epoch.
- The diagnosis of a failed check shows up to three lines that the check printed before the line
  that the verdict quotes, without tools' warnings. For QloApps it shows `a room is booked twice
  for the same night: room 1 on 2027-03-01: orders 4,5,1,3,2`.

The details are in `docs/HISTORY.md` Milestone 558. Open item 320 has what stays.

## Rules and audits

**Rules nobody wrote (M236, first version).** The skill proposes a project's business rules from
its own sources instead of a list per domain, and hydo validates them before the owner sees
them. `hydo rules scan [DIR]` lists the evidence with file and line. `hydo rules check
<candidates.yaml>` adds every candidate to the image's plan as a final check, without a rebuild.
It runs the workload without faults on three composition seeds and reports each rule as
`holds`, `vacuous`, `fails-clean`, `unevaluated` or `not-run`. `--mutate` shows whether a rule
catches a planted change, and `--write-checks DIR` writes the rules that hold as checks. The
reference is `hydo guide rules`, the design `docs/design/rule-suggestion.md`, the skill's step
`references/proposing-rules.md`. On Blnk, Lago, and listmonk (which hydo had never seen), 23 of
25 proposed rules held on clean runs. Two failed without faults: a wrong Blnk rule, fixed in two
steps, and a listmonk inconsistency (a blocklisting by hard bounces leaves the subscriptions
active). On the examples' saved regressions the proposed rules caught six findings. Two are
Blnk's (the overdraft bug, the lost commits) and four are Lago's (lago-api 6901, the double
invoice, the skipped billing day, the lost in-advance fees). Blnk's atomic-bulk bug was caught
only by a rule written after the miss. The proof files are in `docs/design/rule-suggestion/`.

**Promise mining (M560 and M562, tentative numbers).** `hydo rules propose [DIR]` proposes checks
from the app's own declarations, without a person. It reads the tables, keys and constraints of
`.sql` files and of the SQL inside migrations in any language. It also reads Laravel,
CodeIgniter, Rails, Knex, Kysely, Sequelize, TypeORM, and Ecto migrations, and Django,
SQLAlchemy, TypeORM, and Doctrine models. Prisma schemas, Drizzle tables, and Go structs with
GORM or xorm tags are read too. A SQL file that a migration loads is read where that migration
runs. The command also reads the code lines that compare a column and the settings that limit
open rows. Eleven rules know no domain: `not_negative`, `child_limit`, `row_limit`, `no_overlap`,
`single_choice`, `open_limit`, `file_size`, `idempotency_lock`, `group_limit` (a capacity through
a table of pairs), `pool_limit` (the bookings of a group of resources against its resources), and
`array_count` (counts in an array column). A check counts the live rows: those of the app's
partial unique index, else no soft-deleted, cancelled, draft or back-ordered row. It also leaves
out a row with the app's code of a cancelled status (Django's constants and choices, Rails'
enums). A booking rule leaves out the rows that block a resource. It also leaves out the bookings
of a thing whose capacity is more than 1.
A promise that the database enforces is not proposed. `--write` writes `hydo/promises.yaml` (the
candidates format of `hydo rules check`) and the checks of confidence medium and high as
`hydo/checks/eventually_promise_*`, each with 120 s to come true. Every proposal has a planted
change for `hydo rules check --mutate`. A check whose table or column is missing says that the
proposal does not fit and holds. `--drop ID` drops a proposal for good, and `--schema` prints
what the scan read. `hydo onboard --auto` writes the same files. The checks reach the database
through `helper_sql.conf`, the database service, or the database's own client inside an app's
service (QloApps). An app that names SQLite gets checks of its SQLite file, through a reader of
the service's image (Papra). The scan proposes 13 of the 14 hand-written checks of the EverShop,
Kimai, QloApps, Indico, OpnForm, Misskey, Zipline, Papra, Pretix, and `Easy!Appointments`
examples. Each runnable hit caught its known bug on KVM and held on the example's contrast, and
Papra's check of its SQLite file found documents with 0 bytes after power cuts. `hydo rules check
--mutate` caught the planted change of each of the 14 proposals that their runs reach. The design
and the numbers are in `docs/design/promise-mining.md`, the guide in `hydo guide rules`.

**The clock audit (M248).** `hydo rules scan --kind clock` lists the code that measures a
duration with the wall clock: a lease, a timeout, a throttle, a lag, or a delay. The audit reads
eight languages and SQL as text. A reading is followed through functions, variables, fields,
and parameters. Each place gets three clock-step schedules. The report ranks one place per function
and shows the 5 most likely; `--all` and `--json` show every place. The audit found the known lines of
Valkey, Temporal, and River at their tagged versions. On the Mac engine its schedule for Valkey
gave the fingerprint of the example's regression for valkey-io/valkey#5406. The skill (2.3.0)
runs the audit during onboarding and offers the first three places. Since M324 it leaves out
test code inside source files and ranks first the code that the services of `hydo.yaml` run.
Since M350 (tentative number) a section of its own lists a reading of the clock kept as the
order or the version of data. Garage's CopyObject is one: it takes its version's timestamp from
`now_msec()`. A place is `high` when the code compares two values of that name, and it gets
three steps back of the clock. A limit is no type name, and a plain word such as `timeout` is
read in the place's own file only. Since M382 (tentative number) it reads Erlang and Elixir, and
the bundled code of `vendor/`, `third_party/`, `deps/` and Bazel's `bazel-<name>/external/` in a
section of its own, a library's timers first. It follows a project's own clock by data flow,
cached clocks, Go's ticks and `time.Now().Add(d).UnixMilli()`, and a stored reading compared
later (the shape `rewind`). Without a place in the project's own code it gives fallback
schedules. It now names each clock finding's place that it missed in Typesense, VictoriaMetrics,
Restate, GreptimeDB, RabbitMQ, and Prometheus. The reports of Kvrocks and Garage are the same
byte for byte.
The guide is the section "Find the durations measured on the
wall clock" of `hydo guide faults`. The design and the precision numbers are in the section
"The clock audit" of `docs/design/rule-suggestion.md`.

**The write routes (M344, tentative number).** `hydo rules scan --kind writes [DIR] [--json]`
lists every route of a project's API that writes. These are the HTTP routes with POST, PUT, PATCH
and DELETE, the RPC methods whose names do not say that they read, and the OpenAPI operations. It
reads text, with the clock audit's rules for test code, and each route has its handler's file and
line. It reads these sources:

- the router code of Rust (axum, actix-web, the route tables of a macro);
- since M350 (tentative number), a Rust enumeration of endpoints, as in Garage: an `enum` whose
  variants a match on the request's method names, or that a macro's table lists after methods;
- the router code of Go (net/http, gorilla/mux, chi, gin, labstack's router, httprouter);
- the router code of JavaScript and TypeScript (express, fastify, koa, hapi, NestJS);
- the router code of Python (FastAPI, Flask, Django), and of Java and Kotlin (Spring, JAX-RS);
- `.proto` files and gRPC servers in Go and Rust;
- OpenAPI files.

It joins the prefixes of nests, groups and mounts by name, and lists a route that two places
declare once. A POST route whose name says that it reads is left out. Each route has a class
(`data`, `admin`, `session`, `runtime`), and the list is grouped by resource and ranked by class.
On the sources of Meilisearch, Iggy, Prometheus, GreptimeDB, Hatchet, and Memos it listed 14 to
99 routes. 109 of 114 sampled routes wrote. On Garage it lists 42 routes, every write of its
workload among them. Every write of the examples' RESULTS.md pages was
there, the index swap, the dump, and the snapshot among them. The skill's step that writes the
workload runs it (`hydo guide rules`, "List the routes that write"; the design and the numbers
are the section "The write routes" of `docs/design/rule-suggestion.md`; open item 175).

**The sync audit (M381, tentative number).** `hydo rules scan --kind sync [DIR] [--json] [--all]`
lists the code that can answer a write before the write is on the disk, the cause of about a
third of the findings up to M374. It reads text with the clock audit's rules for test code and
its map of the code that hydo.yaml's services run, in the clock audit's languages and Erlang
(`hydo_cli::syncscan`). A place is one of seven shapes:

- a write without a sync of the file, or a rename without a sync of its folder, in a function
  whose callers do not sync after the call either;
- a stream synced before it is flushed (Mender's version file);
- `O_DIRECT` in a file without `O_DSYNC` or a sync (Garnet's default device);
- a setting that turns syncing off by default, or syncs on an interval (SQLite's WAL mode without
  `synchronous=FULL`, ClickHouse's `fsync_after_insert`, NSQ's `SyncEvery`);
- a loop that syncs or saves on a timer (Garage's peer list).

Each place names what is missing and the answer that follows it, which the audit searches in the
function and in its callers by name. Each place gets one service's power loss and a power cut
right after that answer. At the workload's event of an answered write that is
`A=<event>+10:powerloss-<svc>`; without one it is `L=` and `C=` before the middle step.

The proof read the tagged sources of 12 known places of hydo's findings. They are in NSQ's disk
queue, Kvrocks, osiris (RabbitMQ), Garnet, Meilisearch, Vikunja, SWUpdate, Mender, Garage,
ClickHouse, goleveldb (TiKV's PD), and the fuzz-vm example. The audit listed every one as `high`,
and in each project the first known place was among the first 5. 25 of 30 sampled `high` places
were real. The guide is the section
"Find the writes acknowledged before they are synced" of `hydo guide faults`, and the design and
the numbers are the section "The sync audit" of `docs/design/rule-suggestion.md` (open item 193).
Since M384 (tentative number) its schedules ran on hvx at the places that no finding had named,
each in a new manifest of its example. They reproduced three known bugs at the first try. The
bugs are Garage on SQLite (#1571, `garage/hydo/hydo-sqlite.yaml`), ClickHouse's metadata rename
(#111348, `clickhouse/single/hydo-metadata.yaml`), and the `VERSION` file of a new Meilisearch
database (#4584, `meilisearch/fresh/`). A new minor candidate: a Kvrocks backup that `BGSAVE` reported
done is the older one after a power cut (`kvrocks/backup/`).

**The leak finder (M568, tentative number).** `--leaks[=N]` of `hydo run`, `hydo explore`,
`hydo repro` and `hydo shrink` (or `HYDO_LEAKS=N`) reads each service's counts from guest memory
after every N commands of the composer's workload. The counts are its threads, processes,
sockets, open files, resident and anonymous memory, and the data disk's use. It reads as the
resource account does, and sends nothing to the guest. At the verdict it tests each count in the
second half of the readings, cut into 4 windows. The lowest value must rise from each window to
the next and not slow down, and the count must still be there at a reading after the faults
healed. A growth of threads, processes, sockets, or open files fails an OK run as `VIOLATION
[leak.<service>.<count>]`. Anonymous memory fails it from 64 KiB per command over at least 64
readings, with even rises. A slower or stepwise growth of memory and the disk's growth are
reported only. The explorer shrinks such a failure as any other. A process
belongs to its service through its own output or its nearest ancestor's, so the workload's
client processes no longer count in a service's account either. The guide is `hydo guide
leaks`, the design `docs/design/leak-finder.md`, and the example `hydo/onboard/examples/leaks`
(open item 328).

## Looking inside programs

**Every guest thread's stack at a stop (M383, M398 and M418, tentative numbers; hvx, KVM, and the
Mac).** `hydo
inspect stacks <session | run dir> [--at P] [--pid P] [--text]` answers which lock the threads of
a hung service wait on, and which function likely holds it. It changes nothing in the guest. The
engines' protocol has `DUMP <path>`. The hvx engine writes every vCPU's registers and the guest's
RAM to a file, with no module change. Since M398 the KVM engine writes the same file, and since
M418 the Mac engine (`"arch":"arm64"`). The host reads the file (`hydo_contracts::stacks`):
- the guest kernel's task list, with the layouts of its own BTF in guest memory, and the symbols
  of the `System.map` beside the kernel (`<kernel>.System.map`, or `--kernel-map`). The KVM
  kernels keep no BTF: their layouts are `<kernel>.btf` beside the kernel (or `--kernel-btf`).
  `hv/kvm/linux/kernel-symbols.nix` (`SYMBOLS=1` of `build-kernel.sh`) makes it with pahole from
  a build of the same list with debugging information, and the map from the pinned `vmlinux`.
  The Mac kernels of epoch 7 have the same two files from `SYMBOLS=1` of their scripts
  (`hv/hvm/explore/kernel-symbols.sh`). Since M419 both releases ship them beside the kernels,
  with the hvx kernel's map, as pinned assets (docs/BUILD-PINS.md, "The guest kernels' symbol
  files in the releases"). The KVM and Mac kernels of the epochs 6 and before have none;
- each process's page tables: x86_64's four levels, and arm64's three or four by `TCR_EL1`;
- each thread's saved registers and system call, and its kernel stack. x86_64's stacks follow
  the kernel's ORC tables, and arm64's follow its frame records;
- each user stack through Go's table of frame sizes, `.eh_frame` or frame pointers, named from
  the image's own programs;
- a Go program's goroutines from its runtime, and the locks: a futex's address, or a goroutine's
  `sync.Mutex`, named by the program's globals;
- each lock's likely holders (a frame whose function refers to the lock's variable: a
  `rip`-relative displacement, or arm64's `adrp` with its `add` or load), and the cycles of
  waits. A function that a waiter runs too, and a waiter on another part of the same variable,
  are not counted; Redis's background threads made a false cycle before.

`--follow` reads the stacks at each `advance`. `--check-run [--every N]` replays the run with a
dump at every N-th stop and compares its fingerprint with the recorded one. The example
`hydo/onboard/examples/deadlock` has a Go and a Rust service that deadlock after a pause. On
M325's recorded run the command gave the Keeper loop in one call: the two handler threads were
runnable on `exit_to_user_mode_prepare`. Garnet's hung replica had 78 thread-pool workers, each asleep in
`futex`. On GitHub's KVM runners (M398, AMD and Intel hosts, 1 and 2 vCPUs) the example gave hvx's
locks, holders and cycle, and `--check-run --every 10` kept every fingerprint. On the Mac (M418)
the example built for arm64 gave the same locks, holders, and cycles. There `--check-run --every
10` kept the fingerprints of its two failing runs and of the quickstart's Redis run. The design is
`docs/design/inspect-stacks.md`, the how-to `hydo guide inspect` section 5; the details are in
`docs/HISTORY.md` Milestones 383, 398 and 418 (open items 194 and 219).

**The stacks where the engine ended the run (M466, tentative number; hvx, KVM, and the Mac).** A
SPIN, an exit budget and hvx's time limit of a phase end a run without the controller's verdict,
so `--at end` had no stop to replay to. At the stop where the engine ended the run, the host now
reads every user thread's stack from the dump that M449 reads the logs from. It keeps the answer
as `stacks-at-end.json` in the run directory, and `hydo inspect stacks <run dir>` answers from
it. Every answer has `vcpus` (each vCPU's task and its innermost named function) and each
thread's `runnable` (on a run queue, on no vCPU). The diagnosis puts a line about each vCPU
first among its conclusions. hvx's time limit ends the phase at a stop of its own. C++ names are
demangled (`IB_thread::start`), and a program in the Nix store is named from the same path on
the host.

On KVM a SPIN of MySQL on 2 vCPUs named `IB_thread::start` on one vCPU, and the
threads that waited for a vCPU. On hvx a phase that ran out of time named mysqld's thread in
`set_timespec_nsec`. On the Mac MySQL's loop on `times()` that used up the exit budget named
`__arm64_sys_times` in the kernel stack. The details are in `docs/HISTORY.md` Milestone 466
(open item 265).

**What the guest did when a phase used up its exit budget (M484, tentative number; the Mac and
KVM).** The engines count the last tenth of each phase's budget, at most 1,000,000 exits, and
write what the guest did there when the budget runs out. The host names the addresses with the
guest kernel's symbols (`budget-at-end.json`), and the diagnosis gives the advice and the
numbers first. The verdict says `(the guest was busy)` or `(no timer interrupt reached the
guest: likely a hydo bug)`, and names the services that were not ready yet, in the boot too.
`hydo inspect logs <run dir> <service>` answers a run without an ending from the logs that the
run read where the engine ended it. On the Mac, the regression `examples-mac/mysql-copyup`
passes with `fp=e5ad5803e76d3bd4` at epoch 8; with `HVM_RUN_EXITS=2000000` its boot names
`mysql` and a busy guest. The guide's "The exit budget" (`hydo guide checks`) documents the
settings. The details are in `docs/HISTORY.md` Milestone 484 (open item 283).

**Each service's resources at its exit and at the verdict (M406 and M418, tentative numbers; hvx
and the Mac).** At
each stop where the agent reports a service's `exit`, and at the stop of the verdict, the engine
writes the stop's state (`DUMP`) and the host reads from it (`hydo_contracts::stacks::resources`):
- each service's processes (those whose file descriptor 1 is the service's log), their
  threads, their resident memory (`mm->rss_stat`), and their open files (`fdt->open_fds`);
- the data disk's and each own file system's use as `df` gives it, from ext4's counters. hvx's
  kernel loads ext4 as a module, so its layouts come from the module's BTF that the kernel
  keeps (`btf_modules`, read as split BTF).

`result.json` keeps every account (`resources`), `hydo run` prints the one at the verdict, and a
full file system is a warning. The diagnosis names a full file system first, then a
`no space left on device` with room left, then a service with far more threads than the
services of the same program. A run reads at most 8 stops, and a service that ends with the same
status again is not read again. It needs `<kernel>.System.map` beside the kernel (and on KVM and
the Mac `<kernel>.btf`); without it nothing is read. Since M419 the releases ship these files.
An installed hydo reads the account on every hvx run and on the KVM and Mac runs of images of
the epoch 7. `HYDO_RESOURCES=0` turns it off. Since M511 (tentative number) the Mac engine reads
the account itself from the guest RAM in its memory (`RESOURCES`) and writes no dump. An
exploration of the release's Redis example with one worker took 13.3 s instead of 24.3 s to
27.3 s. The fingerprints and the accounts were the same. The KVM engine does the same since M534
(tentative number). Since M537 (tentative number) hvx reads
the account itself too. It keeps the BTF of the kernel's image after the first account. On the
bare-metal machine a dump of 1 GiB and its read took about 0.65 s. The account in the engine
takes 0.03 s to 0.06 s. Since M539 (tentative number) every engine reads the account itself,
hvx also for guest RAM of more than 3 GiB.
A `hydo` built from a source tree takes the
kernel's `System.map` and `.btf` into the install cache with the kernel. A run whose kernel has
no `System.map` says that it takes no account. The control
transcript does not change, and the pinned reproducers and Garnet's finding A kept their
fingerprints. On the Mac (M418) the 9 recorded runs of the release's Redis and Ledger examples
gave their fingerprints with the account and without it. A service that filled its own file
system was named full. The design is `docs/design/resource-account.md`, the details are in
`docs/HISTORY.md` Milestones 406, 418 and 511 (open items 211 and 219).

**Function contracts (M241 and M255, a prototype on the Mac and KVM engines).** `// hydo:
requires` and `ensures` comments next to a function, with `old()` and `result`, are checked at
every call. The manifest's `contracts:` names the program and its sources. `hydo build` compiles
the plan `<image>.contracts.json` from the program's DWARF (crate `hydo-contracts`). Since M255
an expression reads Rust `String`, `&str`, `Vec`, slices, `Option` and `Result`, Go strings,
slices, results after the first and `error` (`len()`, `v[i]`, `s == "text"`, `some(o)`,
`result.1`). The Mac engine and, since M255, the KVM engine (three debug registers with
`KVM_SET_GUEST_DEBUG`) stop at hardware breakpoints and only read. A run with the plan has the
fingerprint of the run without it, and a broken clause is a `contract` finding and a
`VIOLATION`. A run judges its first 100,000 calls and reports the rest. On hvx, uprobes changed
the fingerprint, and engine breakpoints are designed only. The example is
`hydo/onboard/examples/contracts-ledger`; the design and the measurements are
`docs/design/contracts.md` (open item 113). On Blnk (M260, the Mac engine, 24 blind schedules)
contracts on three functions found nothing that the business rules did not. The overdraft
contract broke in the same runs as the rule and named the call and its values. It could not
state the cause, a `float64` limit lost in a map, and no contract over memory states the atomic
bulk (the Blnk example's RESULTS.md, "Contracts against rules").

**Function fuzzing from contracts (M275, a prototype for Rust, natively).** `hydo fuzz
[CRATE_DIR]` tests each contracted Rust function on its own. It generates inputs from a seed
that keep `requires` and the `input` lines (now also field paths, `input l.balance in ...`), with
edges from the clauses' constants and related paths. It calls the function in a copy of the
crate through a one-line test module written after the function, and judges each call by
`ensures`. A broken clause or a panic shrinks to a small input, and `--input` replays it. On the
contracts-ledger example it found the planted bug from the contract alone, and two gaps in the
contract. On 12 functions of Qdrant's `common` crate nine held. `decompress_sequence` panics in
the test profile on a header that `compress_sequence` never writes, on the path that decodes
untrusted sparse vectors. Design: `docs/design/function-fuzzing.md` (open item 139). An
evaluation on six popular crates (M280, `docs/design/function-fuzzing-evaluation.md`) found that
a new user would not keep using it yet. M282 fixed what it found, and the six crates ran again:
- The harness builds on `#![no_std]` crates and reads results with private fields of other
  modules. A function whose harness does not build is reported, and the others run.
- Each function ends with `held`, `broken`, `vacuous` or `too few inputs`; the last two exit 3
  with a `to fix:` line (`--min-inputs`, `--min-reach`).
- `input` lines take `len`, `chars`, `like` examples and list elements (`v[]`). Lists grow to
  256, with edge sizes to 4,096, and sizes stay within 2^20 without an `input` line.
- `with T = i64` fuzzes a generic function. `hydo guide fuzz` is the user's reference.

Every harness of the six crates built. memchr's own contract found the planted bug, and `gcd`'s
found num-integer#55. The verdict: kept for functions over integers, strings and lists, not yet
for APIs of traits or of types that hold pointers.

A second evaluation by a fresh user (M288, `docs/design/function-fuzzing-evaluation-2.md`)
found that a clause on an `f64` result counted as `held` on 0 decided calls. It also found that
the harness failed on `#![forbid(unsafe_code)]` and lost the `[lints]` table. M289 fixed them:
- `f32` and `f64` values are read, compared exactly with integers, and generated. A clause
  decided on fewer than `--min-reach` calls is `not judged` (exit 3), never `held`.
- When only panicking calls could reach a clause's last part, the clause is `not reached` and
  the verdict is the panic, with no advice to change the inputs.
- The test module allows no lint that the crate forbids, and the copy keeps the `[lints]`
  tables. Each contracted function that the run does not build a harness for stays in use.
- When the copy fails but the crate builds with its own `Cargo.toml`, the message names hydo's
  copy as the cause.
- A contracted function that is not fuzzed makes the exit status 3 (`--allow-skipped`).
- `like b"..."` gives examples for `&[u8]` and `Vec<u8>`, which reports show as byte strings,
  and `--show-inputs N` prints and keeps some of the inputs.

strsim's `jaro` is judged on all 1,000 calls, and strsim and httparse build unchanged.

Since M307 `hydo fuzz` covers the parts of a Rust API that both evaluations found refused:
- Enumerations of the crate and `Ordering` are generated and read. `matches(e, <pattern>)`
  names a variant (`matches(result, Ok(Complete(_)))`), and `ok(result).Complete.0` reads its
  field.
- `with Self = <type>` fuzzes a trait's method on that type, once per line, required methods
  and default ones. `with` lines also name a generic `impl` block's parameters.
- `build <Type> from <constructor>(<name>: <type>, ...)` and `read <Type> as <type> by
  <method>()` make and read a type with pointers or private fields, such as bytes' `Bytes`.
- `requires sorted(v)` makes the generator sort the list.

On fresh copies of the second evaluation's six crates and byteorder, 59 of 66 contracted
functions were refused before and 2 after (`docs/design/function-fuzzing-evaluation-2.md`,
"After Milestone 307"). The broken contracts were earlier findings, now stated on the API itself.

A third evaluation by a fresh user on six other crates (M308,
`docs/design/function-fuzzing-evaluation-3.md`) found the tool worth keeping for property
functions and simple contracts. hydo fuzzed 57 of 73 contracted library functions and reproduced
9 bugs already reported upstream, none new. One verdict was hydo's own false `broken`.

Since M318 (tentative number) the first six fixes of that evaluation are in, each its own
commit:
- An element or a field that a `build` line builds is compared as its `read` line reads it, and
  a comparison hydo cannot make is `not judged`, never `broken`.
- `Self::Owned` and other associated result types are read, and a clause whose last part reads
  a value of a type hydo does not read is `not judged` with that type named.
- A name of two modules resolves by the function's module, its file's `use` lines, or a path.
- Const generic parameters take `with N = 8`, `&'static` parameters get a leaked value, and a
  parameter bound by `Fn`, `FnMut` or `FnOnce` takes a generated closure (`|x| x > 0`).
- A third of the random strings hold characters whose case mapping changes them (`ß`, `İ`,
  `ﬄ`).
- `read` lines take `to_string()` in a `#![no_std]` crate, `collect()`, and turbofishes, and
  `build` lines take generic types (`ArrayVec<u8, 8>`).

On fresh copies of the six crates with 71 contracts, 21 functions were refused and 9 verdicts
were wrong before, and none after. All nine known bugs showed, against seven before (the
evaluation page, "After Milestone 318").

Since M326 (tentative number) the rest of that evaluation's list is in, each its own commit:
- A test module that does not build names the error's cause in the user's files (a `build`,
  `read` or `with` line, a parameter, the call), with the compiler's `help:` lines. The whole
  output is in `<out>/harness/<function>.log`, which `--show-harness` prints.
- A private field's refusal names the `build` line with the crate's public constructor and its
  parameters, and a `read` line.
- Contracts take the bit operators, `requires len(a) == len(b)` generates two lists of one
  length, and `matches()` takes `Name { field: <pattern>, .. }`.
- `--fn codec::` selects a module, `&'static mut` parameters are fuzzed, names resolve through
  glob imports and re-exports, and a workspace member's own error names the member.
- Closures take two arguments (`|x, y| x + y`), a sort's comparison (`|a, b| a.cmp(b)`), and an
  `Option` result.

On the six crates every verdict and every smallest input stayed, and all nine known bugs showed
(the evaluation page, "After Milestone 326"). Open item 163 has what is left.

A fourth evaluation by a fresh user (M327, tentative number,
`docs/design/function-fuzzing-evaluation-4.md`) used semver, base64, smallvec, time, textwrap
and ordered-float. It found the tool worth keeping for property functions and for contracts over
numbers, strings, and enumerations. hydo fuzzed 71 of 88 contracted library functions and all 60
property functions, and reproduced 3 issues already reported upstream, none new. Generic
containers (`A::Item`), parsers whose error has private fields, and types that only a fallible
constructor builds still stop contracts on the API. One verdict was hydo's own false `broken`.

Since M333 (tentative number) the fourth evaluation's fixes are in, each its own commit:
- A comparison of values that hydo does not read is `not judged`, with the type named.
- A type parameter's associated type (`A::Item`) resolves through its `with` line's type and
  the crate's `impl` of the trait, in parameters, results, and closures.
- An error with a field of a private module builds: the test module writes such a type by its
  path from the crate's root (`crate::error::ErrorKind`).
- A `build` line takes no arguments (`X::default()`), and a constructor that returns a `Result`
  or an `Option`, whose `Err` or `None` throws the input away. The refusals propose only lines
  that build, also for types of other modules and of generic `impl` blocks.
- A generic structure whose fields are `pub` is generated with the `with` types, and `with T =
  &[u8]` passes a slice. Structures with lifetimes, `Cow<str>`, and a built type's public fields
  are read; two values of one enumeration compare with `==`.
- The smaller ones: `--features`, `--fn <Trait>::`, the crate's library name in reports, two
  NaNs together, an index inside its list, and a refused `with` line of no type parameter.

On the evaluator's first contracts, without helpers, hydo fuzzed 76 of the 88 contracts against
51 before, and with the lines that the refusals name, all 88. No verdict was hydo's own error,
and the three known issues showed again (the evaluation page, "After Milestone 333").

**Function fuzzing inside the VM (M292 and M296, tentative numbers; a prototype on hvx and on
the Mac engine).** `hydo fuzz --vm [CRATE_DIR]` makes the calls inside hydo's VM under faults: power
cuts (`C=`, `cf=` on hvx), disk errors, clock steps, pauses, and since M296 kills. It builds the harness as a static musl program and writes a
project. The project's workload makes the calls, one step per batch, each call in an empty
folder of its own on the data disk. hydo builds its image and runs it under drawn schedules.
`// hydo: durable <check>` names a property function that runs after the run, in the recovery
boot after a power cut. It runs once for each call that started, with the call's input and its
result as an `Option` (`None`: the call did not return). A failure shrinks alone in a run of one
step under the same faults, and `hydo run <image> '<schedule>'` replays it. The example
`hydo/onboard/examples/fuzz-vm` has three functions:
- redb 4.6.0's commits held under every power cut, also in the middle of a commit;
- a save by rename with tempfile 3.27.0 and no sync lost its text at every cut after the call,
  shrunk to `text = ""`;
- the same save with two syncs held.

The verdict of M292: keep it for functions that write files and promise durability or atomicity.

Since M296 most drawn schedules put the fault inside one call. `E=<step>.<call>` names the call,
which reports its start as the event `fuzz.call` and names its thread `hydo-call`. The reaction
`A=fuzz.call+<ms>:<action>` then cuts the power, steps the clock, stops the call's process or
its first thread, or kills it. The reactions gained the actions `clock+<s>`, `stop-workload-<ms>`,
`stop-workload/<thread>-<ms>` and `kill-workload/<name>`. On hvx and on the Mac engine:
- a wait whose deadline reads `SystemTime` broke under a forward clock step inside the call, and
  its twin on `Instant` held;
- a count that waits for its worker with a timeout broke under a pause inside the call, and the
  twin that joins held;
- rs-snowflake 0.6.0's `real_time_generate` gave a smaller id after a backward step of 30 s, a
  candidate not posted; crossbeam-channel 0.5.17's `recv_timeout` held.

The Mac engine repeated M292's results: redb held, the unsynced save lost its text, and the
synced save held. Each shrunk finding replayed with its fingerprint. The design and the
evaluation are the section "Inside the virtual machine" of `docs/design/function-fuzzing.md`.

**Value history (M285, tentative number; a first version on the Mac engine).** `// hydo: key
<expr>` and `// hydo: record <expr> [as <name>] [at entry|at return]` next to a function record
values at every call, through the contracts' plan and breakpoints, so a run with the plan has
the fingerprint of the run without it. `hydo inspect values <run dir> [--key K] [--changes]
--text` shows each key's values in the run's order with each change marked. A key that extends
another after `_` (`d17_q`) is in its history. `hydo inspect events` lists them as `value`
events, and `hydo report --html` has a section on how the recorded values changed. The new
readers are these:

- `float64` and `float32`, which clauses now compare too;
- strings;
- a Go interface's dynamic value, by its runtime type descriptor;
- a Go map's value by a constant key, in a map of at most 8 entries.

Each record also names its caller from the return address. On Blnk's overdraft regression the
history showed the limit at 50.0 in the API and absent from the saved metadata. It was 0.0 in
the worker's coalesced copy of the two draws the rule found. The fixed build kept 50.0
throughout. The plan left the fingerprint as it was, and its 142 breakpoint stops cost less
than the runs' spread. The design is `docs/design/value-history.md`, the guide `hydo guide
values` (open item 146).

**Value properties (M291, tentative number).** `// hydo: keep <name> [once set] [from <function>]
[to <function>] [across boots]` next to a recording function says what must hold for a recorded
value along each key's history. Without `once set`, a judged stop has the value of its reference
stop: the last stop of `from`, or the key's first. With `once set`, a value once present is
never absent again. The host judges the lines from the run's records, so the fingerprint stays.
A broken line is a finding of the kind `values`, and it turns an `OK` verdict into `VIOLATION
[values <the line>] the value changed`. The verdict names no key, so a shrink keeps one
signature. The finding's output is the first broken key's history up to the break, with the
first changing call marked. `hydo report`, `hydo report --html`, `hydo inspect values --broken`
and the advice show it. On Blnk, `keep overdraft_limit from blnk.setTransactionMetadata to
model.canProcessTransaction` fails the run `disk=none | run`, where every business rule held: 3
of 66 keys reached the decision with the limit 0.0. The fixed build holds. Each schedule gave one
fingerprint with and without the plan. In 30 blind schedules the line broke in 9, first at seed
4, and the overdraft rule in 1, at seed 21. Seed 4 shrank to a schedule without a fault. The
design is the section "Value properties" of `docs/design/value-history.md`, and the how-to is
section 4 of `hydo guide values` (open item 146).

**Error paths (M306, tentative number; a first version on the Mac engine).** `error_paths: true`
in a `contracts:` entry (a format-1 addition) makes `hydo build` list the program's
error-handling places. They are Go's `if err != nil` bodies, Rust's `Err` returns and arms, `?`,
`unwrap()` and panics, and functions named for a retry, a recovery, or a rollback. `// hydo: error
path` adds a line, and `// hydo: no error path` removes a line, a block, or a function. The Mac
engine writes a one-shot `BRK` over each place's first instruction in guest RAM while the guest
runs. It puts the instruction back at the first hit and counts no exit, so the fingerprint stays.
`result.json` and `exploration.json` get `paths` (results additions). `hydo report --paths [DIR]
[--against DIR]` lists what only faults reached and what never ran, by function. `hydo report
--html` has the section on which error paths ran. `hydo explore --no-faults` runs each seed's
workload without a fault, the baseline. On Blnk (1,326 places), 73 ran in 12 schedules with
faults and 27 without. The 46 that only faults reached were database errors under kills of
PostgreSQL, queue errors, and the recovery of queued transactions. Every schedule gave one
fingerprint with the plan and without it, and a run's search of guest RAM took 10 ms. The design is
`docs/design/error-paths.md`, the how-to `hydo guide error-paths` (open item 155).

**The live map of the code an exploration reaches (M394, tentative number; a first version on
the Mac engine).** `all_functions: true` in a `contracts:` entry (a format-1 addition) lists every
function of the program with code of its own in the plan (`fn_places`). The Mac engine watches
each with the error paths' one-shot breakpoint, so the fingerprint stays. `result.json` and the
first runs' records get `functions` (a results addition): each function's first run, its step
range, and whether it came before the schedule's first fault. `hydo explore --live [--port N]
[--live-against DIR]` and `hydo report --live [DIR]` serve a page on 127.0.0.1 that loads nothing.
It is a map of the code by module, file and function, dark until a run reaches a function, then
green without a fault or orange only under faults. It also shows the runs, the curve, and each
function's first run with its command. A program that reads its own file reads the breakpoints, as
Blnk's protobuf does when it hashes samples of its binary at every start. So the engine maps a page with
breakpoints execute-only, and a read puts its instructions back first (`HVM_BRK_PROTECT`). On
macOS 27 that is off by default, as the kernel's panic of M395 names a change of permissions. On
Blnk (39,038 functions, 1,039 its own), 30 runs without faults kept their fingerprints. 15 of 30
with faults kept theirs; the other 15 start Blnk again during the run. 236 of its own functions
ran without a fault, 103 only under faults, and 700 never. Since M397 (tentative number)
`--showcase` serves a dark page for people new to hydo. It has the map and a tree of each
function's first caller from the entry points (the routes of `--routes DIR`, `main`, the
background work). It also has the runs with their faults, and each bug in one sentence with its
replay command. The engine reads x30 at each function's stop (`caller` of each first run); on
Blnk 30 runs kept the fingerprints of M394's engine. Its call graph is a partition of every function
of the project's own code from left to right. Its edges are the direct calls in the machine code
(the plan's `calls`) and the runs' first callers. It lights each first reach's path from its
entry point, and gives each root's coverage. The design is `docs/design/live-map.md`, the
how-to `hydo guide error-paths` section 6 (open item 201).

## Web apps

**Web apps through their Playwright tests (M253).** `browser:` (a format-1 addition) runs a team's
Playwright tests unchanged as the workload, in Microsoft's Playwright image 1.65.1, which `hydo
build` fetches by digest into `browser/`. Each workload step runs one shard. A watcher loaded with
`NODE_OPTIONS=--require` watches every page the tests open. Five invariants judge what it saw: a
failing test, an uncaught error or `console.error`, a spinner that stays, a failed request the page
never shows, and texts such as `NaN`. The API can be the real backend or a fake with `H=` faults.
The example `hydo/onboard/examples/web-shop` (React, a fake API) ran on hvx with one fingerprint per
schedule. Its flaky test fails on every run of `H=api.add_item@1-2:delay=1000` and passes on every
run without it. `hydo explore --protocol-faults` found its stuck spinner and unhandled rejection
blind (seed 7 of 40). It needs `network: bridge`, and since M284 it runs on every engine. hydo-build now leaves out
layer entries whose names have a backslash or a quote instead of refusing the image. The design is
`docs/design/web-apps.md`, the how-to `hydo guide web-apps`, and the details are in
`docs/HISTORY.md` Milestone 253. Since M254 a passing test counts as acknowledged work, and the
pages' screenshots go to the run directory's `screens/` after the verdict, where `hydo report
--html` shows them under the finding that names them. `browser.screens: compare` compares each
page's screenshot with a recorded reference, pixel for pixel (`<name>.screens_match`). The
example ran on KVM in M254, with hvx's verdicts and the same screenshots on Intel and AMD hosts. Since M284
the Mac engine runs `browser:` and the walk: the image's root is a read-only ext4 file system on
its disk (`guest.root: disk`), which a small initramfs mounts. The guest kernel did not change,
and no run ended in `SPIN`. On the Mac the example web-shop's flaky test, both planted bugs of
its walk (found blind in seeds 1-20), and Memos's walk with its recording gave hvx's verdicts. Each
schedule gave one fingerprint (`docs/design/web-apps.md`, section "The Mac engine").

**hydo walks through a web app's pages itself (M258).** `browser.explore` (a format-1 addition)
replaces `browser.tests`: no Playwright test is needed. hydo's walker (`walk.mjs`) runs in the
Playwright image with playwright-core 1.65.1, which `hydo build` fetches by its sha256. The same
five invariants watch it. Each workload step is a fresh browser that keeps the session. Each
action reads the page's accessibility tree and does one thing, such as a click, an edge value in
a field, a save, or a double click. The schedule token
`I=<seed>[,n<k>][,x<step>.<k>][,rec]` names the walk, and every action draws from its own stream.
`hydo explore` draws a walk for every schedule, and the shrinker lowers the actions per step and
leaves actions out. A walk writes the server's acknowledged writes to `$HYDO_ACKED` for a
project's own rules. Every run leaves the walk as a Playwright test, `screens/repro.spec.ts`, with
`page.route` for `H=` faults. With `,rec` a run also records a video and a trace of the last
step; `hydo explore` makes one such replay of each minimal walk. On hvx the web-shop example
without its tests (`hydo-walk.yaml`) had both planted bugs found blind in 20 schedules. The
minimal walk's test fails natively on the buggy build and passes on the fixed one. Memos 26.11.0
(`hydo/onboard/examples/memos`) is onboarded with it. In 40 focused walks with faults, 19 of them
power cuts, every one of 85 saved memos survived. There are two new candidates, not posted:

- over plain HTTP from another host, a share link's copy button throws (`navigator.clipboard` is
  undefined);
- a reaction the server refuses disappears without a message.

The design is `docs/design/ui-exploration.md`, the how-to `hydo guide web-apps` ("Let hydo walk
through the pages"), and the details are in `docs/HISTORY.md` Milestone 258.

Since M264 a walk shrinks by whole steps, halves of a step, and single actions
(`I=<seed>,x<step>.<first>-<last>`), with a budget of runs. A page invariant's signature has
`<id>` for a generated id. Memos's share-link walk shrank from 72 actions to 31. The walk
chooses an action's kind by weighted rendezvous hashing. It reads a time in a control's name as
one word. A clock step that a shrink drops now moves 9 of the 72 actions of Memos's seed 46; it
moved 24. A `watch.failures_of` that matches no request warns at the run's end. The hvx engine
keeps 16 MiB of the agent's lines per boot, and a run copies at most 1 MiB of files. So `,rec`
no longer ends in `TIMEOUT check`, and it records the last step that takes an action. On KVM
both examples gave one fingerprint per schedule on four hosts. The details are in
`docs/HISTORY.md` Milestone 264.

Since M267, when a menu or a dialog is open, an action most often acts in it. A fill takes only
an editable field, and a click only a control that takes Playwright's trial click. The walk
counts the families it used per step. A dropped clock step moves 7.4 of a walk's 72 actions on
average over five Memos walks, against 19.8 for M264's walker. The blind exploration of Memos still reached neither finding (open item 131). A
finding's recording replay records the step that the finding names (`I=<seed>,rec<step>`). The
details are in `docs/HISTORY.md` Milestone 267.

Since M270 a walk with `rec` repeats the actions that the same schedule without `rec` took,
instead of choosing them again, so a recording shows the failing run. Every run prints its
actions as `hydo-web: walk-act` lines. `hydo explore` takes them from the minimal schedule's
confirmation, and `hydo run` runs the schedule without `rec` first, into `walked/`. Each action
finds its control by the same role and name, and a control that is not on the page is left out
with a line that says so. The details are in `docs/HISTORY.md` Milestone 270.

**The failing run's own frames, and the pages read back (M334, tentative number).** Two parts,
each its own commit:
- Every run of a walk keeps a filmstrip. After the page opens and after every action, the walker
  saves a 480 by 270 JPEG of the page and one line in `screens/film.jsonl`. The line names the
  action, the path, and the errors and failed requests since the action before. A failing run
  also keeps the Playwright trace of every step.
- A power cut does not lose them: the controller copies the filmstrip and the last step's trace
  before the cut. `hydo report --html` shows the filmstrip as the run's timeline, step by step.
  The page of an exploration shows each failure's filmstrip in its details.
- An image whose walker has them (the file `/etc/hydo/walk-film`) copies up to 5 MiB per boot,
  each file up to 3 MiB, in windows of 16 reads. An image built before copies as before, at
  most 1 MiB. The Mac and KVM engines keep 32 MiB of console per boot (4 MiB before).
- `browser.read_back` (a format-1 addition) adds the check `<browser>.acked_shown`. It runs at the
  end of the run and in the recovery boot after a power cut. It opens the pages and looks for
  every object whose id the server returned in an acknowledged write.
- On hvx Vikunja's `disk=none | run C=5 I=1` failed it from the pages alone. The home page lacked
  the tasks 3, 4, and 5 that the database rule found lost. The run directory kept the first
  boot's 66 frames and its trace.

Images built from `browser.explore` get new bytes (the walker and `/etc/hydo/walk-film`); none is
in `hydo/onboard/recorded.json`, and nothing recorded moved. The reference is `hydo guide
web-apps`; the design is the last section of `docs/design/ui-exploration.md` (open item 168).

**The walk signs in again, clicks checkboxes, drags, follows the rows, and meets faults inside a
step (M390, tentative number).** Each its own commit; images built from `browser.explore` get
new bytes, and none of them is in `hydo/onboard/recorded.json`:
- `browser.explore.sign_in` (a format-1 addition, with `signed_out`) signs in again when a page
  of the walk is the sign-in page, at a step's start or after an action. The read-back check
  signs in again too.
- A checkbox, a radio button or a switch that takes no click of its own is clicked through its
  label. `browser.explore.drag` (a format-1 addition) drags items between lists, such as
  Vikunja's Kanban cards.
- A schedule can have a reaction to the walk (`A=walk.action#<k>@<step>`, `A=walk.write_acked`).
  Then the walker's records reach the console as they come, so a kill, a pause, or a power cut
  acts inside a step. `hydo explore` gives 40 % of a walking image's schedules one such
  reaction. A run with any reaction had walked seed 0, because its workload call lacked the
  walk; it walks its `I=` now.
- A control whose role and name repeat, such as each memo's "More" button, is chosen by the text
  of its row (`article`, `listitem`, `row`, `treeitem`), not by the list's order. Over five
  Memos walks a dropped clock step moves 5.4 of 72 actions, against 13.6 for M334's walker.

On hvx Vikunja's walk signs in again after a 31-day clock step. The old walker stayed on
`/login` there, and the read-back failed falsely. The walk also marks tasks done, and
`hydo-kanban.yaml` drags cards. `A=walk.action#3@1:kill-vikunja` gives an unhandled rejection of
the user's refresh, a candidate that was not posted. Every schedule gave one fingerprint twice.

The reference is `hydo guide web-apps`; the design is the last section of
`docs/design/ui-exploration.md`; the details are in `docs/HISTORY.md` Milestone 390 (open items
129, 131, 134 and 137).

**Answers in another order, double submits, and offline pages (M393, tentative number).** Three
faults act between a web app's page and its server; each is opt-in, and a schedule without them
runs as before:
- `H=<route>@<from>-<to>:order=<k>[,wait=<ms>]` on a fake or an HTTP proxy: the answers of k
  requests are held and given 30 ms apart in another order drawn from the token
  (hydo-world's `order.rs`). For a real backend the page opens a proxy in front of it
  (`examples/vikunja/hydo/hydo-proxy.yaml`).
- `H=...:twice`: each matching request reaches the server twice, as a double submit sends it;
  the page gets the second answer.
- `N=<svc>@<at>~<off>:<dur>`: a timer of the controller sets the service's bridge port down `off`
  ms into step `at`, for `dur` ms. With `browser:` the browser's page is offline.

`browser.watch.answers` (a format-1 addition) adds `<browser>.newest_answer_shown`. It fails a
page that shows a value of only an older answer after a newer request's answer came, and none of
only the newer one. `hydo explore --answer-faults` and `--link-cuts` draw them from streams of
their own. web-shop's `hydo-search.yaml` has a search box with a planted bug of that kind. On
hvx its buggy build fails `H=api.search@0-4:order=2 I=1`, the fixed build holds, and the blind
exploration of seeds 1 to 20 found the search bug, a double order, and an unhandled rejection.
Vikunja ran through a proxy (`hydo-proxy.yaml`) under all three faults, and every check held.
Each schedule gave one fingerprint twice. Images and schedules without the tokens kept their
bytes and fingerprints. The reference is `hydo guide web-apps`, "Answers in another order"; the
details are in `docs/HISTORY.md` Milestone 393 (open item 200).

**The walk loads its pages again, walks with two accounts, and walks in two time zones (M396,
tentative number).** The three features that Milestone 391's bug benchmark ranked first, each its
own commit, as keys of `browser.explore` (format-1 additions). A walk without them runs as before;
images built from `browser.explore` get new walker bytes, and none of them is in
`hydo/onboard/recorded.json`:
- `reload_check` (`true`: a drawn quarter of the actions, `all`, or a share) opens a second page
  of the same account at the page's address after an action. The texts of both pages' main region
  and the links to the walk's objects must be the same (`<browser>.reload_same`).
- `second` walks a second account beside the first one, its actions interleaved by the walk's
  seed, with `share` steps of the first account. It has three checks. No account sees an object
  that only the other made and did not share (`no_leak`). A saved text reaches the other account
  after a fresh load (`changes_reach`). No write stores the older copy of a field over the other
  account's change (`no_lost_update`, confirmed with the other account's own read).
- `zone` and `second.zone` give each browser its time zone and locale. With `second.twin` the
  second browser repeats each action in its own zone, and the dates both saved must name the same
  local times (`zones_agree`).

On hvx each of web-shop's three planted bugs (the app's variant `users`) failed its check, and
`users-fixed` passed, each schedule twice with one fingerprint. Vikunja's two accounts showed a
new candidate, not posted. The web client saves a task with a JSON Patch of every field. So a
save of the description put back a due date that the other account had changed
(`no_lost_update`). The first Vikunja runs led to two corrections of the reload check. It counts only lines
of data, and with two accounts it leaves out a page older than the other account's last write.

The reference is `hydo guide web-apps` and MANIFEST.md; the design is the last section of
`docs/design/ui-exploration.md`; the details are in `docs/HISTORY.md` Milestone 396 (open item
202).

**Guided videos of web-app findings (M399, tentative number).** `browser.explore.film: full` (a
format-1 addition) keeps a frame of 1920 by 1080 pixels after every action and setup step of a
walk. A frame comes with the element's box, the click point, and the scroll position (`film.cjs`,
loaded beside the walker, which does not change). `browser.explore.show` names the pages that a pass opens,
signed in, in the recovery boot of a failed run, with the boxes of the error elements and of
named texts. The frames leave the guest within a boot's 5 MiB, at a power cut too. `hydo report
--video <run dir> [--captions captions.yaml]` makes an MP4 from them with this machine's Chrome
and ffmpeg, in the words of `hydo report`. On hvx it made videos of Gitea's power cut, Vikunja's lost
tasks, and web-shop's double order. Each schedule ran twice with one fingerprint and the same
frames.
The reference is `hydo guide web-apps`, "A guided video of a finding"; the details are in
`docs/HISTORY.md` Milestone 399 (open item 203).

## Messaging checks

**Messaging checks (M196).** A `checks:` entry of `type: messages` checks a
message-passing system. The project declares the claims; hydo checks exactly those and measures
the history, and it knows no messaging system or API. The checker is the module `messages` of
`hydo-history`. Each claim is reported as `<id>.<claim>`, and `result.json` has `messages`. The
Rust SDK records with `hydo_assert::history::messages`. Reference: `hydo guide messages`; design:
`docs/design/messaging.md`; evidence and decisions: `docs/HISTORY.md` Milestone 196.

**The final state of each acknowledged write (M346, tentative number).** The claim
`acked_outcome` of a messages check (a format-1 addition: `none`, `success`, or
`{client_errors: [...], effect: recorded}`) says that every acknowledged send ends as
acknowledged. The check's `final:` writes `status` records with each id's final state (`s=`),
the system's error (`e=`) and, where it can read it, whether the effect is there (`f=1` or
`f=0`). A failure with an error that `client_errors:` names keeps the claim, and a send with an
unknown outcome may end in any state. With `effect: recorded` a final state that contradicts the
effect breaks it for any send. It is reported as `<id>.acked-outcome`. The Rust SDK writes the
records with `Messages::status`. The Meilisearch example's check `queue` declares it, and its
finding 2 breaks it. A kill between an index deletion's two commits there leaves the deletion
`failed` with `index_not_found` although the index is gone
(`A=meili.delete_index_acked+13:kill-now-meilisearch`): the effect breaks the claim. The
reference is the section "Read back the final states" of `hydo guide messages`. A client that
records no deliveries leaves `no-phantom` with nothing to judge. Since M350 (tentative number)
such a claim no longer makes `hydo explore` count the pass as vacuous when another claim of the
check judged operations.

**At most one effect per request id (M431, tentative number).** The claim `effects: at-most-one`
of a messages check (a format-1 addition, default `any`) reads `f=` of each status item as a
count: `f=2` is two records of one request. An id with two or more breaks the claim for any
send, acknowledged, refused, or with an unknown outcome. An id without `f=` is undecided, and a
read-back without any count ends in an ERROR. It is reported as `<id>.one-effect`. The reference
is the section "At most one effect per request" of `hydo guide checks`. Since M555 (tentative
number) a run in which no send was acknowledged and the read-back reported none of the ids has
nothing to judge. The claim then holds with the summary `nothing was acknowledged`, as the other
claims hold with an empty history, and the check's warning says that it holds vacuously. Dagu's
seed 23 of bug campaign Y ended ERROR before: its only send got no answer before a power cut.

**An acknowledged write that cannot be read back (M550, tentative number).** From the fingerprint
epoch 11 (`EpochDefaults::acked_unread`) the HYDO-CHECK line of a check with `acked_outcome`
says `unread: undecided`. An acknowledged operation whose read-back got no answer then makes the
claim undecided, and the run ends as an ERROR, also when other operations were read back. Before,
the claim held with `N judged, M undecided`, and Papra's power cuts passed while documents could
not be read back. An image of an earlier epoch keeps the old rule.

**What clients of an HTTP API saw (M571, tentative number, opt-in).** `hydo-drive api` sends
creates, updates, reads, lists and deletes of a few objects from several clients at once, and
records each request in the history `api.<resource>`. A `checks:` entry of `type:
api-consistency` judges each object with direct rules over the positions of the records. It
reports five properties as `<id>.<property>`: `fresh-reads`, `monotonic-reads`, `deletes-stay`,
`no-lost-updates` (only for an app that claims versions) and `list-agrees`. The plan's HTTP
resource takes the lines `update`, `delete`, `field`, `version` and `consistency`. `hydo onboard
--auto --consistency` writes them from the OpenAPI description or the write routes. The
planted example `api-consistency` failed in 2 of 20 schedules with a stale cache and in 16 of 20
with a lost update. Each failure was shrunk and replayed, and the fix passed 300 schedules.
Mastodon, NocoDB, and Plane had no finding in 20 schedules each on hvx. Karakeep's search index
came late after a kill and a clock step back, by the length of the step.
Nothing recorded moved at the epoch 11:
hydo-drive's new commands came with its re-pin at the epoch 12 (M578, `f72e324a…`). Reference: `hydo guide checks`;
design: `docs/design/api-consistency.md`; evidence: `docs/HISTORY.md` Milestone 571; open item 329.

## Exploration

**The race finder (M559, tentative number, opt-in).** `hydo explore --strategy races` finds
races between requests that arrive at the same moment, such as two checkouts of the last item.
It draws no fault. It starts as many commands together as the plan allows (`test.parallel` and
`test.per_round` at their largest). It holds the packets to a front's port and to a store's port
in lockstep slots of 5 to 40 ms for the whole workload. The tokens are
`N=<front>@0-<steps>:slot,<ms>ms` and `O=<store>@0-<steps>:req:slot,<ms>ms`. `slot,<ms>ms` is a netem argument of `N=`
and `O=` on every engine (netem's `slot`). A front is a service with a port that no service
depends on, and a store one that another service depends on. A failure with slots alone has the
class `timing`. The shrink drops slots, halves them, and halves their windows. The strategy needs
`network` or `oneway` in `faults:` (or no list) and a service with a port, else `hydo explore`
refuses it. On plain workloads on KVM it hit the race in 14 to 20 of 20 runs. The default strategy hit
it in 2 to 8 of 20, and the serial contrasts held in 40 runs. Design and numbers:
`docs/design/race-finder.md`, `hydo guide races`; `docs/HISTORY.md` Milestone 559; open item 321.

**Seeds of races in the default strategy (M565, tentative number; the default from the epoch
12).** `hydo explore --races-every N` makes every N-th seed of the strategy `random` the seed's
schedule of `--strategy races`. The other seeds keep their schedules. An image built at the
fingerprint epoch 12 or later gets `--races-every 4` (`hydo_image::EpochDefaults::explore_races`).
`--races-every 0` turns it off. The seeds need a service with a port and `tc`, else every seed
draws faults. In seeds 1 to 40 of four race examples, the share 4 broke the rule in 61 runs of
160, against 34 with the default strategy. The four fault examples failed in 47 runs instead of
64, and kept 15 of their 17 kinds. For a race between threads of one process, add thread timing:
`--strategy races --preempt` on hvx (3 of 40 seeds of `hydo/onboard/examples/seats`) or
`--strategy races --vcpus 4 --turns` on KVM (4 of 40). Without it, the strategy failed at most 2
times in 40, and the default strategy never. Every failure replayed. Design and numbers:
`docs/design/race-finder.md`; `docs/HISTORY.md` Milestone 565; open item 324.

**Steered search (M209, experimental and opt-in).** It did not help on the one system it was
measured on (below), so treat it as an experiment, not a better default. `hydo explore --steer
<id>` or `--steer-match REGEX` keeps
the schedules whose runs came closest to failing, by a number the system reports. It spends
`--steer-mix` (default 500) of every 1,000 schedules on one change to them. The rest are the plain
exploration's schedules in seed order. The number comes from one of three places:

- the Rust SDK's `HYDO-STEER` records (`hydo_assert::minimize`, `maximize`; the cargo feature
  `steer`, off by default so that rkv keeps its bytes);
- a manifest `steer:` entry (a format-1 addition);
- the pattern of `--steer-match`.

The results format gains `Run.steer` and `Exploration.steer`. Without the options nothing
changes. On Qdrant's flaky test it did not help. On KVM, over five seed ranges, the steered
exploration found the first failure after a median of 118 schedules. The plain exploration found
it after 72. On hvx neither found it. Design and numbers: `docs/design/steered-search.md`;
`docs/HISTORY.md` Milestone 209.

**State search (M212, experimental and opt-in).** It did not help on the targets it was
measured on, so treat it as an experiment. `hydo explore --search state` takes snapshots at
stops whose console shows something rare. Half of the later schedules are branches: they start
from such a snapshot and draw new faults for the remaining steps. On KVM and the Mac they also
draw new timing, with the host token `br=` and the engine command `TIME`. The rest are the plain
exploration's schedules in seed order. The search runs on one worker and writes
`state-search.jsonl`; the results formats are unchanged. On hvx, at about the same worker
seconds, it found the benchmark's d7 and d10 in 2 of 5 seed ranges each, and the plain
exploration in 3 of 5. Neither found the second symptom of etcd issue 14685 in 5 ranges each.
Design and numbers: `docs/design/state-search.md`; `docs/HISTORY.md` Milestone 212.

**Shared beginnings of runs (M337, research, tentative number).** A tree of snapshots over an
exploration's first runs is a no-go. On 13 hvx explorations of databases and queues, 0.07 % of
12,590 s of first runs repeated an earlier run's beginning. Each schedule draws its own `dseed=`
(which the fingerprint covers), its own `W=` or `I=`, and its first fault early, which splits the
workload's first range. Drawing those once per exploration would save 3.3 %, or 10.9 % with one
workload program per step. It costs search: 69 % of the failing first runs had their first fault
in the first quarter of the steps. Shrinks share more: 10 % to 43 % of their clock, and 10 % to
21 % of their seconds were exact repeats of an earlier candidate. The recommended first version
takes the earlier result for a repeated schedule; the second continues shrink candidates from
their own snapshots on the Mac engine and KVM. The note is `hydo/explore/RESEARCH-shared-prefix.md`
(open item 167).

**Repeated schedules and error shrinks (M339, tentative number).** Three changes for 0.5.0:
- A first run or a shrink candidate whose schedule the exploration already ran takes the earlier
  result and consoles without a VM (`hydo_explore::repeats`). The re-runs and the confirmations
  keep their VMs, and `--rerun-repeats` runs every one. The explorer writes `dseed=0` where the
  disk's seed decides nothing (`disk=none`, and `disk=cut` without a block fault), so drawn
  schedules have new texts. No recorded value or saved regression moved. `exploration.json`
  counts `repeats` and `repeats_saved_s`. On the Mac the Redis quickstart's random seeds 1-40
  answered 4 first runs and 6 shrink candidates, with the same records as with VMs.
- The explorer shrinks a service that does not start again (`ERROR <svc> restart failed`, `ERROR
  restart after the faults`) and a workload or check that does not end (`TIMEOUT ...`, the Mac's
  `exit budget exhausted`) by its signature, as a violation. The system's detection of hydo's
  damage (classes `corrupted-files` and `damaged-disk`) and its error kinds are shrunk only with
  `--shrink-detected-damage` (`report::shrinks`).
- `hydo run` refuses a guest that does not fit into memory with status 5, and with `--json` the
  explorer's JSON line.

The reference is `hydo guide workflow`, sections "A schedule that ran once runs once" and "Which
failures are shrunk"; the details are in `docs/HISTORY.md` Milestone 339.

**Shrinks from snapshots (M340, tentative number; on by default with KVM).** With `hydo explore
--shrink-from-snapshots`, the reruns of a failure and the shrink candidates take a snapshot where
a workload step range or a round of the composition starts. A later candidate on the same worker
continues from the deepest one that it reaches: the same host part, and its controller sends the
snapshot run's commands up to it (`agent::check_branch`). `--check-continued` runs each such run
again from S1 and compares the RESULT line, the consoles, and the control transcripts. On the
Mac engine every compared run of the Redis quickstart and of `redis-composed` matched. The
explorations' records were the same with and without the option. The shrinks took longer there.
A snapshot of a 1 GiB guest costs about 0.12 s and a Redis run 0.1 s to 0.3 s. Only 2.8 % to
5.7 % of the candidates' guest clock was skipped. On KVM (four GitHub runners, Intel and AMD)
164 compared runs matched, a snapshot cost a few milliseconds, and the shrinks took 1 % to 7 %
less time. So it is on by default with the KVM engine only (`--shrink-from-s1`,
`HYDO_SHRINK_SNAPSHOTS`). The design is `docs/design/shrink-snapshots.md`, the reference `hydo
guide workflow`, "Shrinks that continue from snapshots" (open item 172).

Since Milestone 563 (tentative number) these runs take their resource account (Milestone 406), as
a run from S1 does. Each snapshot keeps what its run's account had read up to it, and a run that
continues from it starts its account from there. Before, the reruns and the shrink candidates had
empty `resources`: on KVM by default, and on hvx with `--shrink-from-snapshots`. The proofs were
explorations of the Redis quickstart on hvx and KVM, and of the stack on KVM. In each, every
account file of these runs was the same bytes as the file of the same run from S1. `--check-continued` compares the account files
too. On hvx the option stays off: shrinks continued from a snapshot 1 to 5 times in an
exploration of Redis's seeds 1-40, and the explorations took no less time.

**Fork at a fault (M561, tentative number; measured, not built).** Every first run still starts from
S1. A prototype let a first run continue from a snapshot that an earlier first run of its worker
took before the faults of their common first fault step. Each forked first run gave the
fingerprints, the verdict, the control transcript, the consoles, and the resource account of its run
from S1. The explorations were the seeds 1-40 of the Redis quickstart, the stack, and the voting
app. Only 3 to 8 of their 40 first runs shared such a part with another. On hvx the part from the
workload's start to the first fault is 2.4 % to 6.0 % of the first runs' engine time. One snapshot
there costs 0.11 s to 0.82 s, so forked explorations took longer. On KVM the part is 9.9 % to 27.7
%, and a snapshot costs 2 ms to 0.1 s. The explorations of seeds 1-40 took as long forked, and
Redis's seeds 1-400 took 7.5 % less time. The prototype is on the branch `m561-fork-prototype`, not
merged (open item 291).

**The report before the shrinks (M387, tentative number).** `hydo explore` writes
`exploration.json`, `report.md` and `stats.json` once its first runs and the re-runs of each
failure are done, before any shrink ends, and writes them again as each shrink ends. Each write
replaces the file as a whole. The shrinks' runs wait in a last queue of the pool, after every
first run and re-run. Results additions: a failure's `shrink_state` (`pending`, `shrinking`,
`done`, `skipped`) and, until its problem has a minimal schedule, its `repro_command`; the
summary's `first_report_s`; a CI finding's `not_shrunk`. The other parts:

- A problem without its minimal schedule shows its failing run, its command and "not shrunk
  yet" in report.md, `hydo report` and its page. In a terminal, `hydo explore` prints the counts
  at the first report. A stopped exploration keeps that report.
- `hydo explore --shrink-later` shrinks nothing. `hydo shrink <explore dir> --problem N | --all`
  shrinks later in the same folder, from `unshrunk.json`, with the exploration's command line.
- `hydo save`, `hydo stats`, `hydo explore --merge` and the CI comment name what is not shrunk
  yet. A CI decision uses the minimal schedule when there is one, else the failing run's.

On the scripted engine the 32 scenarios' outputs differ from the goldens only by the added
fields. Both on the scripted engine and on hvx, shrinks made later give the files of shrinks
made as the exploration went. On hvx, 60 seeds of the Redis example on one worker gave their
first report after 1.1 minutes and their final report after 2.1 minutes. Nothing recorded
moved. The reference is `hydo guide workflow`, "The report comes before the shrinks"; the
details are in `docs/HISTORY.md` Milestone 387 (open item 195).

**Speed: one re-run per finding, each new problem at once (M450, tentative number).** The logs of
campaigns K to O showed that re-runs of failures took 12% to 45% of the explorations with failures.
Most of them repeated a finding that an earlier re-run had already repeated. A check that waits out
its deadline costs little wall time, because hvx and the Mac engine pass an idle guest's time
without waiting. `hydo explore` now runs one failure of each finding key again. A later failure of
the key gets `same_as`, the earlier failure's seed, in `exploration.json` (a results addition), and
`report.md` names it. A failure whose earlier failure did not repeat is run again after the first
runs. `hydo explore --merge` gives the shards' failures as one exploration gives them, and
`--repro-each` runs every one. Each first run that fails with a new finding key prints one line at
once, with its seed, verdict, and replay command. On the Vaultwarden example's 20 seeds on hvx the
first runs kept their fingerprints, and the re-runs went from 6 (34.1 s) to 1 (5.1 s). The first
problem's line came 18.4 s after the start, and the report after 114 s. The reference is `hydo guide
workflow`, "One failure of each finding runs again"; the details are in `docs/HISTORY.md` Milestone
450 (open item 251).

**One boot for the run without faults and the exploration (M453, tentative number).** `hydo explore
--first-run S --first-out DIR` runs S on the first worker that booted, before any seed, and writes
DIR as `hydo run --out DIR` does; the exploration goes on only when that run passed (else exit
status 6). The run is not one of the exploration's runs. `hydo onboard --auto` runs its run
without faults so, and the exploration of its step 5 goes on in the same command, so the guest
boots and provisions once for both. On the Chatwoot example (seeds 1 to 4, one worker) the two steps took 823 s and 787 s instead of 923 s and 888 s, with the same fingerprints. The details are in `docs/HISTORY.md` Milestone 453.

**A failed boot read once, the image hashed once, and the RAM fit first (M456, tentative
number).** When no worker of `hydo explore --first-run` booted, the first worker whose boot ended
before S1 gives the run folder. The folder holds its boot transcript, console, engine log, the
services' logs and commands, and its RESULT line (`worker-<n>.boot.result`). `hydo onboard --auto` then reads that
folder and boots no `hydo run`. One process hashes an image once
(`hydo_engine::image::sha256_file_once`), so the first run's `result.json` takes the explorer's
hash, and `hydo run` hashes while the guest runs. `--auto` gives step 4 `--first-fit
hydo/hydo.yaml`, so Milestone 452's RAM fit stops the exploration before its first schedule when
the services need more room. On hvx a second worker boots at the same time as the first, so no
worker starts from another's snapshot. On the Vaultwarden project, `--auto` took 136.2 s instead
of 160.9 s. The run's folder came 0.5 s after its result instead of 10.7 s. On the Chatwoot project, `--auto` took 1,126 s instead of 1,234 s although it built the image and ran it once more for the RAM fit. The details
are in `docs/HISTORY.md` Milestone 456 (open item 257).

**A failed run diagnosed from what it kept, and the Rails server's folder (M463, tentative
number).** A run whose verdict is not OK keeps the agent's events that its runner saw
(`agent-events.jsonl`), which hvx's console does not carry. Its diagnosis takes the kept logs
(`logs/`) and those events as its evidence (`evidence_status: kept`) when they explain the
failure: a service that exited, a failed restart, or a failed check. It replays the run only
when they are missing, or for a failure that needs what only the guest has, and
`evidence_note` names the reason. `hydo build --check` warns about `<working directory>/tmp` of
a service whose command starts the Rails server, and `hydo onboard --auto` gives it a tmpfs
before its first build. On the Chatwoot project, the failed try of `--auto` took 327 and 299
seconds instead of 533 and 502 seconds. With both changes `--auto` had no failed try, and it took
974.7 and 771.0 seconds instead of 1,130.6 and 1,044.9 seconds. The details are in
`docs/HISTORY.md` Milestone 463 (open item 257).

**An exploration without a fault kind or a known finding (M400, tentative number).** Eight
onboardings kept copies of their manifest for this, and their shrinks spent hours on known causes.
Each part is its own commit; nothing recorded moved:
- `hydo explore --without <kind>[,<kind>...]` draws no fault of those kinds of `faults:`, and the
  shrinker never adds one. The first line names what it left out, and a kind that `faults:` does
  not allow is refused with one line and the exit status 5.
- `hydo explore --known-findings hydo/known-findings.yaml` counts a failure whose finding key the
  file names as known, and neither re-runs nor shrinks it (results additions `Failure.known`,
  `Summary.known`, the shrink state `known`). The reports list such failures apart from the
  problems. The key moved into `hydo_explore::findkey`.
- An item of `faults:` may name a build parameter, read as a list of kinds (one, several or none),
  and a check's claim whose parameter is empty is left out. `hydo explore` reads `faults:` and the
  claims with the image's parameter values, as it reads `guest:`.

On the scripted engine the VictoriaMetrics manifest with `--without corrupt` gave the exploration
of its copy `explore-nocorrupt.yaml` file for file. With the costliest shrink's finding known, the
stack's process exploration ran 63 shrink runs instead of 84, and Garnet's manifest 61 instead of
73. RocketMQ's manifest with `after_ack: "{{afterack}}"` reads with the claims of its copy
`hydo-offsets.yaml`. The references are the section "Leave a kind out of one exploration" of
`hydo guide faults` and the section "Leave known findings and fault kinds out" of `hydo guide
workflow`. The details are in `docs/HISTORY.md` Milestone 400.

**Three faults that the explorer draws by itself (M401, tentative number).** Three findings had
come only from schedules or clients written by hand. Each part is its own commit; nothing
recorded moved:
- A graceful stop: `K=<target>@<at>+<down>:term` sends SIGTERM before a step and SIGKILL when the
  service still runs 10 s later, and the reaction `term-<svc>` does it right after an event. With
  `term` in `faults:` (a format-1 addition) the explorer draws both, from streams of their own.
- Power cuts after a walk's setup: the walker writes `walk.setup_acked` after each write of its
  setup steps, and `hydo explore --setup-faults` cuts the power or kills a service right after
  the k-th of them. A form's redirect and a JSON `redirect` give a write's id.
- A membership change: `groups[].remove:` and `add:` (format-1 additions) name the system's own
  commands, and `J=<target>@<at>[+<back>]` runs them before a step. `--cluster-faults` draws
  removals, half of them of a member that the schedule has down then, and the shrinker drops
  them.

On hvx rqlite's variant `rqlite/faults/` lost a queued write at a graceful stop. The explorer drew
it blind and shrank it to the stop alone. NSQ's `nsqd` kept its messages at a graceful stop where
a kill lost them. Gitea's broken branch after a new repository came blind in 4 of 20 schedules. A
removal of a down rqlite node that never joined again came blind in seed 61 of 120. Its shrink
kept five other faults, because the restart has to meet a narrow window. The references are the
sections "Graceful stops" and "Groups of services and partitions" of MANIFEST.md, and `hydo guide
faults` and `hydo guide web-apps`. The details are in `docs/HISTORY.md` Milestone 401 (open item
204).

**Every listed fault kind by default from the epoch 10 (M530, tentative number).** For an
image built at the fingerprint epoch 10 or later, `hydo explore` with the strategies `random` (the
default) and `swarm` draws pauses, clock jumps and one-way network faults without `--new-faults`
(`hydo_image::EpochDefaults::explore_new_faults`). Before, only `--new-faults` drew them, and bug
campaign T explored ten apps whose `faults:` lists them without drawing any (Milestone 521).
`--no-new-faults` gives the draw of before. An image of the epoch 9 or older draws every seed's
schedule as before, and `process` and `swarm-pos` are unchanged. The line before the runs says
that the epoch draws those kinds and names `--no-new-faults`. On KVM over seeds 1-40, the Redis
quickstart failed in the same 9 seeds both ways. Flagsmith went from 6 failures and 2 findings to
12 and 6, and Snipe-IT from 11 and 6 to 16 and 9. In each app, 4 of the new failures were clock
steps back, which campaign T had found only with `--new-faults`. The details are in
`docs/HISTORY.md` Milestone 530.

**Explorations on many KVM runners (M304, tentative number).** `hydo explore --shard I/N`
explores the I-th of N contiguous parts of `--seeds`, with the split of `hydo ci run --shard`.
`hydo explore --merge DIR... --out DIR` makes one exploration of the parts without a VM. It
decides again what one exploration decides:

- the failures in seed order, and which failure of each class and signature is shrunk (the
  part's shrink, renumbered);
- the error kinds and their shrinks;
- the property table, and the liveness summary.

`exploration.json` gains `config.shard`, `shards` (each part's seeds, counts, host CPU, and wall
time) and `missing_seeds`, a results addition. On the scripted engine the merge of 7 parts
equals one exploration of the same 60 seeds file for file (`fake_engine`'s
`merge_equals_one_exploration`). The workflow `.github/workflows/explore.yml`
(`workflow_dispatch` and `workflow_call`) builds hydo and the image once, explores up to 20
parts on GitHub's `ubuntu-24.04` runners, and merges them. `ci/remote-explore.sh` starts it,
waits, and downloads the result. The merge compares no fingerprint across parts, because a
part's runner is an AMD or an Intel host. On GitHub's runners Redis in 8 parts gave one runner's
verdicts, signatures, and shrinks. Dragonfly in 20 parts found its snapshot finding in 9 of 60
schedules, in 31 minutes against 75 on one runner. Redpanda in 20 parts found findings 1 and 2
at the seeds where hvx found them, in 2 h 53 min. The details are in `docs/HISTORY.md`
Milestone 304.

**One shrink per problem of a merged exploration (M405, tentative number).** Parts explored with
`--shrink-later` shrink nothing, and `hydo explore --merge` lists each problem of the merged list
once in the merged folder's `unshrunk.json`, with one exploration's chain numbers. `hydo shrink
<merged dir> --problem N | --all` shrinks each problem once; `--list` prints the problems that
wait, and `--fold DIR...` puts the shrinks made in copies of the folder into it, without a VM. The
stream is written in the order one exploration writes it. On the scripted engine the merged and
shrunk folder equals one exploration of the range that shrank as it went. The merge counts a part
whose engine never ran a schedule (every first run `ERROR worker`) as not run (`unrun_seeds`,
`could_not_run`, results additions). `explore.yml` shrinks this way by default (`shrink:
merged`): one job per problem, then a job that folds the shrinks in. The details are in
`docs/HISTORY.md` Milestone 405 (open item 208).

**Workers on KVM (M500, tentative number).** The pool counts as busy the smaller of the
1-minute load average and the threads busy over 0.3 s of `/proc/stat`. So a build that just ended
leaves the pool its threads. hvx uses the same count, and the Mac keeps the load average. A KVM
worker counts twice its guest RAM and 256 MiB. The workers past that estimate wait for the first
ones' first runs. They start as far as the available memory keeps twice what one of the first
uses, and 1 GiB more. On GitHub runners of 4 threads, an exploration of 40 seeds after a build
took:

- 9.9 s instead of 18.9 s for the quickstart's Redis example;
- 369 s and 380 s instead of 724 s and 726 s for the voting app;
- 365 s and 376 s instead of 637 s and 639 s for the 16-service system.

Each exploration gave the same fingerprints with each program. The details are in
`docs/HISTORY.md` Milestone 500.

**Replays and the memory gate (M504, tentative number).** The replays after an exploration run
side by side. They go as far as the exploration's workers, the free threads, and the memory allow
(Milestone 247's replays and Milestone 258's recordings). The memory gate decides when the first
workers hold S1, and its wait counts as starting in `stats.json`. The Mac's pool counts busy
threads by `host_processor_info` and the load average, as Linux does. On a runner of 4 threads,
the 16-service system's command took 432 s and 437 s instead of 503 s and 498 s, with the same
fingerprints. Runs ahead of shrink rounds were tried and removed. M508 measured hvx and the Mac
(below). The details are in `docs/HISTORY.md` Milestone 504.

**hvx and the Mac after Milestones 500 and 504 (M508, tentative number).** The hvx pool keeps one
more VM (the guest RAM and the image) and 1 GiB free beside its workers' estimates. Four workers
of the four-service stack had left 2,488 MiB to 4,133 MiB of 31,780 MiB on the bare-metal
machine; the stack now gets 3. With `--workers N` a second `pool:` line says how many workers the
machine would give and why. On hvx 0.14.0 and this branch explored Redis, the voting app, and
the stack equally fast, with the same fingerprints. The stack's replays side by side saved about
14 s. On the Mac, with one VM at a time, the pool would give the release's examples 3 workers,
which the Mac's free memory limits. The details are in `docs/HISTORY.md` Milestone 508.

**The hvx pool's VMs made ahead (M516, tentative number).** Each hvx engine makes its next VM on a
helper thread while a run runs. Where it gives more workers, the pool's workers now make one VM
ahead between them instead (`HYDO_HVX_PREPARE_LOCK`, a lock file `.vm-ahead.lock` in the output
folder). Then a worker counts its VM, 256 MiB, and one guest RAM and data partition, and the pool
keeps two more VMs and 1 GiB free. On the bare-metal machine the four-service stack gets 4
workers instead of 3, which took 16 % less time and left more memory free. The voting app and
Redis keep their pools. The `pool:` line ends with "one VM made ahead between them" then.
`HVX_EXPLORE_PHASES=1` prints the wait for a run's VM (`fresh`), its restore (`r_snap`), and
`vm=ahead` or `vm=made`. The details are in `docs/HISTORY.md` Milestone 516.

**hvx workers reset their VMs in place (M525, tentative number).** In-place reuse
(`HYDO_HVX_REUSE`, Milestone 138) is on by default, and `HYDO_HVX_REUSE=0` turns it off. A worker's
engine keeps one VM, also at its start, and rewrites only the pages that the last run wrote, so no
run waits for a new VM. An image with several vCPUs, coverage tracing, and a CPU without EPT dirty flags keep making
VMs ahead. The pool counts one VM per worker, and its memory gate starts more workers from the
memory that the engines' READY lines say their snapshots hold (`held_mib=`). Explorations of 40
seeds on the bare-metal machine gave the same runs in less time. Redis took 23 % less, the
four-service stack 29 % less, and the voting app with 2 workers 24 % less. With the gate the voting app
gets 3 or 4 workers and took 39 % to 43 % less time than with its 2 before. The waits for VMs fell
from 15 % of the engine's time to 1 %. The next cost is the guest's recovery boot after a power
cut (45 % of the stack's engine time). The details are in `docs/HISTORY.md` Milestone 525.
**The KVM engine's accounts and the host's waits (M534, tentative number).** The KVM engine reads
each run's resource account from guest RAM itself (`RESOURCES`), as the Mac engine does. The host
no longer writes, reads, and deletes a dump of guest RAM at each account. The host thread of an
in-process engine sleeps at once after a `CONT` or a run's request, instead of looking for the
next report for up to 200 µs. On GitHub runners of 4 threads, an exploration of 40 seeds took
these times before and after:

| example | before | after |
|---|---|---|
| the quickstart's Redis example, Intel | 11.9 s to 12.0 s | 10.8 s |
| the quickstart's Redis example, AMD | 13.7 s to 14.1 s | 12.1 s to 12.3 s |
| the voting app | 377 s to 385 s | 357 s to 363 s |
| the four-service stack, AMD EPYC 9V74 | 478 s to 490 s | 438 s to 482 s |
| the four-service stack, AMD EPYC 7763 | 632 s to 637 s | 599 s to 603 s |

Every run gave the same verdict, fingerprints, accounts, and console files with each program.
The guest's own work is about 70 % of the engine's time. The details are in `docs/HISTORY.md`
Milestone 534.

**The recovery boot's parts (M537, tentative number).** `HVX_EXPLORE_PHASES=1` and
`HYDO_KVM_PHASES=1` print a `RECSTOP` line at each agent line of the recovery boot after a power
cut, with the host seconds and the guest's clock. On hvx a recovery boot of the four-service
stack took 6.2 s with one worker. The services' own starts took 5.4 s of it: MySQL 1.0 s, Kafka's
`setup:` command 1.2 s, and Kafka 3.2 s. The resource account's dump took 0.65 s. The engine
now reads the account itself (M406's section). With 4 workers each recovery boot of the stack
took 7.2 s instead of 8.5 s. Its explorations of 40 seeds took 155 s instead of 222 s, and
Redis's of 60 seeds 22 s instead of 39 s with 6 workers. On KVM a recovery boot of the stack
took 12.1 s with one worker. The services' starts were 94 % of it, mostly exits for the guest's
reads of the engine's clock, and the account's dump 2 %. The details are in `docs/HISTORY.md`
Milestone 537.

**The clock page on KVM (M564, tentative number).** On GitHub's runners the KVM engine spent
43 % (Redis) to 78 % (the four-service stack) of its host time on two kinds of stop. One is the
guest's read of the clock port, the other the system-call clock's breakpoint at every system
call (M498).
One clock read costs 12 µs to 29 µs on these runners, and one breakpoint's stop 7 µs to 14 µs.
From the fingerprint epoch 12 the guest kernels `bzImage-kvm-*-io-sc-pv` read the clock from a
page of their memory and count their system calls there. The engine counts each read as an exit
at its next real exit (`docs/design/kvm-engine.md`, "The clock page"). The guest reads the
values of reads that exit, and its timer interrupts come at the same reads. `HYDO_KVM_CLOCK_PAGE=0`
turns it off. Explorations of 40 seeds, before (the epoch 11) and after (the epoch 12):

| example | host | before | after |
|---|---|---|---|
| the quickstart's Redis example | AMD EPYC 7763 | 19.1 s, 18.8 s | 14.0 s, 13.5 s |
| the quickstart's Redis example | Intel Xeon 6975P-C | 18.8 s, 18.6 s | 12.2 s, 11.4 s |
| the voting app | AMD EPYC 7763 | 753 s, 745 s | 346 s, 355 s |
| the voting app | Intel Xeon 6973P-C | 565 s, 564 s | 260 s, 257 s |
| the four-service stack | AMD EPYC 9V74 | 633 s, 635 s | 348 s, 344 s |
| the four-service stack | Intel Xeon 6975P-C | 752 s, 725 s | 247 s, 248 s |
| the four-service stack | Intel Xeon 8370C | 615 s, 610 s | 362 s, 348 s |

Each schedule of the epoch 12 gave one value in every run. Redis's and the stack's gave one value
on AMD and Intel runners. The voting app's verdicts and `ctl` values were the same on both, and its `fp`
differed in 2 of 95 runs, as at the epoch 11. Of the 40 first runs of each example, 39 to 40 had the
verdict of the epoch 11. Nothing recorded at the epoch 11 moves. `HYDO_KVM_PHASES=1` also splits the time to an exit by the
exit's kind. The details are in `docs/HISTORY.md` Milestone 564.

**The console's strings on KVM (M569, tentative number).** With the clock page, the console was
the largest part of the KVM engine's time left. The console is the guest's 16550 serial port,
and each access to one of its registers is a VM exit. In a Redis exploration it made 73 % of the
exits: the output's bytes and, more, the host's typed input to the agent. From the fingerprint
epoch 12, where the engine offers the clock page, it also offers the console's strings
(`docs/design/kvm-engine.md`, "The console's strings"). The guest's 8250 driver copies a whole
string to the clock page and hands it over with one exit, and takes up to 256 typed bytes with
one exit. The bytes and their order stay the same. The patch is in the same four kernels
`bzImage-kvm-*-io-sc-pv`, which have new pins. `HYDO_KVM_CONSOLE_STRINGS=0` turns it off.
Explorations of 40 seeds, before (the clock page alone) and after:

| example | host | before | after |
|---|---|---|---|
| the quickstart's Redis example | AMD EPYC 7763 | 13.9 s, 13.5 s | 7.7 s, 8.1 s |
| the quickstart's Redis example | AMD EPYC 9V45 | 10.3 s, 10.0 s | 6.1 s, 6.2 s |
| the quickstart's Redis example | Intel Xeon 6975P-C | 12.4 s, 11.9 s | 6.3 s, 6.6 s |
| the quickstart's Redis example | Intel Xeon 8573C | 11.4 s, 11.4 s | 7.0 s, 6.9 s |
| the voting app | AMD EPYC 7763 | 369 s, 382 s | 296 s, 311 s |
| the voting app | AMD EPYC 9V74 | 331 s, 319 s | 262 s, 248 s |
| the voting app | Intel Xeon 8573C | 285 s | 237 s, 231 s |
| the four-service stack | AMD EPYC 7763 | 364 s, 366 s | 344 s, 334 s |
| the four-service stack | AMD EPYC 9V45 | 254 s, 270 s | 240 s, 246 s |
| the four-service stack | Intel Xeon 6975P-C | 213 s, 211 s | 202 s, 200 s |

Each schedule gave one value in every run. Redis's and the stack's gave one value on AMD and
Intel runners. The voting app's verdicts and `ctl` values were the same on both, and its `fp`
differed in 10 of 95 runs, as before the change in 5 of 108. Nothing recorded at the epoch 11
moves. `HYDO_KVM_PHASES=1` also counts the console's exits by register. The details are in
`docs/HISTORY.md` Milestone 569.

**Statistics of an exploration (M336, tentative number).** `hydo explore` and `hydo explore
--merge` write `stats.json` beside `exploration.json` (results type `stats`, an addition). It is
the host's record of the runs, so no run, fingerprint, or verdict moves. It has four parts:

- The curve of new behaviour: the distinct fingerprints, verdicts, property outcomes, error
  kinds, and error paths after each first run in seed order. The last quarter of the runs, at
  least 10, is judged `growing` or `flat`; the fingerprints are not judged.
- The cost: the engine's seconds by role and the share that re-runs and shrinks took. It also has
  the engine's clock, the host CPU and memory, and each worker's time busy, starting, waiting, and
  idle.
- The faults drawn, with the kinds that `faults:` allows and no schedule drew.
- How many first runs fit in a budget with N workers or N shards. `seeds_from: history` counts
  with the same function.

`hydo stats [DIR] [--json] [--budget T] [--workers N] [--shards N]` prints it. `hydo report`
prints a short section, and `hydo report --html` draws one inline SVG chart per judged measure.
The Redis quickstart's seeds 1-60 ran on the Mac engine (swarm, 4 workers, 62 s). The curve was
flat over the last 15 runs: 4 verdicts, the last new one at run 13, and 2 property outcomes. Re-runs and shrinks
took 39 % of the busy time, and an hour on 4 workers fits about 3,945 first runs. Pauses, one-way
network faults and clock jumps were never drawn (`--new-faults`). The reference is `hydo guide
workflow`, "How much was explored, and whether to run more"; the details are in
`docs/HISTORY.md` Milestone 336 (open item 169).

## Reports and comparisons

**A failure as one web page (M220).** `hydo report --html [DIR] [-o FILE]` writes one HTML file
for a run directory, an exploration directory or a `hydo ci run` output directory. It holds its
style sheet and one small script (the copy buttons) and loads nothing. The page shows the
summary, each failure with its minimal schedule and replay command, the failing run's timeline
(the events of `hydo inspect events`), and the first difference from a passing run. That run is
`--against RUN_DIR`, `--diff` (a `hydo diff` or `hydo explain` directory), or for an
exploration the minimal schedule's passing shrink candidates. It also shows the property table,
and for a CI run each finding's state against the base. The code is
`hydo/crates/hydo-cli/src/htmlreport.rs`, and `hydo guide inspect` describes the page in its
last section. Since M228 the page is in plain words for a developer who does not know hydo. It
says what broke and when it happens, as the schedule in sentences (`hydo_schedule::describe`).
It says whether it is a bug, with a label from the failure's class (`hydo_explore::advice`), and
it shows what hydo saw and the command to run in the project's folder. An exploration's failures are problems ranked by attention. Everything for
specialists is in one folded section at the bottom. Since M230 `hydo report` prints an
exploration's problems in the same words (`htmlreport/text.rs`), and `hydo report --details`
prints the technical report. `hydo explore` in a terminal ends with the problems counted. Outside
a terminal, or with `--json`, it ends with the JSON summary line that scripts read.

**The account of a failure (Milestone 567, tentative number).** For a failed run, `hydo run` and
`hydo report <run dir>` first print the failure's account. It has six parts. The first says what
the app promised, in the check's own words. The second says what hydo did: each fault with the
last request the app confirmed before it, and how long after. The third says what happened
instead: the ids the check names, and when the app confirmed them. Then come the likely cause, a
rule over the fault and the broken promise with the logs' error lines and code places, and the
replay command. The last says how sure hydo is, from the `hydo repro` runs in the directory or an
exploration's shrink. `hydo report` of an
exploration prints one account for each problem, and `hydo explore` ends with the first one's.
The web page shows the same parts at its top. The technical lines follow under `Details:`. The
code is `hydo/crates/hydo-cli/src/htmlreport/account.rs`, and the design is
`docs/design/explain-failure.md`.

**Contrast runs (Milestone 570, tentative number).** `hydo run --contrast` runs a failing
schedule's contrast runs after it: up to three variations, each with one change, picked by the
type of failure. A power cut gets a kill of every service at the same step and the cut moved two
steps. A kill gets a graceful stop, a pause gets a kill, and a race gets the same commands one at
a time. A clock step gets smaller steps and the other way, and a network fault gets each
direction alone. They run side by side when the machine has room, and none starts after 1800 s
(`--contrast-budget`). Each is a run directory under `<run dir>/contrast/`, and
`contrasts.json` keeps their outcomes. The account's likely cause says what they show and lists
each with its command. A measured cause takes the place of the guess from the fault. `hydo
explore --contrast` runs them for each problem after the exploration, into
`<explore dir>/contrasts/<tag>/`. The code is `hydo/crates/hydo-cli/src/contrast.rs`, and the
design is `docs/design/contrast-runs.md`.

**Which versions have a finding (M221).** `hydo versions <run dir | explore dir | "<schedule>">`
replays a finding's minimal schedule on versions of the system, oldest first. The versions are a
manifest parameter's values (`--param KEY=V1,V2`), git revisions (`--git A..B`, a checkout and a
`--build` command each), or images (`--images`). Each version is `reproduced` (the same finding
key), `passes`, `fails-otherwise` or `cannot-run`. The search replays the newest and the oldest
version, then bisects, assuming one change point, and names a contradiction. Images come from a
cache by input key. The answer is `versions.json` (the results addition `VersionsDoc`), and
`hydo report` prints it. Reference: `hydo guide workflow`, "Which versions have a finding";
proof: `docs/HISTORY.md` Milestone 221.

**Two versions on the same schedules (M298, tentative number).** `hydo compare-versions` runs
each schedule on version A and on version B and says where the two runs differ. The versions come
as for `hydo versions` (`--param`, `--git`, `--images`). The schedules are given, the saved
regressions (`--regressions`), or drawn from seeds as `hydo explore` draws them (`--seeds`), and
a drawn difference is shrunk with the explorer's candidates. It compares three levels:

- the verdicts and findings;
- the client's observations: `$HYDO_OUTCOMES`, the acknowledged and failed lists, and the
  `HYDO-HIST` records without their guest times;
- the stored state: each service's `compare:` dump (a format-1 addition, `HYDO-STATE` notes after
  the verdict) and what each check printed.

`--ignore`, `--ignore-json` and `hydo/compare.yaml` blank what may differ, and `--again DIR`
compares earlier runs again without a VM. The answer is `compare.json` (a results addition), and
`hydo report` and `hydo report --html` show it. On the Mac engine Redis `appendfsync always`
against `everysec` differs on 4 of 10 drawn schedules. One shrank to `disk=ioerr:1 | run`: with
`always` one failed write stops Redis. Two builds of one source and `hz 1` against `hz 10` agree
on every given schedule. Formance Ledger v2.4.0 logs the account race of its `UpsertAccounts`
rewrite in a run without faults, and v2.3.24 does not; every check holds on both. Design:
`docs/design/differential.md`; details: `docs/HISTORY.md` Milestone 298.

**Which settings break a promise (M299, tentative number).** `configs:` (a format-1 addition)
names build parameters of `params:` and the values to explore, the default first, with
`service:`, `doc:` and per value a `tradeoff:` note of what the documentation says it weakens.
`hydo explore --configs [MANIFEST]` builds one image per combination (`all` up to 12, else a
pairwise set; `one` changes one setting at a time) through `hydo versions`' image cache. It
explores each with the same seeds and prints a table of the classes of failure per combination.
Each class has its minimal schedule and replay command. Per failure it names the values it needs. A
failure found only with values that have a note, and not with a combination without one, is
labeled the setting's documented trade-off. The answer is `configs.json` (results type
`configs`); `hydo report` and `--html` show it. On the Mac engine, Redis's `appendfsync`
(`examples-mac/redis/hydo-configs.yaml`, seeds 1-20) with `always` passed all 20 schedules.
With `everysec` and `no` all 5 power-cut schedules lost acknowledged writes, shrunk to
`disk=cut | run C=1` and labeled by design. NATS 2.12.1's `sync_interval`
(`nats-jetstream/hydo/hydo-configs.yaml`, the same seeds) with `always` passed all 20. With the
default and with 10 s all 5 power-cut schedules lost acknowledged messages (Jepsen's 3.4),
labeled by design. Each proof took about two minutes. Reference: `hydo guide workflow`,
"Which settings break a promise"; proof: `docs/HISTORY.md` Milestone 299.

**Performance tests (M237).** With `perf:` in the manifest, each workload step is its own
workload call, and `result.json` gets `perf`: the work of the workload and of each step. The
unit on hvx is the guest's retired branches (the PMU branch clock). They are exact in every run.
On KVM and the Mac the unit is VM exits, which do not count CPU work. The comparison `hydo perf
compare A B` says each change in words. It exits 1 when the work grew by more than the threshold
(default 0.5 %). In the example `hydo/onboard/examples/perf-kv`, 1 % more handler work gave
+0.871 % in every run. A changed source with the same work moved a step by at most 0.086 %.
Guest time did not track the work. The reference is `hydo guide workflow`, "Performance tests";
the details are in `docs/HISTORY.md` Milestone 237.

**Problems of a failing disk apart (M531, tentative number).** Four fault classes break what a
system may assume of its machine: `io-errors` (`disk=ioerr`), `lying-disk` (`disk=lying`),
`damaged-disk` (`torn=`, `mis=`, `lse=`, `hang=`, `G=...:bad|rot`), and `corrupted-files` (`G=`)
(`hydo_explore::advice::FAILING_DISK`). Their problems have the label `Expected under a failing
disk` (`advice::Attention::FailingDisk`). The decision reads the fault, never the app. The
summary at the end of `hydo explore`, `hydo report`, the web page, and `hydo findings list` show
the problems with a working disk first. Those are the problems under kills, pauses, network
faults, clock jumps, and power cuts on a working disk. The page and `hydo report` put the others
under a heading of their own, and the title counts them apart: `hydo found 1 problem in your
Hydo setup, and 4 more only with a failing disk`. New error lines that came only from runs with a
failing disk are a problem of their own after that heading. A route of a finding takes the class
of its minimal schedule (`min_class`). `hydo findings record` gives an error kind the classes of
the runs in which it was new. The verdicts, the fingerprints, and `exploration.json` are
unchanged. The details are in `docs/HISTORY.md` Milestone 531. Since M533 (tentative number)
`report.md` (`hydo report --details`) has the failures of a failing disk in a
table of their own after the others. Their minimal reproducers come last, under the heading
`Minimal reproducers, expected under a failing disk`. The report of several explorations (`hydo
report A B`) has the new error lines as at most two problems, each made of every exploration's
kinds. Those of a working disk come after the other problems of a working disk. Those only of a
failing disk come after the problems of a failing disk. Its title counts the two apart.

## Continuous integration

**Continuous integration.** `.github/workflows/ci.yml` runs per push: formatting, clippy, and the
`fast` tests of the affected packages. `ci-full.yml` runs every test nightly and before a
release. `docs.yml` runs Vale on the documents (`docs/STYLE.md`). Details: `docs/CI.md`. The
equivalence corpora of hydo-manifest and hydo-build answer from a copy of the repository's own
files. They leave out the one `--check` line that depends on the host's files. So they pass on
the Mac and on the bare-metal machine (M361). Since M532 they also pass in a copy of the tree
without `.git`, such as an rsync copy on the bare-metal machine. git then reads an empty
repository made for the call, whose work tree is the copy, and applies the copy's
`.gitignore` files.

**Tests that share one process (M532, tentative number).** No test file that is folded into a
crate's program `it` sets the process environment: hydo-release's
`test_tiers::a_folded_test_file_never_sets_the_environment` fails on `env::set_var` or
`env::remove_var` there. hydo-drive's `drivers` program sets `HYDO_DRIVE_STATE` once, to one
folder of its process. Before, two of its tests each set the variable to their own folder, and
11 of 400 runs failed. After the change, 0 of 400 runs failed.

**hydo in a team's CI (stage 1 built, M197).** `docs/design/ci.md` designs hydo as part of a team's
own continuous integration in stages 0 to 4; stage 1 is built. `hydo ci run` builds the image, or
takes it from the image cache by input key, and explores it with the mode's fixed seeds. It decides
every finding against the base commit by replay: `new`, `pre-existing`, `present`, `changed`,
`fixed` or `unverified`. It replays the saved regressions and writes `ci-run.json`, `report.md`
and `junit.xml`. `hydo ci compare` compares two recorded runs offline. The settings are in
`hydo/ci.yaml` (format 1, `hydo/schema/ci-v1.json`). The adapters are the GitHub composite action
`action/action.yml` and the GitLab template `action/gitlab/hydo.gitlab-ci.yml`; `hydo guide ci`
is the recipe for other systems.

**Findings of a failing disk in `hydo ci run` (M533, tentative number).** A finding seen only
with a failing disk (each of its classes is one of `hydo_explore::advice::FAILING_DISK`) does not
fail `hydo ci run`, also when it is new, as with `hydo explore --fail-on` (M531).
`outcome.failing_disk` in `ci-run.json` lists such findings, `report.md` and `comment.md` list
them under "Expected under a failing disk", and `junit.xml` has them as skipped tests. The
headline counts them apart: `hydo: no new findings, 2 only with a failing disk (passed)`.
`hydo ci run --fail-on-failing-disk`, `fail_on_failing_disk: true` in `hydo/ci.yaml`, or `hydo
ci merge --fail-on-failing-disk` makes them fail as before (`outcome.fail_on_failing_disk`).
`hydo ci run` gives each error kind the classes of the runs in which it was new, as `hydo
findings record` does. A kind seen only with a failing disk is then decided and shown as such. The
run's web page puts such findings after the others under their own heading. Since M542 (tentative
number) the page of the history store (`hydo ci page`) does the same. Each finding card shows its
fault classes, the classes of the runs that saw it failing. A finding seen only with a failing disk
on every branch comes after the others, under `Expected under a failing disk`, and its timeline
rows come last. The title counts it apart: `1 open problem in hydo, and 4 more only with a failing
disk`. The table of runs says how many of a run's findings had only a failing disk.

**hydo in a team's CI, stage 2 (M223).** Four parts are built in a first form:

- Accepted findings: `hydo/known-findings.yaml` (format 1, `hydo/schema/known-findings-v1.json`,
  not staged into the image) and `hydo ci accept <key> --reason ...`. An accepted finding gets
  the state `accepted` and never fails a run. An entry whose schedule passes is listed for
  removal.
- Time budgets: `budget:` per mode in `hydo/ci.yaml` or `--budget`. The exploration is cut at a
  seed boundary in seed order (`hydo explore --time-limit`), the base explores the same seeds,
  and a partial run never calls a finding fixed.
- Shards: `--shard I/N` takes the I-th contiguous part of the seed range. `hydo ci merge` makes
  one run from the shards by finding key, without a VM; the action's `merge` input runs it.
- History: `hydo ci record` writes a directory store (`v1/<project>/runs/`, `findings.jsonl`,
  `state.json`), and `hydo ci run --history` replays the branch's open findings and marks
  `reappeared` ones.

**hydo in a team's CI, what makes a team keep it (M286, tentative number).** The rest of stage
2's list, from the history store:

- `hydo ci page --store DIR` writes one web page, `DIR/index.html`, that loads nothing. It shows
  each finding across commits and branches (first seen, fixed by replay, back again, accepted),
  a timeline per branch, and the runs with their seeds and budget. Each finding has its replay
  line, its `hydo ci accept` line, and a link to the report page that `hydo ci record --report`
  keeps in `v1/<project>/reports/`.
- `hydo ci run` writes `comment.md`, which the action posts and edits in place
  (`action/comment.sh`). It shows only what the pull request changed against its base: `new`,
  `reappeared`, `changed` and `fixed`. `hydo ci comment` makes it from a recorded `ci-run.json`.
- The `workflow_run` recorder `action/examples/hydo-record.yml` comments on and records a pull
  request from a fork, whose own token cannot write, in the line `pull/<number>`. The action's
  `recorded` input runs no VM.
- `seeds_from: history` (or `--seeds-from history`) turns a budget into the first seeds that fit,
  by the seconds per seed of the store's recorded runs. The run says which it used.

The comment, the page, and the budget ran on this Mac with the Mac engine; nothing ran on GitHub
(open item 67). The details are in `docs/HISTORY.md` Milestone 286.

**One findings store for every run (M365, tentative number).** `hydo findings record [RUN_DIR |
EXPLORE_DIR]` records the findings of a plain `hydo run` or `hydo explore` in the history store of
`hydo ci record`, in the same format (additions only). A record is a `ci-run` document with
`ci.name` `local`, `trigger` `manual` and `recorded_from` (`hydo run` or `hydo explore`), folded
into `findings.jsonl` and `state.json` as a CI run is:

- A finding seen again adds a sighting, never a second entry, and one folder recorded twice
  changes nothing (the id is the sha256 of its `result.json` or `exploration.json`).
- A `hydo run` of one of an open finding's recorded schedules that passes proves it fixed. A
  later sighting brings it back; absence keeps it open.
- The store is `--store`, else `HYDO_FINDINGS_STORE`, else `~/.hydo/findings`. The project is
  the `name` of the image's manifest, and the branch and commit come from git, else `local`.
- A record holds no path of this machine: file names only, no engine arguments, and a replay
  line that hydo makes.
- `hydo findings list|show|history [--json]` read each finding's line of recorded runs, with
  filters. `--json` is the results document `findings` (`hydo/schema/results-v1.json`).
- `hydo run --record-findings` and `hydo explore --record-findings` record at the end, and `hydo
  ci page` shows the records with their command.

It ran on the scripted engine and on the Mac engine with the Redis quickstart example. The
reference is `hydo guide workflow`, "Keep the findings of your runs"; the details are in
`docs/HISTORY.md` Milestone 365 (open item 187).

**The KVM engine's scripted tests (M416, tentative number).** `cargo test -p hydo-kvm` runs the
engine on the scripted vCPU (`hydo_kvm::script`), without KVM. Each engine of these tests gets its
own temporary folder. Its name holds the process id and a count. The name had the time in microseconds
before, so two tests could share a folder and one engine could read an empty initrd. Its
fingerprint then differed from the pinned value. Under load the fingerprint tests pass in every
run. Since M421 the test `engine::a_loop_the_observer_cannot_prove_still_ends_as_a_spin_in_time`
counts the engine's checks of the SPIN limits in the stretch without exits, at most 10, not the
host time of the whole run. The SPIN came at the fourth or fifth check, and without the host-time limit
after 16 to 22. A loaded host makes fewer checks in the same host time. The SPIN line gives both
times with two decimals.

## Documentation

**Onboarding without a hand-written client (M402, tentative number).** `hydo onboard --auto
[DIR]` gives a repository with a Compose file its first exploration in minutes. After the import
it writes the plan of hydo's ready-made client, `hydo-drive` (`hydo/workload/helper_drive.conf`),
which writes items of its own and records each as a `send` of the messages history `drive`. A
service gets a resource from its image (a Redis-compatible store, Meilisearch), from the
repository's OpenAPI description, or from the write routes. A store that syncs each write
acknowledges with its answer, any other store with the answer of `SAVE`. The messages check
`writes` reads every acknowledged item back with `acked_outcome: {effect: recorded}`, and two
`eventually_` checks compare replicas with their primary and test that writes are served after
the heal. Then `--auto` fetches the images, builds, runs once without faults, and explores 20
seeds of the process strategy without shrinks. A step that needs a person stops with one line.
`hydo-build` stages `/bin/hydo-drive` only for an image whose commands name it, so no other image
changed. On hvx the first clean run came 37 to 149 s after the start. The first exploration
reached Dragonfly's findings 1 and 2, Valkey's finding 1, and Meilisearch's finding 2. On ntfy,
never onboarded before, two edits by hand were needed, and a power cut lost the last acknowledged
message of its SQLite cache (a candidate, not posted). Since M421 the import leaves out a
Compose `user:` that a person must fill in, such as ntfy's `UID:GID` or an unset `${UID}`. A
warning and a comment say so, and the service runs as its image's user. The reference is the section "A
client without code" of MANIFEST.md, the how-to `hydo guide workflow`, and the design
`docs/design/auto-onboard.md` (open item 205).

**More drivers for `--auto` (M427, tentative number).** `hydo-drive` also speaks NATS with
JetStream, S3 with signature version 4, and Kafka's protocol, and its HTTP driver signs in,
uploads multipart forms, and reads in a chain. A PostgreSQL, MySQL or MariaDB service gets `hydo
sql-gen`'s workloads `set` and `bank`. Directus, Paperless-ngx, Immich, n8n, and Mattermost are
known by their images, with their sign-in. A Kafka node's listeners come from the repository's
properties files, and the members of a Kafka cluster start together. `--auto` shrinks the data
disk, then the root partition, when the disk would pass the 4096 MiB that hvx maps. The import
gives every image service a writable `/var/tmp`, and a service whose user is not root a writable
copy of its home (`dst: "~"`, unless the home holds more than 32 MiB). On hvx, `--auto` from the
Compose file alone reached a clean run 3 to 5 minutes after the start on Directus, n8n,
Mattermost, and Kafka. It finished 20 seeds in 9 to 23 minutes. Only Kafka's exploration failed,
with the loss of acknowledged records after a power cut that Kafka documents. Paperless-ngx
stopped at its supervisor, which must be process 1. None of the findings of the hand-written
clients was reached (open item 229). `hydo-drive` was `3ae771fd…` (x86_64) and `5caafbb8…`
(arm64) then.

**The operations of real findings for `--auto` (M429, tentative number).** An HTTP resource of
the plan can read the collection's list and its count (`list`, `count`). It can change one field
of a parent while children are written, and compare the parent's count with its children
(`patch`, `aggregate`, `children`). It can follow work that the API answers before it is done
until the work ends (`job`, `status`, `done`, `ends`). A `keep` line gives a later line the id that a setup request
made, and the manifest then gets `test.first_records: true`. A `documented` line names a loss
that the system documents; after that fault such a loss is the assertion
`drive.<id>.documented_loss`, which `--auto` lists in `hydo/known-findings.yaml` and passes to
its exploration. The generator gives these lines to Directus, Mattermost, n8n, Kafka, and Redis
with `appendfsync everysec`, and from an OpenAPI description. A database that a known web app
names in its environment gets no `hydo-sql` workload. On hvx, from the Compose file alone, n8n
reached the example's finding (executions left `running` after PostgreSQL restarted) about 10
minutes after the start. Mattermost reached its channel count that loses posts in all 20
schedules, the first after about 7 minutes. Kafka's 7 failures were all its documented loss,
reported as known. Directus reached nothing (open item 231). `hydo-drive` is `b3be2efb…` (x86_64)
and `e31373ee…` (arm64).

**Rails routes, Mastodon and Strapi for `--auto` (M432, tentative number).** `hydo rules scan
--kind writes` reads Ruby on Rails's routes files (`config/routes.rb` and the files it draws).
A Rails route's body holds what its controller permits. `--auto` knows Mastodon by its image.
`workload/first_drive_0_mastodon` makes a user with the plan's token through `rails runner`, and
the web service's address goes into `ALTERNATE_DOMAINS`. The items are replies to one thread,
whose `replies_count` is compared with its replies. `--auto` knows Strapi by its `package.json`.
It writes entries of the first collection type through the administrator's content manager, and
uploads that it reads back from `/uploads`, whose folder becomes a volume. A Redis-compatible store that
a known web app names gets no workload of its own. `hydo build --check` warns about a folder that
a build step gives to the service's user, and `--auto` mounts a tmpfs there. A run without
faults that fails on the read-only root names the mount line. The final SQL checks of `hydo sql-gen`
ask again for up to 180 s while the database does not answer. On hvx, from the Compose files alone, Strapi reached the example's finding (acknowledged uploads gone after a power cut) in 7 of 20 schedules, 10 minutes after the start. Mastodon's run found a thread whose `replies_count` was 18 with 22 replies after a power cut. It came in 1 of 20 schedules, 102 minutes after the start, and the favourite findings were not reached.

**Checks that stop waiting (M432, tentative number).** An `eventually` check whose failed try
prints a line `HYDO-DECIDED` ends its wait. With `hydo explore --known-findings`, the check of a
known finding stops at its first failed try 60 s after its anchor. On 5 schedules of the Mastodon example, the checks of a known finding stopped 62 to 72 s after the heal instead of 244 to 255 s. Their runs took 11% less time, and the exploration's wall time did not change, because hvx runs an idle guest's waiting fast.

**Inodes (M432, tentative number).** A `mke2fs` of a tree that fails, such as a writable layer
of about 96,000 files, runs once more with an inode count from the tree.

**Campaign J's gaps (M434, tentative number).** `writable: overlay` keeps an image service's
tree in the root and its changes in `/data/.hydo/overlay/<service>` on the data disk. Each such
service gets 256 MiB besides `data.size_mib`. On hvx the image carries overlayfs as a module of
hvx's kernel (`overlay.ko`, one more module of the Linux release). On the Mac and KVM such an
image boots the kernels for containers. `drop:` leaves paths out of a service's tree. The Zulip
example runs the published image with both and `root.size_mib: 3264`. It has no slimmed image
and no tmpfs mounts now.
`hydo-drive` sends a login answer's fields in named headers (`token json <path> as <Header>`).
`--auto` knows `Rocket.Chat` by its image and adds its administrator and settings to the service's
`env:`, and the route scan reads `API.v1.addRoute`, `API.v1.post` and their chains. The Mac's
size estimate reads the layers' members near the room. The diagnosis names
`restricted-workspace`, also in a command's output. `hydo-drive` is `813a5a64…` (x86_64) and
`8b1669d5…` (arm64).

**Keys and plans that only hvx ran, on the Mac engine (M440, tentative number).** `own_parent:`,
`ulimits:`, `aliases:`, a tmpfs on `/tmp`, `guest.ready_as_user`, `guest.resolv_conf`,
`guest.faults_file` and `guest.violation_logs` work on the Mac engine. An arm64 image with a
`writable: overlay` service boots the kernel for containers (`Image-explore-containers-io`), which
has overlayfs. Before the fix it booted the default kernel, and the service did not start. The
x86_64 build still records KVM's default kernel for such an image (open item 241). `hydo onboard
--auto` ran Directus's and Mastodon's plans with the arm64 `hydo-drive` (`8b1669d5…`). On the
Mac the import's `guest.ram_mib` leaves out the root, which lives in guest RAM, so a person raises
it (open item 241).

**Documentation.** `docs/STYLE.md` is the writing standard. `sh ci/vale.sh` checks 70 documents
(`sh ci/vale.sh --list`), and `cargo test -p hydo --test it docs::` checks their links and the
facts and commands of `README.md` and the quickstarts. Release step 6a is a docs review by a
fresh reader (`docs/RELEASING.md`). Before M187 this file held the full current state; that text
is kept verbatim in `docs/HISTORY.md` Milestone 187. `docs/USE-CASES.md` (M300) maps every use
case to its status (`built`, `partly built`, or `idea`) and lists the ideas not built yet.
