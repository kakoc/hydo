#!/bin/sh
# patch-scylla.sh: write images/scylla-cpucheck-off, the scylla program of
# images/scylladb-scylla-2026.4.0-amd64.docker.tar without its start-up check of the CPU.
#
# scylla 2026.4.0 stops at once ("Scylla requires a processor with SSE 4.2 and PCLMUL support",
# main.cc:492-497, cpu_sanity) when CPUID does not list PCLMULQDQ. hvx's guest CPU (guest.cpu: v3)
# lists SSE 4.2 and AVX2 but not PCLMULQDQ, although the host's processor runs the instruction
# (RESULTS.md, "What hydo lacked"). The script replaces the one conditional jump of that check
# (jne at 0x321a7de, file offset 0x30197de, bytes 0f 85) with six NOPs, after it checked the
# program's sha256. hydo.yaml mounts the result over /opt/scylladb/libexec/scylla. Needs tar,
# python3 and sha256sum.
set -eu
cd "$(dirname "$0")"
OUT=images/scylla-cpucheck-off
[ -f "$OUT" ] && exit 0
T=images/scylladb-scylla-2026.4.0-amd64.docker.tar
L=ff353fa3b861f4dcf8fbabf2d94fa94baca313b57233a965922d67d80cac982c.tar
D=$(mktemp -d "${TMPDIR:-/tmp}/patch-scylla.XXXXXX")
trap 'rm -rf "$D"' EXIT
tar -xOf "$T" "$L" | tar -xz -C "$D" opt/scylladb/libexec/scylla
echo "502ee237e1838dde0947a2a0688833a0d55eb3b8cccb6724a39b53bb32f71ad2  $D/opt/scylladb/libexec/scylla" | sha256sum -c -
python3 - "$D/opt/scylladb/libexec/scylla" "$OUT.new" <<'PY'
import sys
b = bytearray(open(sys.argv[1], "rb").read())
off = 0x30197de
assert b[off:off + 2] == b"\x0f\x85", b[off:off + 6].hex()
b[off:off + 6] = b"\x90" * 6
open(sys.argv[2], "wb").write(b)
PY
chmod 0755 "$OUT.new"
mv "$OUT.new" "$OUT"
sha256sum "$OUT"
