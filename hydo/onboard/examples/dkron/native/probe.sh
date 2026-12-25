#!/bin/bash
# Dkron's three servers on the runner's Docker, without hydo: job creations and manual runs from 4
# clients while the leader is killed, paused and cut off, then the final check.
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
P() { docker compose exec -T -e DKC_DIR=/tmp/dkc "$@"; }
P client /x/dkc-amd64 init 2>&1 | tail -3
loops() { local end=$(( $(date +%s) + $2 ))
  for w in 1 2 3 4; do ( n=0; while [ $(date +%s) -lt $end ]; do n=$((n+1)); if [ $((w % 2)) = 0 ]; then c=run; else c=job; fi; { date -u +%T.%3N; P client /x/dkc-amd64 $c $1$w$n; date -u +%T.%3N; } > /tmp/d-$1$w$n.out 2>&1; sleep 1; done ) & done; }
net=$(docker network ls --format '{{.Name}}' | grep default | head -1)
loops a 150 &
for round in 1 2; do
  sleep 20; l=$(P client /x/dkc-amd64 leader | tr -d '\r'); echo "kill leader $l"; docker compose kill -s KILL $l >/dev/null 2>&1; sleep 10; docker compose start $l >/dev/null 2>&1
done
sleep 20; l=$(P client /x/dkc-amd64 leader | tr -d '\r'); echo "pause leader $l 20 s"; docker compose pause $l >/dev/null; sleep 20; docker compose unpause $l >/dev/null
sleep 15; l=$(P client /x/dkc-amd64 leader | tr -d '\r'); c=$(docker compose ps -q $l); echo "disconnect leader $l 20 s"; docker network disconnect $net $c; sleep 20; docker network connect --alias $l $net $c
wait; sleep 10
grep -hv "^[0-9][0-9]:" /tmp/d-*.out | cut -c1-140 | sort | uniq -c | sort -rn | head -8
P client /x/dkc-amd64 check 2>&1 | tee /tmp/check.txt | tail -14
for j in $(sed -n "s/^job \(w[^:]*\): .*/\1/p" /tmp/check.txt); do echo "== $j created: $(tr '\n' ' ' < /tmp/d-${j#w}.out)"; done
docker compose ps
for s in s1 s2 s3; do docker compose logs -t $s 2>&1 | grep -E "leadership acquired|leadership lost|Starting scheduler|establish|failed to" | cut -c1-220 | tail -12; done
