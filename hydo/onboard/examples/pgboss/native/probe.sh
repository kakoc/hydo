#!/bin/bash
# pg-boss on the runner's Docker, without hydo: job sends from 4 clients while workers are killed
# and cut off from PostgreSQL past their heartbeat, and PostgreSQL is paused and restarted, then
# the final check.
cd "$(dirname "$0")/.."
cat > docker-compose.override.yml <<'YML'
services:
  client:
    image: alpine:3.20
    command: sleep infinity
    volumes:
      - ./bin:/x
YML
docker compose up -d 2>&1 | tail -3
P() { docker compose exec -T -e BGC_DIR=/tmp/bgc "$@"; }
t0=$(date +%s); until P client /x/bgc-amd64 ready >/dev/null 2>&1; do sleep 3; [ $(( $(date +%s) - t0 )) -gt 300 ] && { echo "not ready"; docker compose logs api | tail -40; exit 1; }; done
echo "ready after $(( $(date +%s) - t0 )) s"
loops() { local end=$(( $(date +%s) + $2 ))
  for w in 1 2 3 4; do ( n=0; while [ $(date +%s) -lt $end ]; do n=$((n+1)); { date -u +%T.%3N; P client /x/bgc-amd64 send $w$n$1; date -u +%T.%3N; } > /tmp/b-$w$n$1.out 2>&1; sleep 0.2; done ) & done; }
net=$(docker network ls --format '{{.Name}}' | grep default | head -1)
loops 0 170 &
for s in worker1 worker2 worker1; do
  sleep 12; echo "$(date -u +%T) kill $s"; docker compose kill -s KILL $s >/dev/null 2>&1; sleep 3; docker compose start $s >/dev/null 2>&1
done
sleep 10; c=$(docker compose ps -q worker2); echo "$(date -u +%T) disconnect worker2 18 s"; docker network disconnect $net $c; sleep 18; docker network connect --alias worker2 $net $c
sleep 10; c=$(docker compose ps -q worker1); echo "$(date -u +%T) disconnect worker1 30 s"; docker network disconnect $net $c; sleep 30; docker network connect --alias worker1 $net $c
sleep 10; echo "$(date -u +%T) pause worker2 25 s"; docker compose pause worker2 >/dev/null; sleep 25; docker compose unpause worker2 >/dev/null
sleep 10; echo "$(date -u +%T) pause postgres 20 s"; docker compose pause postgres >/dev/null; sleep 20; docker compose unpause postgres >/dev/null
sleep 10; echo "$(date -u +%T) restart postgres"; docker compose restart postgres >/dev/null 2>&1
wait; sleep 5
grep -hv "^[0-9][0-9]:" /tmp/b-*.out | cut -c1-140 | sed 's/send [0-9]* /send N /' | sort | uniq -c | sort -rn | head -8
P client /x/bgc-amd64 check 2>&1 | tail -14
docker compose ps
for s in worker1 worker2 api; do echo "== $s"; docker compose logs -t $s 2>&1 | grep -iE "error|rolled back|claim" | cut -c1-260 | sed 's/^[^ ]* //' | sort | uniq -c | sort -rn | head -8; done
