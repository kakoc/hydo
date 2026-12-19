#!/bin/sh
# run-device.sh RUNDIR DEVICE (Milestone 494, tentative number): check that the `hydo run` whose
# output folder is RUNDIR ran its engine on DEVICE (/dev/hvx, or a side module's /dev/hvxNAME).
# It reads `engine.device` and `engine.module_srcversion` of RUNDIR/result.json, which `hydo run`
# takes from the engine's own line since Milestone 494. It prints
#   device /dev/hvxsb srcversion 38C8E5602054A73BF3D8EFC
# and exits 0 when the device is DEVICE; else it prints what the run named and exits 1.
#
# Why: `sudo` resets the environment. Before Milestone 494 a `hydo run` started as a user with
# HVX_DEV set ran its engine through `hvx-run sudo env`, which dropped the variable, and the
# engine opened the main module. Every script that proves a side module checks its runs here.
dir=${1:?usage: run-device.sh RUNDIR DEVICE}; want=${2:?usage: run-device.sh RUNDIR DEVICE}
got=$(python3 -c '
import json, sys
try:
    e = json.load(open(sys.argv[1])).get("engine") or {}
except Exception as x:
    print("unreadable", "-", x); sys.exit()
print(e.get("device") or "none", e.get("module_srcversion") or "-")
' "$dir/result.json")
dev=${got%% *}; sv=${got#* }
if [ "$dev" = "$want" ]; then
  echo "device $dev srcversion $sv"
  exit 0
fi
echo "run-device: $dir ran on $dev (srcversion $sv), not on $want" >&2
exit 1
