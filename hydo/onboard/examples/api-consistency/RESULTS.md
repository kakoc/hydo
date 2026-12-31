# A notes API with a cache: the API consistency check

This example is the planted proof of Milestone 571 (tentative number), the check `type:
api-consistency` (`docs/design/api-consistency.md`, `hydo guide checks`). The program `notes`
(`src/`, Go, standard library only) is two services. `db` is a key-value store that syncs every
write before it answers. `api` is a notes API over it, with a cache of the notes that it read, an
`ETag` on each answer, and `If-Match` on updates. hydo-drive's consistency workload
(`hydo/workload/helper_drive.conf`) runs three clients at once.

## The variants

The param `bug` chooses the variant:

- `bug: stale`: while the store starts again, the API answers its last copy of a note and puts it
  back into its cache, where it stays.
- `bug: lostupdate`: an update with `If-Match` reads the note's version, compares it, and then
  writes without a condition.
- `bug: ""`: the fix. A write drops the cache's copy of its note, and a note that a write without
  an answer touched is never cached again.

```sh
sh hydo/onboard/examples/api-consistency/build.sh    # build/notes
hydo build hydo/onboard/examples/api-consistency/hydo/hydo.yaml --set bin=<repository>/build --set bug=stale
hydo explore --seeds 1-20
```

## The explorations

Every exploration ran on hvx on the bare-metal machine with one worker, with hydo-drive built from
the branch (`HYDO_DRIVE_BIN`). Every minimal schedule ran twice with one fingerprint.

| variant | seeds | failed | minimal schedule |
|---|---|---|---|
| `stale` | 1 to 20 | 2 | `K=db@3+1` (`ba7813d91c202191`) and `N=db@1-3:loss,49%` (`f67213618817d47c`): `fresh-reads` |
| `lostupdate` | 1 to 20 | 16 | no fault (`dbf585d9379aaf5f`): `no-lost-updates` |
| the fix | 1 to 300, `--new-faults` | 0 | |

The first fix was wrong, and the check found it. It dropped the cache's copy only after a write
with an answer, so a write whose answer was lost under a pause of the store left an old copy.
Then it dropped the copy after every write, and a delete without an answer still took effect after
the API had filled its cache again (`N=db@0-2:loss,51%,delay,121ms`, `list-agrees`).

## At the fingerprint epoch 12

Milestone 578 (tentative number) ran the minimal schedules again on hvx with the re-pinned
hydo-drive (`f72e324a…`) and the programs of the epoch 12's pass over the published 0.16.0 Linux
release, each twice with one fingerprint:

| variant | minimal schedule | verdict | fingerprint |
|---|---|---|---|
| `stale` | `K=db@3+1` | VIOLATION `fresh-reads` | `269b56e07f541d69` |
| `stale` | `N=db@1-3:loss,49%` | OK | `165a0503583f5a1f` |
| `lostupdate` | no fault | VIOLATION `no-lost-updates` | `cc96cf91c1ef8d5f` |

The network loss no longer meets the stale read at the epoch 12: the guest's timing moved. The
seeds 1 to 20 of `bug: stale` (the strategy `random`, whose every fourth seed now looks for races)
failed once, shrunk to a pause of the store, `P=db@5+1`, which fails `fresh-reads` twice with
`d6bf6a97544a3567`.

## Summary

The API consistency check (Milestone 571, tentative number) on a planted notes API with a cache:
`bug: stale` failed `fresh-reads` in 2 of 20 schedules, shrunk to `K=db@3+1`. `bug: lostupdate`
failed `no-lost-updates` in 16 of 20, shrunk to no fault. The fix passed 300 schedules.
