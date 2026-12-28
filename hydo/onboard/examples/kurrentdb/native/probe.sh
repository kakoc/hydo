#!/bin/bash
# KurrentDB's three-node cluster on the runner's Docker, without hydo: appends from 4 clients while
# the leader is killed, paused and cut off, then the final check.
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
P() { docker compose exec -T -e KDC_DIR=/tmp/kdc "$@"; }
P client /x/kdc-amd64 init 2>&1 | tail -3
P client /x/kdc-amd64 leader
loops() { # loops <prefix> <seconds>
  local end=$(( $(date +%s) + $2 ))
  for w in 1 2 3 4; do ( n=0; while [ $(date +%s) -lt $end ]; do n=$((n+1)); if [ $((w % 2)) = 0 ]; then c=own; else c=shared; fi; P -e KDC_DEADLINE=20 client /x/kdc-amd64 $c $1$w$n > /tmp/k-$1$w$n.out 2>&1; done ) & done
}
net=$(docker network ls --format '{{.Name}}' | grep default | head -1)
loops a 150 &
for round in 1 2; do
  sleep 15; l=$(P client /x/kdc-amd64 leader | tr -d '\r'); echo "kill leader $l"; docker compose kill -s KILL $l >/dev/null 2>&1; sleep 10; docker compose start $l >/dev/null 2>&1
done
sleep 15; l=$(P client /x/kdc-amd64 leader | tr -d '\r'); echo "pause leader $l 20 s"; docker compose pause $l >/dev/null; sleep 20; docker compose unpause $l >/dev/null
sleep 10; l=$(P client /x/kdc-amd64 leader | tr -d '\r'); c=$(docker compose ps -q $l); echo "disconnect leader $l 20 s"; docker network disconnect $net $c; sleep 20; docker network connect --alias $l $net $c
wait
sleep 10
grep -h "no answer\|conflict on a retry\|not found\|after an unknown" /tmp/k-*.out | cut -c1-160 | sort | uniq -c | sort -rn | head -10
for i in 1 2; do P -e KDC_DIR=/tmp/kdc client /x/kdc-amd64 check 2>&1 | tail -6; done
docker compose ps
docker compose logs n1 2>&1 | tail -5
