# What works where

hydo runs a guest on one of three engines. Check this table before using a feature:

- `hydo build --check` validates the schema only.
- The full `hydo build` refuses a feature the architecture lacks.
- A run refuses a schedule token its engine cannot apply (`UNSUPPORTED on kvm: host token cf=20
  needs hvx`), and a token that names a service, link, fake, or knob the image does not have.

State of hydo 0.16.0 (2026-12-28).

- **hvx** (the Linux release, `hydo-linux-<version>`): x86_64 guests on an Intel VT-x machine,
  through hydo's kernel module (`hydo module install`). The reference engine: every feature.
- **kvm** (`--backend kvm`, or `HYDO_BACKEND=kvm`; in the Linux release since 0.2.0): the same x86_64 images on
  stock Linux KVM (`/dev/kvm`, no module, no root; also in a VM with nested virtualization). Guest
  time is counted in VM exits, as on the Mac. It needs the KVM build of the image's guest kernel:
  `bzImage-kvm-io` for an image built at fingerprint epoch 7 or later, `bzImage-kvm-cg` from epoch
  3, and `bzImage-kvm` for an older one. `hydo doctor --backend kvm` says whether it is there. Its fingerprints are its own: `hydo
  repro` across engines compares verdicts.
- **hvm** (the Mac release, `hydo-mac-<version>`): arm64 guests on an Apple Silicon Mac, through
  Hypervisor.framework. The arm64 build (`hydo-build --arch arm64`, which the Mac release runs)
  supports every manifest feature except `guest.cpu: v3`. `network: bridge`, `addr:` and `faults:
  [freeze]` build the image for a second Mac guest kernel, `Image-explore-netns-io`, which the image
  records and hydo boots by itself. An image built at fingerprint epoch 7 or later boots
  `Image-explore-io` or `Image-explore-netns-io`, which have cgroups and `/proc/<pid>/io`. An image
  built at epoch 3 to 6 boots `Image-explore-cg` or `Image-explore-netns-cg`. An older image boots
  `Image-explore` or `Image-explore-netns`, the kernels it was recorded with.
- **hydo's repository on x86_64 Linux**: the `hydo-build` program (`cargo build --release -p
  hydo-build`) with the helper programs built from source (`hydo/crates/hydo-world/build.sh` for
  `hydo-world`, `hydo/crates/hydo-read/build.sh` for `hydo-read`, `hydo/onboard/hydo-grpc-gen` for
  the gRPC generator and its static client) and the pinned tools of `docs/BUILD-PINS.md`.

Every image's first process is the guest agent `hydo-agent`, driven by `hydo` itself; a release
is Rust programs only and needs no Python.

## The project format

| feature | hvx (Linux release) | kvm | hvm (Mac release) |
|---|---|---|---|
| services, `root.files`, data disk, `knobs:`, `provision:` | yes | yes | yes |
| `hydo/` folder: commands, checks `final_`/`always_`/`eventually_`, regressions | yes | yes | yes |
| `eventually` liveness checks | yes | yes | yes |
| Docker/OCI images (`image:`), `hydo compose` | yes | yes | yes (a big image root needs a bigger `guest.ram_mib`: the root is in guest RAM) |
| `guest.ram_mib` | 256–8192 | 256–8192 | 256–8192 |
| `guest.clock_after_cut`, `guest.outcomes_after_cut`, `guest.files_after_cut` | yes | yes | yes |
| `services[].start_after`, `services[].logs`, `root.fix_pyc` | yes (not run on hvx yet) | yes (not run on kvm yet) | yes |
| `guest.cpu: v3` (AVX/AVX2) | yes | yes (on a host with AVX2; `hydo doctor --backend kvm` says) | no (arm64) |
| `guest.cpu_cache` (the CPUID cache leaves; on by default for images built at fingerprint epoch 2) | yes (a module with `HVX_VM_CPU_CACHE`) | yes | ignored (arm64) |
| `guest.kernel: containers` (a guest kernel for containers: namespaces, cgroup v2 limits, overlayfs, NAT, iptables, ipsets) | changes nothing (the kernel has the options; the network ones are modules that the image loads) | yes (`bzImage-kvm-containers`; k3s needs `--vcpus 2` for the cpuset controller, then stops with SPIN) | yes (`Image-explore-containers`; runc needs `--no-pivot`; k3s stops with SPIN) |
| `params:` (build variants, `hydo build --set k=v`) | yes | yes | yes |
| `addr:` and link faults between services | yes | yes | yes (second guest kernel) |
| `network: bridge` (a network namespace per service) | yes | yes | yes (second guest kernel) |
| network and one-way faults on a port | yes | yes | yes |
| `faults: [freeze]` (`F=`, freeze sweeps) | yes | not run on kvm yet | yes (`F=` and `--freeze-call`; freeze sweeps not yet run on the Mac) |
| `checks:` / `linearizable_` / `list_append_` history checks | yes | yes | yes |
| `buggify: true` | yes | yes | yes |
| `hydo-read`, `hydo-check` | yes (`guest/hydo-read`) | yes | yes (`guest/hydo-read`) |
| `fakes:`, `proxies:`, `H=` protocol faults, `hydo-world` checks | yes | yes | yes |
| `errors:` error logs as findings, `hydo errors`, `hydo/known-errors.yaml` | yes | yes | yes (the arm64 build with `errors:` was not run) |
| `hydo onboard --auto` and its client `hydo-drive` (`guest/hydo-drive`, staged only when a command calls it) | yes | yes (not run on kvm yet) | yes (not run on the Mac yet) |
| `type: api-consistency` checks and `hydo-drive api` (Milestone 571, tentative number; `hydo onboard --auto --consistency`) | yes | yes (not run on kvm yet) | yes (not run on the Mac yet) |
| `hydo-grpc-gen` generated drivers | yes (`bin/hydo-grpc-gen`, x86_64 client) | yes (the same images) | not shipped (generate with `--arch amd64,arm64` in the repository, copy `hydo-grpc.arm64`) |

## Schedules and exploring

| feature | hvx | kvm | hvm |
|---|---|---|---|
| guest tokens `K= P= X= N= O= C= T= F= H= A= W= B=` and knobs | yes | yes | yes |
| storage faults of one service `G=`, `L=` (services with `storage:`; `L=` needs `size_mib:`) | yes | yes | yes |
| upgrades and rollbacks `U=` (services with `versions:`), `--upgrades` | yes | yes (not run on kvm yet) | yes (not run on the Mac yet) |
| versions of a service from an image, and an upgrade inside a step (`U=<target>@<at>~<ms>:<version>`) | yes | yes (not run on kvm yet) | yes (not run on the Mac yet) |
| answers in another order and double submits (`H=...:order=<k>`, `H=...:twice`, `--answer-faults`), a link cut inside a step (`N=<svc>@<at>~<off>:<dur>`, `--link-cuts`) | yes | yes (not run on kvm yet) | yes (not run on the Mac yet) |
| disk faults `disk=cut`, `disk=ioerr:<p>`, `disk=lying:<p>` | yes | yes | yes |
| a graceful stop (`K=<svc>@<at>:term`, `term-<svc>`, the fault kind `term`), a cluster's membership change (`J=`, `groups[].remove:` and `add:`, `--cluster-faults`), and power cuts and kills right after a walk's setup (`walk.setup_acked`, `--setup-faults`) | yes | yes (not run on kvm yet) | yes (not run on the Mac yet) |
| an exploration without a fault kind or a known finding (`--without <kind>`, `--known-findings FILE`) | yes (not run on hvx yet) | yes (not run on kvm yet) | yes (not run on the Mac yet) |
| one shrink per problem of a merged exploration (`--shrink-later`, `--merge`, `hydo shrink <merged dir> --problem N \| --all`) | yes (not run on hvx yet) | yes | yes (not run on the Mac yet) |
| guided videos of a web app's findings (`browser.explore.film: full`, `hydo report --video`; Chrome and ffmpeg on the host) | yes | yes (not run on kvm yet) | yes (not run on the Mac yet) |
| a power cut at the k-th disk FLUSH (`cf=`), `--more-faults` (it draws `cf=`) | yes | no | no |
| several vCPUs (`--vcpus N`, `--turns`, `--sweep turns`) | yes (turns of guest branches) | yes (turns of VM exits, the SMP guest kernel `bzImage-kvm-smp-io`) | no |
| tick jitter (`--timing`, `tj=`) | yes (branch-counted ticks) | yes (counted in VM exits) | yes (counted in VM exits) |
| forced preemption (`--preempt`) | yes (`pp=`, `xt=`) | yes (`pct=`, counted in VM exits) | yes (`pct=`, counted in VM exits) |
| pauses of the workload (`P=workload@<at>~<off>:<dur>`, `--pause-workload`) | yes | yes (not run on kvm yet) | yes |
| pauses of threads of the workload (`P=workload/<thread>@<at>~<off>:<dur>`, `--pause-thread`) | yes | yes for an image built at fingerprint epoch 3 or later (the guest kernel `bzImage-kvm-cg`, from epoch 7 `bzImage-kvm-io`); an older image is refused before any VM | yes for an image built at fingerprint epoch 3 or later (`Image-explore-cg`, from epoch 7 `Image-explore-io`); an older image is refused before any VM |
| code coverage (Intel Processor Trace) | yes | no | no |
| error paths and the live map of the code (`error_paths: true`, `all_functions: true`, `--live`, `--showcase`) | no (a run says that nothing was watched) | no (a run says so) | yes |
| every guest thread's stack at a stop (`hydo inspect stacks`) | yes | yes (with the kernel's `.btf` file, `hydo guide inspect`) | yes (with the kernel's `System.map` and `.btf` files, `hydo guide inspect`) |
| each service's resources at its exit and at the verdict (`resources` in `result.json`) | yes (with the kernel's `System.map`) | yes in the code (with the kernel's `.btf` file), not run yet | yes (with the kernel's `System.map` and `.btf` files) |
| a counter loop with no VM exits (`while (flag) n++`) | interrupted by the PMU clock | resolved in the rewind mode (`spin=rewind`, automatic) | resolved in the rewind mode (automatic) |

Where a feature is missing, say so in the report and offer the closest substitute:

- a shell read-back loop instead of `hydo-check` (`hydo guide invariant-patterns`);
- a hand-written driver instead of a generated one;
- a port fault instead of a link fault;
- `--strategy process` without `--more-faults` on kvm and the Mac.
