# Explorer report

| | |
|---|---|
| schedules | 228 |
| strategy | sweep:protocol |
| image | scripted-disk.img |
| workers | N |
| sweep_wall_s | N |
| runs_per_hour | N |
| mean_run_s | 5.2 |
| worker_boot_s | 2.5 |
| total_wall_s | N |
| failures | 36 |
| reproduced | 1 |
| replayed | 1 |
| error_kinds_new | 1 |
| runs_with_new_error_kinds | 228 |

## Failures by class and signature

| class | signature | runs | seeds | reproduced |
|---|---|---|---|---|
| protocol | `VIOLATION charged twice` | 36 | 37 38 39 40 41 42 43 44 | 1/1 run again |

35 of these failures were not run again, because an earlier failure of the same finding and class was run again and repeated (seed 38 as 37, 39 as 37, 40 as 37, 41 as 37, 42 as 37, 43 as 37, 44 as 37, 45 as 37, 46 as 37, 47 as 37, 48 as 37, 145 as 37, 146 as 37, 147 as 37, 148 as 37, 149 as 37, 150 as 37, 151 as 37, 152 as 37, 153 as 37, 154 as 37, 155 as 37, 156 as 37, 205 as 37, 206 as 37, 207 as 37, 208 as 37, 209 as 37, 210 as 37, 211 as 37, 212 as 37, 213 as 37, 214 as 37, 215 as 37, 216 as 37); `hydo explore --repro-each` runs every failure again.

## Minimal reproducers

### protocol: `VIOLATION charged twice`

- from seed 37, 1 shrink runs
- minimal schedule: `disk=none dseed=0 | run H=payments.charge@0-1:drop`
- needs a tick-timing change: no
- verdict: `HYDO-ORACLE: VIOLATION charged twice order=0`
- fingerprint, two runs: `41947dc896f68534` / `41947dc896f68534` (identical)
- by hand: `hydo run --image <dir>/scripted-disk.img "disk=none dseed=0 | run H=payments.charge@0-1:drop"`
- a run directory for `hydo inspect`: `hydo run --backend hvx --image <dir>/scripted-disk.img "disk=none dseed=0 | run H=payments.charge@0-1:drop" --out <out>/runs/seed-37`

## Property table over every schedule (hydo guide sdks)

```
type                   id                                    ok    fail  verdict                  first failure / description
eventually             orders.drained                       228       0  PASS                       [slowest in time: 3.49 s]  [the project's own check]
sometimes              retry.taken                            0     228  NOT EXERCISED            -  [the project's own check]
liveness: 1 eventually properties, 0 missed a deadline
runs=228 (setup-complete seen in 0); properties=2; violations=0
```

## Liveness (eventually properties, hydo guide sdks)

| property | held in time | missed deadline | slowest in time | deadline | slowest held late | first miss |
|---|---|---|---|---|---|---|
| `orders.drained` | 228 | 0 | 3.49 s (seed-177) | - | - | - |

## Error logs (errors: in the manifest)

Known list: none; unknown kinds: report. 1 new kind, 0 only known.

### New kinds

| signature | service | runs | first seed | at (first run) | example |
|---|---|---|---|---|---|
| `4c53c64297e2` | app | 228 | 1 | setup | `config reloaded` |

#### `4c53c64297e2` (app): `config reloaded`

- example: `config reloaded`
- first schedule (seed 1): `disk=none dseed=0 | run H=payments.charge@0-1:status=500`
- written before the workload (boot, provisioning), so it is in every schedule: not shrunk; triage it first
- expected? `hydo errors accept 4c53c64297e2 --reason "..."` (or `--during <fault>` to accept it only while a fault is on)

