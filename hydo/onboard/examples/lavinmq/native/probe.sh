#!/bin/bash
# LavinMQ's three clustered nodes on the runner's Docker, without hydo: confirmed publishes from 4
# clients through every node while the leader is killed, paused and cut off, then the final check.
cd "$(dirname "$0")/.."
cat > docker-compose.override.yml <<'YML'
services:
  client:
    image: alpine:3.20
    command: sleep infinity
    volumes:
      - ./bin:/x
      - fx:/data/vol/fx
YML
docker compose up -d 2>&1 | tail -3
P() { docker compose exec -T -e LMC_DIR=/tmp/lmc "$@"; }
t0=$(date +%s); until P client /x/lmc-amd64 ready n3 >/dev/null 2>&1; do sleep 3; [ $(( $(date +%s) - t0 )) -gt 300 ] && { echo "not ready"; docker compose logs n1 n2 n3 | tail -60; exit 1; }; done
echo "ready after $(( $(date +%s) - t0 )) s, leader $(P client /x/lmc-amd64 leader)"
P client /x/lmc-amd64 init 2>&1 | tail -3
loops() { local end=$(( $(date +%s) + $2 ))
  for w in 1 2 3 4; do ( n=0; while [ $(date +%s) -lt $end ]; do n=$((n+1)); { date -u +%T.%3N; if [ $((w % 2)) = 0 ]; then c=txpub; else c=pub; fi; P client /x/lmc-amd64 $c $w$n$1; date -u +%T.%3N; } > /tmp/l-$w$n$1.out 2>&1; sleep 0.3; done ) & done; }
net=$(docker network ls --format '{{.Name}}' | grep default | head -1)
loops 0 170 &
for round in 1 2; do
  sleep 20; l=$(P client /x/lmc-amd64 leader | tr -d '\r'); echo "$(date -u +%T) kill leader $l"; docker compose kill -s KILL $l >/dev/null 2>&1; sleep 10; docker compose start $l >/dev/null 2>&1
done
sleep 20; l=$(P client /x/lmc-amd64 leader | tr -d '\r'); echo "$(date -u +%T) pause leader $l 20 s"; docker compose pause $l >/dev/null; sleep 20; docker compose unpause $l >/dev/null
sleep 20; l=$(P client /x/lmc-amd64 leader | tr -d '\r'); c=$(docker compose ps -q $l); echo "$(date -u +%T) disconnect leader $l 20 s"; docker network disconnect $net $c; sleep 20; docker network connect --alias $l $net $c
sleep 15; echo "$(date -u +%T) kill all three nodes"; docker compose kill -s KILL n1 n2 n3 >/dev/null 2>&1; sleep 3; docker compose start n1 n2 n3 >/dev/null 2>&1
wait; sleep 10
grep -hv "^[0-9][0-9]:" /tmp/l-*.out | cut -c1-140 | sed 's/pub [0-9]* /pub N /' | sort | uniq -c | sort -rn | head -8
P client /x/lmc-amd64 check 2>&1 | tail -14
docker compose ps
for s in n1 n2 n3; do echo "== $s"; docker compose logs -t $s 2>&1 | grep -iE "leader|isr|error|fatal|exit|sync" | cut -c1-240 | tail -15; done
