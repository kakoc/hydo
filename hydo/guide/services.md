# Services and guest settings

One `services:` entry for every long-running process. `hydo guide schema` lists every key; the
rules that matter most:

- `name`: lowercase. Fault tokens use it (`K=db@5+2` kills `db` before step 5).
- `cmd`: runs in the foreground (no daemonizing, no `&`). Its data goes under `/data` (the
  persistent data disk and the fault target; list the directories in `data.dirs`), scratch files
  under `/tmp`. The root filesystem is read-only.
- `setup`: one-time initialization, written to be idempotent, because it runs before every start
  (also after a kill and in the recovery boot after a power cut).
- `ready`: a cheap command that exits 0 when the service answers. Examples are a ping from the
  service's own client, `SELECT 1`, an HTTP health URL, or `grep -qa "<started line>" $HYDO_LOG`.
  For a service that speaks no HTTP, write `ready: tcp:<port>`. The service is ready when a
  connection to that port succeeds. The address is the service's `addr:`, or 127.0.0.1 without
  one. `tcp:<host>:<port>` names another address. hydo runs it as
  `nc -z -w 2 <address> <port>` with the guest's busybox.
- `port`: the port that clients use (network faults act on it). For several services that call
  each other, prefer `network: bridge` with an `addr:` (10.89.0.x) per service. Each service then
  gets its own network namespace and private localhost. Faults on the link between two services
  act on their real traffic (`hydo guide manifest`, section `Service networks`). On a Mac this
  needs a release with the second guest kernel (`hydo guide capabilities`). Without it, `addr:` is a
  loopback address (127.x.y.z) that a link fault sees only if the program's outgoing connections
  leave from it. A program that binds to its own address needs the numeric `addr:` in its
  command line (`--bind 10.89.0.11:7000`), because many programs accept no name there. Names
  work for reaching peers: each service's name resolves through the guest's `/etc/hosts`.
- `depends_on`; `recovery: false` for a stateless tier that the final checks do not need after a
  power cut.
- `start_after: started` for the members of a cluster whose `ready` needs its peers (a quorum, a
  replica count, SQL that needs two storage nodes). hydo starts the services in order and by
  default starts the next one only when the one before it is ready, so such a check never
  passes: `ERROR service start (<first member>)` after `ready_timeout`. With the key on every
  member after the first, the members start together and are checked afterwards, all before the
  workload (`hydo guide manifest`, section `Starting services together`). Alternatively, keep
  `ready` local (the member's own port or health page) and wait for the cluster in a `first_`
  command. `hydo compose` writes the key where Compose's `depends_on` means it: its short form,
  and `condition: service_started`. It prints how each service starts, and why. Docker starts
  every service at once, and hydo starts them one at a time. So a service without `depends_on`
  starts after the services that its environment, command, or entrypoint names as a host
  (`mongodb://mongodb:27017`, `DB_HOST: db`).
- `ready_while_output: <seconds>` for a service whose first start runs migrations. Every run
  starts from the image, so every run is a first start. Past `ready_timeout`, the check goes on
  a minute at a time while the service's output grows, up to that many seconds more. `hydo
  compose` writes 600 for each service with `depends_on`. Twenty's server needed 287 s of its
  160.
- A database whose first start is heavy: every run starts from the image, so every run
  initializes the database again. MySQL's entrypoint runs `mysqld --initialize` and then a
  temporary server for the SQL files of `/docker-entrypoint-initdb.d`. PostgreSQL's entrypoint
  runs `initdb`. Each run's guest spends that time again. MySQL 8.4 with a small init SQL file
  was ready after 8 s of guest time on the Mac engine, and after 0.7 s with a seeded folder. The
  seeded run made a tenth of the VM exits before the workload, and took 51 s instead of 63 s of
  host time. Build a derived image whose
  data folder is initialized already. Put the folder under a path that is none of the base
  image's volumes. Docker drops what a build or a commit writes into a volume's folder.
  `docker image inspect -f '{{.Config.Volumes}}' mysql:8.4` lists them. For MySQL, run
  `docker run -d --name seed -e MYSQL_ROOT_PASSWORD=example -v "$PWD/init:/docker-entrypoint-initdb.d:ro" mysql:8.4 --datadir=/var/lib/mysql-seed`,
  wait until its log says `ready for connections` twice, then run `docker stop -t 60 seed` and
  `docker commit seed my/mysql-seeded:8.4`. The new image keeps `--datadir` as its command. For
  PostgreSQL, set `PGDATA` to such a path. Then save the image (`docker save`, or `hydo compose
  --from-docker`), and mount the folder on the data disk with `copy_up`:
  `{src: /data/vol/db, dst: /var/lib/mysql-seed, copy_up: true}`. `copy_up` fills the empty
  folder from the image at its first mount. In an image built at the fingerprint epoch 8 or
  later it fills it only once for the data disk, so a kill or a power cut keeps the data. The entrypoint
  finds a database there and skips the initialization. The seeded folder is part of the root,
  196 MiB for MySQL 8.4 with a small schema, so on the Mac it takes guest RAM too. Keep a mount
  on the image's own volume folder, such as `/var/lib/mysql`: `hydo build --check` warns about
  a volume folder without one.
- `restart:` (Compose's words) is in force from the service's start. A service that crashes
  while it starts is started again within its `ready_timeout`, as under Docker. For example, it
  crashed because a service it depends on was not ready yet.
- `logs`: the service's own log files besides its output. Give absolute paths, or shell patterns
  (`/data/db/yb-data/tserver/logs/*.INFO`). Databases often write their real log there, not to
  their output. The diagnosis of a failed run and `hydo inspect logs` show their last lines too.
- `restart`: what happens when the process ends by itself during the test, in Docker Compose's
  words (`no`, the default: it stays down until the heal; `always`; `unless-stopped`;
  `on-failure[:max]`). Give a service the policy it has in production (the Compose import copies
  `restart:`). The reference is `hydo guide manifest`, section `Restart policies`.
- `restart_may_fail: true` only for a service whose restart after the faults can fail for a
  reason outside the test. The run then goes on without `workload.retry`, and with `cf=` in the
  schedule a power cut's recovery boot still gives the verdict. Without a cut the verdict is
  ERROR, naming the service. The
  reference is `hydo guide manifest`, section `A restart after the faults that may fail`.
- `job: true` for a one-shot job, such as a database migration, whose command the services that
  wait for it run in their `setup:`. Its own service only idles, so the explorer never draws a
  fault on it. `hydo compose` writes the key for Compose's `condition:
  service_completed_successfully` (`hydo guide manifest`, section `One-shot jobs`). It also writes
  it for a one-shot container that no service waits for, such as `mongodb-init-container`. Such a
  container has no port, no healthcheck, a restart policy that lets it end, and `init`, `setup`,
  `migrate`, `seed`, or `fix` in its name. Such a job runs once for the data disk, also across a
  power cut.
- `provision`: schemas, topics, users: what must exist before the window under test. Seed data
  that belongs to the test is a `first_<name>` command instead.
- Images: `image:` plus `mounts:` (bind, volume, tmpfs) and `user:`; tools inside an image run as
  `hydo-oci <service> <command>`. The program is `/bin/hydo-oci`. In an image built by hydo
  0.6.0 or later (the fingerprint epoch 6), the commands that hydo starts have a `PATH`. A
  client program that such a command starts then finds it by name. An image built before gives them no `PATH`
  unless `hydo.yaml` says `guest.path: true`; there, call it by its path. Go's
  `exec.Command("hydo-oci", ...)` did not find it in the Prometheus example. An image root is read-only. A program that writes into its own
  files needs `writable: true`, for example for a cache in its home directory, or files generated
  into its install directory. The error is often `ENOENT` or `Read-only file system`. The
  writable layer is kept on the data disk: it survives a kill, and a power cut as far as it was
  flushed (`hydo guide manifest`, section `A writable root for image services`). Prefer it to a list of tmpfs mounts found by
  trial.
- What an image service does not get from the rest of `hydo.yaml`. `hydo build --check` warns
  about each of these:
  - The top-level `env:` reaches the commands and the services of the guest's own root, not an
    image service. Give the service its own `env:`, as Compose's `environment:`.
  - An image service has no `/dev/shm` of its own. Add
    `- {tmpfs: true, dst: /dev/shm, size: 64m}` to its `mounts:` (Docker's default; `hydo
    compose` adds it). Celery's pool stopped with `PermissionError` at its first lock without
    it.
  - A folder that the image declares as a volume, or that its build makes writable for every
    user, needs a mount. Immich's database image writes `/etc/postgresql` at every start.
  - A PostgreSQL storage smaller than `max_wal_size` (1 GiB by default) fills up. Immich's
    database stopped with `PANIC: could not write to file "pg_wal/xlogtemp..."` on 384 MiB.
- An image whose supervisor must be process 1, for example s6-overlay's `/init` (Karakeep and
  every image of `linuxserver.io`), needs `pid_namespace: true`. The service then starts as Docker
  starts a container, as process 1 of a PID namespace of its own, with its own `/proc`. Without
  the key `/init` stops with `s6-overlay-suexec: fatal: can only run as pid 1`. `hydo compose`
  sets the key for such an image, and `hydo build --check` warns when it is missing. The image
  then boots the Mac and KVM kernels for containers. The Paperless-ngx example was written
  before the key: it runs the programs of the image's s6 scripts as services of their own.
- A start script that starts its daemons with `service <name> start` or `systemctl start`
  (QloApps' image) needs `pid_namespace: true` as well. Without it systemctl prints `Running in
  chroot, ignoring command 'start'` and starts nothing. `hydo compose` sets the key when the
  Compose file's command does so, `hydo build --check` names an entrypoint script that does so,
  and the diagnosis of the run quotes the line and names the key.
- `K=<service>@<step>+<n>:term` stops a service as `docker stop` does. Its main process alone
  gets SIGTERM, and SIGKILL after 10 s of guest time. When the main process ends, its other
  processes are killed, as in a container.

Guest settings:

- `guest.ram_mib` (default 1024, at most 8192) must hold every service. To size it, run once
  with a large value, for example 4096, and add `--memory`:
  `hydo run "disk=none dseed=1 | run" --memory`. It prints each service's peak memory at the
  end of the run, for example `hydo: memory: redis peak 12 MiB, now 12 MiB (1 process)`. Give
  the guest the sum of the peaks, plus room for the workload, the page cache, and the kernel.
  `--memory` replays the run once more to read the peaks, so the run's fingerprint does not
  change. A process that a fault killed took its peak with it, so read the peaks of a run
  without faults. Since hydo 0.14 `--memory` also suggests a `guest.ram_mib`. The suggestion
  counts what the guest used at the run's end, the root in RAM included, the peaks, the kernel's
  part, and room for the page cache. On the Mac it counts the root's unpacking at boot too.
  Prefer it to a large guess. A smaller guest lets `hydo explore` run more workers: on the Mac a
  worker counts twice its guest's RAM. Since hydo 0.14 each run reads the guest's memory at its
  end without a replay. When the guest used far less than `guest.ram_mib`, `hydo run` and the
  end of `hydo explore` print the suggestion, and on the Mac how many workers it allows. A new
  `guest.ram_mib` changes every fingerprint of the image, so choose it before you save
  regressions or record values.
- On the Mac the image services' roots live in the guest's RAM too. The kernel unpacks the
  compressed root into a file system of half the RAM it has left. So a root of 467 MiB with an
  archive of 142 MiB needs 1,280 MiB. `hydo build --check` warns with the estimate in MiB when
  the root does not fit, and says which `guest.ram_mib` does. `hydo onboard --auto` then raises
  `guest.ram_mib` in the folder it imported by itself, to the larger of that value and the
  import's guess with the root on top. Services of one image share one root with `root.share_images: true`, which `hydo
  compose` writes for them. `hydo build --check` also names known large parts of an image that
  a server does not run, with their size and the `drop:` entry that leaves them out. MySQL
  Shell is 491 MiB of the 787 MiB tree of `mysql:8.4`:
  `drop: [/usr/lib/mysqlsh, /usr/bin/mysqlsh]`. Each service keeps its own `/tmp`. On hvx the whole disk takes at most 4,096 MiB:
  the 1 MiB partition table, the root, the data disk, and the services' own file systems. A
  module with sparse disks takes 32,768 MiB, and the build reads its limit from the module.
  The KVM engine (`HYDO_BACKEND=kvm`) and the Mac engine also take 32,768 MiB: they read the
  disk file through a copy-on-write table and do not map it into the guest's memory.
  `hydo build --check` refuses a larger x86_64 disk before anything is unpacked and names each
  part. The root is `root.size_mib`, or else 1.3 times its content, in steps of 64 MiB: the
  image trees and about 80 to 100 MiB of hydo's own files.
- `guest.cpu: v3` when a binary needs AVX or AVX2 (x86_64 only).
- `guest.cpu_cache` is on by default (x86_64). Keep it on with `guest.cpu: v3` when an image is
  built on Red Hat Enterprise Linux 8 or a rebuild of it (AlmaLinux 8, Rocky Linux 8, UBI 8).
  Without it, that glibc's AVX `memcpy` crashes, because CPUID describes no caches.
- `guest.clock_after_cut: 60` when a check compares times written before and after a power cut.
- `guest.outcomes_after_cut: true` when a check reads `$HYDO_OUTCOMES` and the image is built
  before the fingerprint epoch 6 (hydo 0.5 and older). Without it, that file is empty in the
  recovery boot after a power cut. From epoch 6 it is the default.

Other top-level keys:

- `knobs:`: settings that trade durability for speed. Each has the safe value as `default`, a
  `set` command that changes it at run time, and one capital letter as `token`
  (`hydo guide faults`).
- `faults:`: the fault kinds that make sense for the project (`hydo guide faults`).
- `errors:`: error logs as findings (`hydo guide error-logs`).
- `buggify: true`: the fault points of an SDK, called BUGGIFY (`hydo guide sdks`).
- `fakes:` and `proxies:` (`hydo guide outside-services`).
- `checks:`: history checks (`hydo guide checks`).
- `params:`: build variants (`hydo build --set k=v`).

A project without a long-running service (a library, an embedded database, a command-line tool)
is fine: leave
`services:` empty and let the commands run the program.
