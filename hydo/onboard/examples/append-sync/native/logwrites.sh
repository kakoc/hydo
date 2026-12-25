#!/usr/bin/env bash
# The same appends on a real Linux kernel and a real ext4, without hydo (Milestone 554, tentative
# number). Needs root, the dm-log-writes module, and Docker for the Redis modes.
#
#   native/logwrites.sh <mode> <seconds> <mount options> <work dir>
#
# Modes: threaded, serial and other run appendsync serve in that mode. redis runs Redis 7.4.1
# (appendonly yes, appendfsync everysec) with one INCR every 2 ms from redis-cli; redis-other runs
# it beside appendsync serve in the mode other on the same file system (a second program that
# syncs every 100 ms, as a database beside Redis does); redis-fast runs redis-benchmark instead.
#
# It makes ext4 with the options of hydo's data disk on the device mapper's log-writes target
# over a loop device, mounts it with <mount options> (hydo's default is rw), runs the mode for
# <seconds>, and stops it with SIGKILL. The log-writes target logs every write the disk
# completed, and logs it only when a flush comes after it, so the log up to a flush is what a
# disk with a volatile write cache keeps when the power goes right after that flush. The script
# replays the log up to each flush and each FUA write, mounts a copy (ext4 replays its journal,
# as at a boot), and prints one line per point: what appendsync scan (or appendsync zeros on
# Redis's incr.aof) found. The last line counts the points with zero bytes inside the log's size.
set -euo pipefail
MODE=$1 SECS=$2 OPTS=$3 W=$4
HERE="$(cd "$(dirname "$0")" && pwd)"
BIN=${APPENDSYNC:-$HERE/../bin/appendsync}
MAXPTS=${MAXPTS:-400}
mkdir -p "$W" && cd "$W"
rm -f data.img log.img roll.img chk.img
truncate -s 64M data.img
truncate -s 4G log.img
D=$(losetup -f --show data.img)
L=$(losetup -f --show log.img)
N=lw$$
dmsetup create $N --table "0 $(blockdev --getsz "$D") log-writes $D $L"
mkfs.ext4 -q -F -b 4096 -O ^metadata_csum,^64bit,^flex_bg,^resize_inode,has_journal -J size=16 \
  -E nodiscard,lazy_itable_init=0,lazy_journal_init=0 /dev/mapper/$N
mkdir -p mnt cm
mount -t ext4 -o "$OPTS" /dev/mapper/$N mnt
grep " $W/mnt " /proc/mounts
dmsetup message $N 0 mark start
case "$MODE" in
redis*)
  mkdir -p mnt/redis
  docker run -d --name r$$ -v "$W/mnt/redis:/data" redis:7.4.1 \
    redis-server --appendonly yes --appendfsync everysec --save "" > /dev/null
  sleep 2
  side=
  if [ "$MODE" = redis-other ]; then
    "$BIN" serve mnt/side other > side.txt 2>&1 &
    side=$!
  fi
  if [ "$MODE" = redis-fast ]; then
    timeout "$SECS" docker exec r$$ redis-benchmark -q -t set,lpush -n 100000000 -r 100000 -d 64 \
      -c 4 > load.txt 2>&1 || true
  else
    timeout "$SECS" docker exec r$$ redis-cli -r -1 -i 0.002 INCR k > load.txt 2>&1 || true
  fi
  docker kill r$$ > /dev/null
  [ -z "$side" ] || kill -KILL "$side"
  docker rm r$$ > /dev/null
  tail -1 load.txt
  ;;
*)
  timeout -s KILL "$SECS" "$BIN" serve mnt/aof "$MODE" > serve.txt 2>&1 || true
  tail -2 serve.txt
  ;;
esac
dmsetup message $N 0 mark end
umount mnt
dmsetup remove $N
losetup -d "$D" "$L"

"$BIN" logwrites log.img list > entries.txt
start=$(awk '$4 ~ /mark/ && $5 == "start" {print $1}' entries.txt)
end=$(awk '$4 ~ /mark/ && $5 == "end" {print $1}' entries.txt)
awk -v s="$start" -v e="$end" '$1 > s && $1 < e && $4 ~ /flush|fua/ {print $1}' entries.txt > points.txt
n=$(wc -l < points.txt)
step=$(( (n + MAXPTS - 1) / MAXPTS ))
[ "$step" -ge 1 ] || step=1
echo "entries $(wc -l < entries.txt), flush and FUA points $n, checking every $step"
truncate -s 64M roll.img
prev=0
i=0
bad=0
checked=0
: > results.txt
while read -r p; do
  i=$((i + 1))
  [ $(( i % step )) -eq 0 ] || [ "$i" -eq "$n" ] || continue
  "$BIN" logwrites log.img apply roll.img "$prev" $((p + 1))
  prev=$((p + 1))
  cp --sparse=always roll.img chk.img
  C=$(losetup -f --show chk.img)
  if ! mount -t ext4 -o "$OPTS" "$C" cm 2> mount.err; then
    echo "point $p: mount failed: $(head -c 200 mount.err)" >> results.txt
    losetup -d "$C"
    continue
  fi
  if [ "${MODE#redis}" != "$MODE" ]; then
    f=$(ls cm/redis/appendonlydir/*.incr.aof 2> /dev/null | tail -1 || true)
    if [ -n "$f" ]; then r="$(basename "$f"): $("$BIN" zeros "$f")"; else r="no incr.aof yet"; fi
  elif [ -f cm/aof/log.aof ]; then
    r=$("$BIN" scan cm/aof/log.aof cm/aof/synced)
  else
    r="no log yet"
  fi
  umount cm
  losetup -d "$C"
  checked=$((checked + 1))
  case "$r" in *" zero bytes from"*) bad=$((bad + 1)) ;; esac
  echo "point $p: $r" >> results.txt
done < points.txt
cat results.txt
echo "SUMMARY mode $MODE, mount $OPTS, kernel $(uname -r): $checked points checked, $bad with zero bytes inside the log's size"
