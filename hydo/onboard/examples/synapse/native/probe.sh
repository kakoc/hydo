#!/bin/bash
# Synapse on the runner's Docker, without hydo: messages with transaction ids and read receipts
# from 4 clients while Synapse is killed and PostgreSQL restarts and pauses, then the final check.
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
P() { docker compose exec -T -e MXC_DIR=/tmp/mxc "$@"; }
P client /x/mxc-amd64 init 2>&1 | tail -3
loops() { local end=$(( $(date +%s) + $2 ))
  for w in 1 2 3 4; do ( n=0; while [ $(date +%s) -lt $end ]; do n=$((n+1)); if [ $w = 4 ]; then c=receipt; else c=send; fi; P -e MXC_HTTP_TIMEOUT=2 client /x/mxc-amd64 $c $1$w$n > /tmp/m-$1$w$n.out 2>&1; done ) & done; }
loops a 140 &
for round in 1 2 3; do sleep 15; echo "kill synapse"; docker compose kill -s KILL synapse >/dev/null 2>&1; sleep 3; docker compose start synapse >/dev/null 2>&1; done
sleep 15; echo "restart db"; docker compose restart db >/dev/null 2>&1
sleep 15; echo "pause db 20 s"; docker compose pause db >/dev/null; sleep 20; docker compose unpause db >/dev/null
wait; sleep 10
cat /tmp/m-*.out | cut -c1-120 | sed 's/[0-9]\{2,\}/N/g' | sort | uniq -c | sort -rn | head -8
P client /x/mxc-amd64 check 2>&1 | tail -8
docker compose ps
docker compose logs synapse 2>&1 | grep -E "ERROR|Traceback" | cut -c1-200 | sort | uniq -c | sort -rn | head -8
