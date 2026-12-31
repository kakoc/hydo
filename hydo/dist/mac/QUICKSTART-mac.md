# hydo on a Mac: quickstart

hydo runs your software in a deterministic virtual machine and injects faults: crashes, pauses,
clock jumps, disk errors, a disk that loses acknowledged writes, and power cuts. Because every
run is deterministic, each failure it finds comes back as a short schedule string that replays
bit-for-bit. This guide takes you from installing to your first exploration and a reproduced
failure. It needs an Apple Silicon Mac (M1 or later) with macOS 13 or later, and about ten
minutes. You do not need a Linux machine, root, a compiler, Python, Go, Rust, Nix or Docker:
the release is complete as it is.

Words this page uses:

- Guest: the arm64 Linux system that runs in hydo's virtual machine. Guest image: the files that
  hold a guest's programs and data, which `hydo build` writes.
- Workload: the commands that act as your system's client during a run. It is split into
  numbered steps; a step is one part of it, for example one write.
- Schedule string, or schedule: one line of text that names the faults of one run,
  `<host part> | run <guest part>`. The host part sets up the machine, for example `disk=cut` (a
  disk that loses unflushed writes at a power cut) or `dseed=<hex>` (the seed of the disk's
  faults). The guest part places faults before steps of the workload, for example `C=12` (a power
  cut before step 12). Each such word of a schedule is a token; `hydo guide faults` lists them.
- Seed: a number from which hydo draws a schedule. `hydo explore --seeds 1-20` draws one schedule
  from each of the seeds 1 to 20, the same ones on every machine.
- Fingerprint: a hash of the guest's whole final state. The same schedule on the same image
  gives the same fingerprint.
- Verdict: the run's outcome: `OK`, `VIOLATION` (an invariant, a property that must always hold,
  failed), or `ERROR` (the run could not finish its workload). A run can also end at a busy-wait
  loop (`SPIN`); the section "A program that busy-waits" says what hydo does then.
- Recovery: after a power cut, hydo boots the guest again on what the disk kept and runs the
  invariants there.
- VM exit: a moment when the guest stops and the engine (`hydo-hvm`) handles something for it.
  hydo's guest time on a Mac counts VM exits. A tick period is the time between two timer
  interrupts of the guest.
- Agent: every image carries hydo's small program `hydo-agent`. hydo drives the run through it,
  so each `hydo run` prints `hydo: an agent image: the host controller drives the run
  (/etc/hydo/control)`.
- Fingerprint epoch: the generation of hydo's fingerprints. `hydo build` prints it, for example
  `fingerprint epoch 12`. Runs of one epoch give the same fingerprints.
- `hydo inspect`: opens a finished run's last state to read its logs, files, and thread stacks.
  A failing run and `hydo report` name it; `hydo guide inspect` explains it.

## 1. Install

The easiest way is Homebrew:

```sh
brew install kakoc/tap/hydo
hydo doctor
```

The formula (in the tap https://github.com/kakoc/homebrew-tap) installs this release as it is
into `$(brew --prefix hydo)/libexec`, puts `hydo` on your PATH and runs `hydo setup` there.
`hydo setup` checks and prepares the installed files; the list below says what it does. With
Homebrew, `~/.hydo` in the rest of this guide is that `libexec` directory:
`cp -R "$(brew --prefix hydo)/libexec/examples/redis" ~/hydo-redis` copies the first example.
`brew uninstall hydo` removes it again.

With `cargo install hydo` (the README), `hydo setup` puts the release into
`~/.hydo/versions/0.16.0`, and `~/.hydo` in the rest of this guide is that folder:
`cp -R ~/.hydo/versions/0.16.0/examples/redis ~/hydo-redis` copies the first example.

Without Homebrew, download the release and its checksums, check the tarball, unpack it, and run
its installer. The installer copies hydo into `~/.hydo` and runs `hydo setup` there, then
`hydo doctor`.

```sh
curl -LO https://github.com/kakoc/hydo/releases/download/v0.16.0/hydo-mac-0.16.0.tar.gz
curl -LO https://github.com/kakoc/hydo/releases/download/v0.16.0/SHA256SUMS
shasum -a 256 -c --ignore-missing SHA256SUMS
tar xzf hydo-mac-0.16.0.tar.gz
./hydo-mac-0.16.0/install.sh
export PATH="$HOME/.hydo/bin:$PATH"
```

`hydo setup` does four things:

- It checks that this Mac can run hydo: Apple Silicon, macOS 13 or later, and
  Hypervisor.framework, the part of macOS that runs virtual machines.
- It checks every file against the release's `SHA256SUMS`, and against the sha256 pins built into
  `hydo`. The pins are the sha256 values that `hydo` itself expects for the guest kernels, the
  guest tools, and the guest programs.
- It removes the quarantine attribute that a download leaves on the files.
- It checks the signature of the engine `bin/hydo-hvm`, which needs Apple's hypervisor
  entitlement. The release's engine is signed with hydo's Developer ID and notarized by Apple. An
  engine without a signature, for example from a build of your own, is signed on this Mac, and
  `hydo doctor` then names the signature `ad hoc`.

A damaged or incomplete download is refused with the name of each file that does not match. Running
`hydo setup` again does nothing on a complete installation; `hydo setup --check` only reports
(exit status 0: nothing to do, 1: a file is damaged, 3: setup has steps left).

The installer changes nothing outside `~/.hydo` and needs no sudo. The `hydo doctor` that it runs
asks GitHub's release list for a newer hydo, at most once a day; `HYDO_UPDATE_CHECK=0` or
`HYDO_OFFLINE=1` turns that off. When `gh` is on your PATH, the check uses its GitHub login
(`gh auth token`), and `gh` can write its own state files under `~/.local/state/gh`. The
installer's option `--add-to-path` puts `~/.hydo/bin` on your PATH in your shell startup file
(`~/.zshrc` for zsh, `~/.bash_profile` for bash). `hydo doctor` repeats the checks at any time,
including what `hydo setup --check` would fix; on a complete installation it ends with `doctor:
all checks passed`.

With `--prefix DIR`, the installer copies hydo into `DIR`: read `DIR` wherever this guide says
`~/.hydo`. hydo keeps its cache in `~/.hydo` with any prefix (`HYDO_HOME` names another
folder), so a full removal deletes both: `rm -rf DIR ~/.hydo`. Without `--prefix`, `rm -rf
~/.hydo` removes hydo again. If `--add-to-path` wrote a PATH line into your
shell startup file (`~/.zshrc` or `~/.bash_profile`), delete that line by hand. `rm -rf hydo-out
.hydo` removes a project's outputs.

## 2. Run the bundled example: Redis

The release contains a ready example: Redis 7.2 with its append-only file on a virtual disk, and
a workload that stores 20 keys. Its one invariant says that every write the client saw
acknowledged is still there afterwards. Its manifest, `hydo.yaml`, describes all of this. Copy the
example somewhere and build its guest image:

```sh
cp -R ~/.hydo/examples/redis ~/hydo-redis && cd ~/hydo-redis
hydo build hydo.yaml
```

This writes into `hydo-out/`:

- `explore-ob-redis-arm64.cpio.gz`, the guest's root, and `explore-ob-redis-arm64-disk.img`, its
  data disk: together they are the guest image;
- `explore-ob-redis-arm64.cpio.gz.json`, the build record: which hydo built the image and from
  which manifest.

The other files there (`explore-ob-redis-arm64-data.img` and the folder
`explore-ob-redis-arm64-root/`) are steps of the build. The data disk (`data.size_mib`, 64 MiB here) is on the Mac's disk
twice, so the example's `hydo-out/` holds about 160 MB after the build. The 512 MiB data disk of
the `hydo init` skeleton (section 5) takes about 1 GB.

Building the same `hydo.yaml` again gives the same bytes:
`shasum -a 256 hydo-out/explore-ob-redis-arm64.cpio.gz` prints `bb7cef47db420b1d…` before and after
a second `hydo build hydo.yaml`. `appendfsync` is the Redis setting that
decides when Redis writes its log to the disk: `always` (the example's default) after every
write, `everysec` once a second.

Run one schedule with no faults. Then run one with a power cut before step 12, while Redis is set
to sync its log only once a second. The workload's 20 steps count from 0, and step 5, for
example, writes the key `k:5`.

```sh
hydo run "disk=none | run"
hydo run "disk=cut | run C=12 R=everysec"
```

`R=everysec` is a guest token that sets Redis's `appendfsync` to `everysec` for this run. A knob
is such a setting of the system that a guest token changes; the example's `hydo.yaml` lists its
knobs under `knobs:`. Each command prints a `RESULT` line. Its `verdict=` field is the outcome,
and `HYDO-ORACLE:` marks the verdict of the invariants. `fp=` is the fingerprint; the other
fields are hydo's own counters and hashes. The first ends `verdict=HYDO-ORACLE: OK invariants=1
held (redis.acked_writes_survive: acked=20 all present)` (fingerprint `97cfc75941d12d56`). The second prints a violation: an acknowledged key is gone after the power
cut (`key k:1 lost`, fingerprint `6b632cb24867e2a5`; the check stops at the first lost key).
That is the window of `appendfsync everysec` that Redis documents
(https://redis.io/docs/latest/operate/oss_and_stack/management/persistence/), and the run
reproduces it every time. Run either command again and the fingerprint
(`fp=`) is the same. With the default `appendfsync always`, the same cut loses nothing:
`hydo run "disk=cut | run C=12"` ends `OK` with `acked=12 all present` (fingerprint
`272419e9e717f5a9`).

`hydo run` exits with the status of its verdict: 0 for OK, 1 for a VIOLATION, and 2 for an
ERROR or a run that could not start. A script tells a pass from a failure by this status, or by
`verdict.kind` in the run's `result.json`. `hydo guide workflow` lists the statuses of every
command.

Network faults work the same way. `O=` is a fault in one direction of a service's traffic:
`O=redis@5-10:resp:loss,100%` drops every reply (`resp`) Redis sends from step 5 up to step 10,
that is during steps 5 to 9. The client times out on those five writes and does not count them
as acknowledged:

```sh
hydo run "disk=none | run O=redis@5-10:resp:loss,100%"
```

It ends `OK ... acked=15 all present`: the 15 writes the client saw acknowledged are all there.
Again, a second run gives the same fingerprint (`0f4fe26384bb3f1c`).

hydo can also vary thread timing. The host part of a schedule can delay the guest's timer
interrupts by a seeded number of VM exits. That changes where the guest switches threads. In the
schedule below, `tj=7` is the seed of the delays, `tjpm=500` is the chance of each tick, in
1,000, to be delayed, and `tjmax=500` is the longest delay in VM exits:

```sh
hydo run "disk=none tj=7 tjpm=500 tjmax=500 | run"
```

The `RESULT` line gains `tjk=` (the first and last tick period touched) and `tjn=` (how many
ticks were delayed). The fingerprint differs from the untimed run, because the timing changed
the guest's state, and it is the same on every run of this schedule (`60a32c1b5eb5813f`, with
`tjk=258-267 tjn=7`). `hydo explore --timing`
adds such timing to the schedules it generates.

### A program that busy-waits

Some programs wait in a tight loop on a memory value without any system call, so the loop makes
no VM exits. A loop that also counts its turns is a counter loop. A deterministic machine cannot
interrupt such a loop at a fixed point by itself, so hydo watches for it. It proves that the loop
repeats forever. Then it delivers the next timer interrupt at a point chosen
from the loop's own state, so the result does not depend on when hydo noticed. The second
example spins in every request (`/bin/spin_load`, and a loop that also counts, `/bin/spin_count`,
in every tenth one):

```sh
cp -R ~/.hydo/examples/ledger-spin ~/hydo-spin && cd ~/hydo-spin
hydo build hydo.yaml
hydo run "disk=none | run"
hydo run "disk=none | run P=front@10+2"
```

The first ends `OK ... acked=30 each stored once`. Before its `RESULT` line, `hydo run` prints
`hydo: the run ended as SPIN; ran it again in the engine's rewind mode (...)`: the first run
ended at a counter loop (`SPIN`), so hydo ran the schedule again in rewind mode, and the result
is from that second run. Rewind mode is slower: it keeps checkpoints and replays to the loop, so that the loop's wait ends at a point hydo
can compute. hydo switches to it on its own. The second pauses the example's web server, the service
`front`, for two requests (`P=front@10+2`: a pause before step 10 that lasts two steps). The
client's retry stores entry 10 twice, and the invariant catches it
(`entry 10 stored 2 times`). This example's server is deliberately not idempotent. Each command
gives the same fingerprint every time: `4f58ec66983a0b56` and `61a46e3c10cc32cb`. A busy-wait run takes several times as long as a run
without counter loops: about eight seconds instead of two on an idle M2 Pro. A failing run takes
longer again, because `hydo run` replays it once more for its diagnosis.

## 3. Explore

Go back to the Redis example first: the explorer explores the image of the folder it runs in.
Let hydo generate schedules, run them, run one failure of each finding and fault class again to
check that it reproduces, and shrink each failure to a minimal schedule. `--strategy swarm` turns
whole kinds of faults on and off per schedule, which finds this example's few failure kinds in 20
schedules:

```sh
cd ~/hydo-redis
hydo explore --seeds 1-20 --strategy swarm
hydo report
```

hydo runs one virtual machine per free performance core at once, as far as the memory allows; its
`pool:` line names the number. `--workers N` sets it, and a second `pool:` line then says how many
the Mac would run without it. In a terminal, `hydo explore` ends with how many runs failed and
in how many ways. It also says how many failing runs hydo replayed (one of each finding and fault
class), and whether each replay failed again the same way. Outside a
terminal (a log file, CI) it ends with one JSON summary line instead.

`hydo report` prints each problem it found:

- the problem in one line, how often it happened, and a label. `Worth a look` means that it may
  be a bug in your system. `Expected for this setting` means that it comes from a setting you
  chose, such as a relaxed sync. `Expected` means that it comes from a fault no system survives,
  such as a disk that throws away writes;
- what happens, and whether it is a bug;
- the `hydo run` command that shows it again. For a failed check, a service that did not start
  again, and a run that did not end, it is shrunk to the fewest faults that still cause it. A run in
  which the system itself detected damaged files or a damaged disk is not shrunk unless you ask
  (`--shrink-detected-damage`). Its command repeats the whole failing run, and the report says
  so;
- `If it is expected: hydo ci accept <key> --reason "<why>"`: this line is for `hydo ci run`, which
  runs hydo in your continuous integration (`hydo guide ci`). It changes nothing in `hydo report`. A
  key names the failing check, so two problems that fail the same check share one key. A problem
  whose runs failed in several ways has one key for each way.

`hydo report --html` writes the same problems as one web page, with each failure's timeline.
`hydo report --details` prints the technical report. It gives each failure's class (the cause),
the minimal schedules and their fingerprints, and a table of properties.

In this example every problem comes from a fault that the example asks for. `hydo report`
lists them in this order:

- Redis lost data it had confirmed after a power cut, with `appendfsync` set to a relaxed value
  (the class `unsafe-knob`: a knob such as `R=` set to a relaxed value). The report labels it
  `Expected for this setting`;
- Redis lost data it had confirmed, with a faulty disk that loses acknowledged writes
  (`lying-disk`). The report labels it `Expected under a failing disk`, as the next one;
- redis did not start again after disk errors (`io-errors`). Here Redis's log says why (`FATAL
  AOF MANIFEST FILE ERROR`): Redis refuses by design to start from an append-only file that the
  disk errors damaged (https://redis.io/docs/latest/operate/oss_and_stack/management/persistence/).

After the problems, the report says what held, how much was explored, and what to run next.

With the default settings and an honest disk Redis loses nothing (the `disk=cut | run C=12` run
of section 2). The exploration finds 10 failures (io-errors 2, lying-disk 6, unsafe-knob 2). It
also pauses Redis and steps its clock, and no run fails by them. The table of properties in `hydo report
--details` lists the invariants and hydo's own properties, named `fault.*` (below), each with
how many runs passed and failed it. A program can also report properties of its own from inside, with hydo's
assertion libraries for Rust, Go, Python and JavaScript (the SDKs, `hydo guide sdks`); this
example has none. Its invariant is marked `[the project's own check]`, as every invariant
and check of a `hydo.yaml` is. `fault.*` properties are hydo's own: one for each fault that the guest reports when it happens
(a pause, a clock step, a one-way network fault). `NOT EXERCISED` means that no run reached it.
For an image of the fingerprint epoch 10 or later the explorer draws pauses, clock jumps and one-way network
faults too. The line in which `hydo explore` names the faults it draws says so, and
`--no-new-faults` leaves them out.
`violations=` counts the properties that failed in at least one run. The last line
counts the runs (`runs=`). `setup-complete seen in` counts the runs whose program said through
an SDK that its setup was done: 0 here, because the example uses no SDK. A run that stopped with an error before the
invariants ran counts in neither the passed nor the failed column. So for this example's
invariant the two add up to fewer runs than `runs=`.

## 4. Reproduce a failure

Copy a minimal schedule from the report, the whole string, and run it with `hydo run`, as the
report's command does. This one is the report's `lying-disk` schedule:

```sh
hydo run "disk=lying:3 dseed=eac0b527c5ac67d9 | run C=20"
```

`disk=lying:3` is a disk that drops some writes it acknowledged, at the rate 3 (larger drops
more), with the seed `dseed=`. It ends with the same verdict and the same fingerprint
(`45dd028451afeb17`) every time.
The run's folder under `hydo-out/runs/` keeps the console, `one.log`, so you can read what the
software printed, and the engine's log, `engine.log`. To run every failure of
the exploration again and compare each fingerprint with the recorded one:

```sh
hydo repro hydo-out/explore
```

It ends `hydo: 15 of 15 reproduced with the recorded fingerprint` (the 10 failures and the 5
minimal schedules). The problems of the disk errors and of the faulty disk each cover two kinds
of failure, each with a minimal schedule of its own; `hydo report --details` lists all five.

## 5. Onboard your own project

hydo learns your project from one file, `hydo.yaml`: which programs to start, how to tell they
are ready, the workload, the invariants that must always hold, and which faults are allowed.
`~/.hydo/hydo/onboard/MANIFEST.md` describes every field, and `~/.hydo/examples/redis/hydo.yaml` is
a complete example.

The release includes the onboarding skill for AI coding tools of any vendor, as an Agent Skills
folder: a folder of instructions in the open format of https://agentskills.io. The skill reads
your repository and writes the project's `hydo/` folder. Start it with one command:

```sh
cd your-project
hydo onboard
```

`hydo onboard` imports a Docker Compose file if there is one, else runs `hydo init`. It installs
the skill for the AI coding tools it finds and prints the next steps in order, for example
`Next: open Claude Code here and run /hydo:onboard`. For a tool without skills, tell it to run
`hydo guide skill` and follow it.

`hydo init` writes `hydo/hydo.yaml`, `hydo/workload/parallel_driver_todo`,
`hydo/checks/final_todo` and `hydo/regressions/README.md`. It adds three entries to `.gitignore`
and a hydo section to `AGENTS.md`, which it creates when it is missing. The folder uses the test
composer: each client operation is one command in `hydo/workload/`, and each check is one
program in `hydo/checks/` (`hydo guide composer`). The Redis example is older: its `hydo.yaml`
holds a numbered-steps workload, one shell loop whose iterations are the steps, and its
invariants (`hydo guide numbered-steps`).
`hydo guide workflow` says what goes into each file of the folder, if you write it yourself.

`hydo skill install --agent claude|codex|cursor|copilot|gemini|all` also copies the skill into the
directory that tool reads skills from (`.claude/skills/` for Claude Code, `.agents/skills/` for
the others), so the tool finds it by itself. Then, in the AI tool, review the checks that the
skill proposes: that is the one step that needs your judgement.

**Your programs must be arm64 Linux binaries**, because the guest is arm64 Linux. Two ways to
get them:
- a static build (`GOOS=linux GOARCH=arm64 CGO_ENABLED=0 go build`, Rust with
  `--target aarch64-unknown-linux-musl`, or C with a musl cross compiler);
- the files of an arm64 Linux package, for example exported from a Docker image
  (`docker create --platform linux/arm64 IMAGE` then `docker cp`), with the shared libraries
  the program loads.

List each file under `root.files:` with a path relative to `hydo.yaml`. `root.nix:` (programs
from a Nix store, the folder where the Nix package manager keeps its packages) is not supported
by the Mac build yet.

`hydo build hydo/hydo.yaml --check` checks the folder's format without building. It warns while
the two placeholder files of `hydo init` are still there; with them, every run fails, and `hydo
explore` would report those failures as problems. When it warns about no placeholder any more,
run the same three commands as in sections 2 and 3: `hydo build hydo/hydo.yaml` (or `hydo build
hydo.yaml` for a single file), `hydo run "disk=none | run"`, `hydo explore`. The image of a
`hydo/` folder goes to `.hydo/` instead of `hydo-out/`; the runs and explorations still go to
`hydo-out/`.

The release carries every guest file the arm64 build stages, so these work from it as well. The
repository's example `hydo/onboard/examples-mac/redis-bridge` (https://github.com/kakoc/hydo)
uses `network: bridge`, `addr:` and `proxies:`:
- `network: bridge`, `addr:` and `faults: [freeze]`. With them each service runs in its own
  network namespace, which is its own network stack and address. Faults then hit the links
  between services, and a freeze stops a service at the n-th packet it sends or receives. Each
  service also has its own host name. Such an image is built for the guest kernel for containers
  (`Image-explore-containers-io`). The build says so and records it in the image, and `hydo run`
  and `hydo explore` boot that kernel by themselves;
- `fakes:` and `proxies:`: fake outside services, and protocol faults (wrong, late, or missing
  answers of those services);
- the ready-made store readers for invariants and checks: `hydo-read` reads a database's
  contents as JSON Lines, and `hydo-check` compares two readings (MANIFEST.md, section
  "Reading the stores").

## What the Mac version does not do yet

- A busy-wait loop is resolved only if it repeats exactly (the same registers and memory each
  time, or only counters that never feed back). Any other loop that never makes a system call
  ends its run with an `ERROR` verdict that names the spin, instead of a wrong result. hydo
  does not run such a schedule again.
- One virtual CPU, and guest RAM up to 8 GiB (`guest.ram_mib`).

## Licenses and source code

hydo is licensed under the Apache License 2.0 (`LICENSE`). The release also contains this
third-party software:

- the arm64 guest kernels (eight builds in `hv/hvm/explore/out/`), busybox, and mke2fs;
- the tc, ip, and iptables tools with their libraries;
- the Redis example's binaries;
- the GNU C library and the GCC runtime linked into `guest/hydo_fc`;
- the Rust standard library, and the Rust crates compiled into hydo's programs.

`THIRD-PARTY.md` lists each one with its version, its license, the files it is in, and where its
source is. `licenses/` holds the full text of every license.

The archive `hydo-mac-0.16.0-sources.tar.gz` accompanies this release; it is published next to
the tarball, with the same `SHA256SUMS`. It contains the corresponding source:

- the exact upstream source archives of every third-party component, including every GPL- and
  LGPL-licensed one, among them the Arm GNU Toolchain's source snapshot for the C library in
  `guest/hydo_fc`;
- hydo's kernel patches and configurations;
- the build recipes.
