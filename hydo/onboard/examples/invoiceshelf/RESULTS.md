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

The fingerprints depend on the webapp image that Docker builds. The report draft is not posted.
