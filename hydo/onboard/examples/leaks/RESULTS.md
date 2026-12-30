# The leaks example: results of the leak finder (Milestone 568, tentative number)

The example of the leak finder (`hydo guide leaks`, `docs/design/leak-finder.md`). `leaky front`
answers HTTP and keeps one connection to `leaky store`. The build parameter `leak` plants one leak
in the front:

- `none`: no leak;
- `fd`: one open file per request;
- `buffer`: 128 KiB per request;
- `reconnect`: after the front opened its connection to the store again, one more connection per
  request, never closed.

All runs ran on the bare-metal machine with hvx, the 0.16.0 release's guest files, and the
programs of the branch `m568-leak-finder`. `build.sh` built `leaky` (sha256 `f2300bb7…`), and
`hydo build hydo.yaml --set leak=<leak> --out out-<leak>` built the four images.

## One schedule each

| image | schedule | `--leaks` | verdict | fingerprint |
|---|---|---|---|---|
| `none` | `disk=none \| run` | no | OK | `3ae18f5c2dc35eef` |
| `none` | `disk=none \| run` | yes, twice | OK, 81 readings, the same bytes twice | `3ae18f5c2dc35eef` |
| `fd` | `disk=none \| run` | no | OK | `1677c742c8a8ead8` |
| `fd` | `disk=none \| run` | yes | `VIOLATION [leak.front.open_files]`: 48 to 88 files over 40 commands, 1.00 per command | `1677c742c8a8ead8` |
| `fd` | `disk=none \| run` | `--leaks=5` | the same leak, 52 to 87 files over 35 commands | `1677c742c8a8ead8` |
| `buffer` | `disk=none \| run` | yes, twice | `VIOLATION [leak.front.anon_memory]`: 5,480 to 10,760 KiB, 132 KiB per command | `e7e68d80d4e1d3a3` |
| `reconnect` | `disk=none \| run` | yes | OK: no fault, no reconnect | `e583dff2e1709cdc` |
| `reconnect` | `disk=none \| run K=store@5+2` | yes, twice | `VIOLATION [leak.front.sockets]`: 53 to 133 sockets, 2.00 per command | `787a6050abee38e3` |
| `reconnect` | `disk=none \| run K=store@5+2` | no | OK | `787a6050abee38e3` |
| `none` | `disk=none \| run K=store@5+2` | yes and no | OK | `a40b5227e52b6e73` |

A run's fingerprint does not depend on `--leaks`. Only the verdict and the control transcript's
hash change, and only when a count leaks. A leaked connection holds two descriptors in the front,
the stream and its clone, so the sockets grow by 2 per command. The reconnect run also names the
store's threads and sockets, the other end of each leaked connection.

## Explorations

`hydo explore --leaks --workers 2` on each image:

| image | seeds | failures | minimal schedule |
|---|---|---|---|
| `none` | 1-20 | 0 | none; 2 runs reported a growth that was back down at the verdict (the front's threads and sockets while the store was paused) |
| `reconnect` | 1-20 | 3, all `leak.front.sockets` | `K=store@8+1 W=3e71cf9e,p1,q2,r200,n27,oanytime_get`: the kill of the store stays, the pause of the front goes |
| `fd` | 1-4 | 3, all `leak.front.open_files` | `W=3e71cf9e,p1,q2,r200,n27,x0-2.4-12.14-19.21-22.24-25.27.29-30.32,oanytime_get`: no fault |
| `buffer` | 1-4 | 2, all `leak.front.anon_memory` | `W=3e71cf9e,p1,q2,r200`: no fault, every command kept |

The seeds of `reconnect` that failed are 1 (`K=store@8+2`), 11 (`P=store@22~16:27580`: the
front's request timed out during the pause and it opened its connection again), and 13
(`K=store@20+4`). Every failure ran again with the same fingerprint. The shrink of the buffer
leak kept every command, because memory fails a run only over at least 64 readings.
