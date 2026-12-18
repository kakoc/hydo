# Explorer report

| | |
|---|---|
| schedules | 40 |
| strategy | sweep:frontkill |
| image | scripted-disk.img |
| workers | N |
| sweep_wall_s | N |
| runs_per_hour | N |
| mean_run_s | 5.2 |
| worker_boot_s | 2.5 |
| total_wall_s | N |
| failures | 20 |
| reproduced | 2 |
| replayed | 2 |
| error_kinds_new | 1 |
| runs_with_new_error_kinds | 40 |

## Failures by class and signature

| class | signature | runs | seeds | reproduced |
|---|---|---|---|---|
| process | `VIOLATION front lost an order` | 12 | 21 23 25 26 27 28 29 31 | 1/1 run again |
| process+timing | `VIOLATION front lost an order` | 8 | 22 24 30 33 34 35 36 39 | 1/1 run again |

18 of these failures were not run again, because an earlier failure of the same finding and class was run again and repeated (seed 23 as 21, 24 as 22, 25 as 21, 26 as 21, 27 as 21, 28 as 21, 29 as 21, 30 as 22, 31 as 21, 32 as 21, 33 as 22, 34 as 22, 35 as 22, 36 as 22, 37 as 21, 38 as 21, 39 as 22, 40 as 21); `hydo explore --repro-each` runs every failure again.

## Minimal reproducers

### process: `VIOLATION front lost an order`

- from seed 21, 25 shrink runs
- minimal schedule: `disk=none dseed=0 | run Q=2 X=front@0~0`
- needs a tick-timing change: no
- verdict: `HYDO-ORACLE: VIOLATION front lost an order order=0`
- fingerprint, two runs: `cad881312f4e46e3` / `cad881312f4e46e3` (identical)
- by hand: `hydo run --image <dir>/scripted-disk.img "disk=none dseed=0 | run Q=2 X=front@0~0"`
- a run directory for `hydo inspect`: `hydo run --backend hvx --image <dir>/scripted-disk.img "disk=none dseed=0 | run Q=2 X=front@0~0" --out <out>/runs/seed-21`

## Property table over every schedule (hydo guide sdks)

```
type                   id                                    ok    fail  verdict                  first failure / description
eventually             orders.drained                        40       0  PASS                       [slowest in time: 3.45 s]  [the project's own check]
sometimes              retry.taken                            0      40  NOT EXERCISED            -  [the project's own check]
liveness: 1 eventually properties, 0 missed a deadline
runs=40 (setup-complete seen in 0); properties=2; violations=0
```

## Liveness (eventually properties, hydo guide sdks)

| property | held in time | missed deadline | slowest in time | deadline | slowest held late | first miss |
|---|---|---|---|---|---|---|
| `orders.drained` | 40 | 0 | 3.45 s (seed-21) | - | - | - |

## Error logs (errors: in the manifest)

Known list: none; unknown kinds: report. 1 new kind, 0 only known.

### New kinds

| signature | service | runs | first seed | at (first run) | example |
|---|---|---|---|---|---|
| `4c53c64297e2` | app | 40 | 1 | setup | `config reloaded` |

#### `4c53c64297e2` (app): `config reloaded`

- example: `config reloaded`
- first schedule (seed 1): `disk=none dseed=0 tj=e875c522f1ae54c9 tjpm=100 tjmax=500000 | run X=front@0~20`
- written before the workload (boot, provisioning), so it is in every schedule: not shrunk; triage it first
- expected? `hydo errors accept 4c53c64297e2 --reason "..."` (or `--during <fault>` to accept it only while a fault is on)

