# InvoiceShelf

InvoiceShelf 2.4.9 (`b17289bf`) with MariaDB 10, imported from
`docker/production/docker-compose.mysql.yml` by `hydo onboard --auto`. The folder `auto/hydo` is the
import's folder. Copy it to `hydo/` of an InvoiceShelf checkout of the tag `2.4.9`. Its client is
hydo-sql only: the webapp has no resource, because its write routes need a sign-in that the plan
lacks.

## The power-cut finding

Bug campaign S's first exploration (40 seeds of the process strategy, on KVM) failed 3
schedules. Each failure kills the webapp, which then restarts, and a power cut comes later. Each
schedule gave the same fingerprint twice.

- What breaks: after the power cut, the webapp never starts again. Every start exits with status
  255 at `php artisan config:clear` with `Target class [config] does not exist`.
- The files: `hydo inspect exec <run> --at end --service webapp` shows `bootstrap/cache/config.php`,
  `events.php` and `routes-v7.php` with 0 bytes.
- The cause: the image runs `php artisan optimize` at every start (serversideup's
  `AUTORUN_ENABLED=true`). `config:cache` writes `config.php` with `file_put_contents` and no
  fsync. At the next start `LoadConfiguration` requires the empty file and fails before `config`
  is bound, and `config:clear` needs that same boot.
- Contrasts: the power cut without the restart passes. The restart and the power cut pass with
  `AUTORUN_LARAVEL_CONFIG_CACHE: "false"` in the webapp's `env:`.

The published hydo 0.14.0 on a KVM runner (AMD), with the webapp image rebuilt
(`HYDO_ACCEPT_REBUILD=1`), each run twice:

| Schedule | Verdict | Fingerprint |
|---|---|---|
| `disk=cut dseed=0 \| run K=webapp@3+4 C=20` | VIOLATION service cannot recover (webapp) | `b39e5009e8dae2b5` |
| `disk=cut dseed=0 \| run C=20` | OK | `6d939220862cc98a` |
| `disk=cut dseed=0 \| run K=webapp@3+4 C=20`, config cache off | OK | `f7c66c96ba3926eb` |

**At the fingerprint epoch 11** (Milestone 553, tentative number). The image carries the re-pinned
hydo-drive (`d2172da5…`, with Milestone 545's read judgement and Milestone 550's session header)
and is of the epoch 11. The programs of the epoch 11's pass, over the published 0.15.1 Linux
release, rebuilt the webapp image and ran each schedule twice on a KVM runner with an AMD EPYC 9V45, with the same fingerprint both
times:

| Schedule | Verdict | Fingerprint |
|---|---|---|
| `disk=cut dseed=0 \| run K=webapp@3+4 C=20` | VIOLATION service cannot recover (committed data unrecoverable) (webapp) | `d294e5cd3982b693` |
| `disk=cut dseed=0 \| run C=20` | OK | `9ed8fcbee34002dd` |
| `disk=cut dseed=0 \| run K=webapp@3+4 C=20`, config cache off | OK | `744826823d2701de` |

The webapp still exits with status 255 in the recovery boot. The verdict now also says that the
committed data cannot be recovered.

**At the fingerprint epoch 12** (Milestone 578, tentative number). The image carries the re-pinned
hydo-drive (`f72e324a…`) and is of the epoch 12. The programs of the epoch 12's pass, over the
published 0.16.0 Linux release with the KVM kernels of the epoch 12, rebuilt the webapp image and
ran each schedule twice on a KVM runner with an AMD EPYC 7763, with the same fingerprint both
times:

| Schedule | Verdict | Fingerprint |
|---|---|---|
| `disk=cut dseed=0 \| run K=webapp@3+4 C=20` | OK | `76d410a5e35c38f8` |
| `disk=cut dseed=0 \| run C=20` | OK | `c3cb2a859a190058` |
| `disk=cut dseed=0 \| run K=webapp@3+4 C=20`, config cache off | OK | `c81c5f559da64e71` |

The restart and the power cut of the first schedule no longer break the webapp. With 0.16.0's
hydo-drive (`d2172da5…`) at the epoch 12 it passed too (`11dc84e907835404`, run 52878151883), so
the epoch moves it. From the epoch 12 the KVM guest reads its clock without an exit, and hydo
starts the webapp, which has `start_after: started`, 2 s after the database (`start_settle`). So
the webapp's restart and the cut meet at other moments. The finding stays. The process strategy's seeds 1 to 40 at the epoch 12 (run 52879022814, an AMD CPU) failed 2
schedules, each a kill of the webapp before the power cut, each `VIOLATION service cannot recover
(committed data unrecoverable) (webapp)` twice with one fingerprint:

- `disk=cut dseed=0 | run K=webapp@13+4 C=20 P=webapp@1+2 T=10:-30 W=a27c6885,p1,q2,r600`
  (`1676eacf22071f00`);
- `disk=cut dseed=0 | run K=webapp@3+4 C=20 O=database@17-20:resp:loss,55% W=680546dd,p2,q1,r300`
  (`f40723743ef0ce97`).

The fingerprints depend on the webapp image that Docker builds. The report draft is not posted.
