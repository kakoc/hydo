#!/bin/bash
# scylla-start.sh ARGS...: start scylla with ARGS; when it ends by a signal within 30 s of its
# start (before it served), say so in its log and start it again (up to three starts).
#
# scylla 2026.4.0 ended with a segmentation fault right after its start in two of the first
# three starts under hvx (a seastar promise resolved where no reactor runs: RESULTS.md,
# "Not judged: a segmentation fault at the start"). The second start ran. This wrapper keeps
# the runs going past that start; every other end of the program is the service's end. A
# SIGTERM or SIGINT goes on to scylla (a graceful stop, K=...:term).
pid=
trap '[ -n "$pid" ] && kill -TERM "$pid"; stopping=1' TERM INT
for try in 1 2 3; do
  t0=$(cut -d' ' -f1 /proc/uptime)
  /opt/scylladb/bin/scylla "$@" &
  pid=$!
  wait "$pid"
  rc=$?
  while kill -0 "$pid" 2>/dev/null; do wait "$pid"; rc=$?; done
  [ -n "${stopping:-}" ] && exit "$rc"
  t1=$(cut -d' ' -f1 /proc/uptime)
  early=$(awk -v a="$t0" -v b="$t1" 'BEGIN { print (b - a < 30) ? 1 : 0 }')
  if [ "$rc" -le 128 ] || [ "$early" != 1 ]; then
    exit "$rc"
  fi
  echo "scylla-start: scylla ended with status $rc $(awk -v a="$t0" -v b="$t1" 'BEGIN { printf "%.1f", b - a }') s after its start (try $try); starting it again" >&2
done
exit "$rc"
