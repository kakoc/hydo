#!/bin/bash
# The BullMQ probe on a plain Docker host (no hydo): the Compose setup with the PostgreSQL backend
# (or BQ_BACKEND=redis as $1), ten jobs and two flaky jobs, a SIGKILL of one worker while it holds
# jobs, then a PostgreSQL restart while jobs flow; after each, the jobs' states and the effects.
set -u
cd "$(dirname "$0")/.."
B=${1:-postgres}
sed -i "s/BQ_BACKEND: postgres/BQ_BACKEND: $B/" docker-compose.yml
export BQC_API=http://localhost:3000 BQC_DIR=/tmp/bqc
docker compose up -d 2>&1 | tail -3
for i in $(seq 1 90); do ./bin/bqc-amd64 ready >/dev/null 2>&1 && break; sleep 2; done
./bin/bqc-amd64 ready && echo "ready ($B)"
fx() { docker compose exec -T worker1 cat /fx/effects 2>/dev/null; }
st() { for id in "$@"; do echo "$id $(./bin/bqc-amd64 job "$id" | cut -c1-260)"; done; }
echo "== A: ten jobs, two flaky"
for i in $(seq 1 10); do HYDO_CMD_ID=$i ./bin/bqc-amd64 add job a$i >/dev/null; done
for i in 1 2; do ./bin/bqc-amd64 add flaky f$i >/dev/null; done
sleep 1.5
echo "-- SIGKILL worker1"; docker compose kill -s KILL worker1 2>&1 | tail -1
sleep 3; docker compose start worker1 2>&1 | tail -1
sleep 45
st a1 a2 a3 a4 a5 a6 a7 a8 a9 a10 f1 f2
curl -s localhost:3000/counts; echo
echo "== B: PostgreSQL restart while jobs flow"
for i in $(seq 1 5); do ./bin/bqc-amd64 add job b$i >/dev/null; done
docker compose restart postgres 2>&1 | tail -1
for i in $(seq 6 10); do ./bin/bqc-amd64 add job b$i; done
sleep 45
st b1 b2 b3 b4 b5 b6 b7 b8 b9 b10
curl -s localhost:3000/counts; echo
echo "== effects"; fx | awk '{print $1, $2, $3, $4, $5}' | sort | uniq -c | sort -k3 | head -100
for s in api worker1 worker2; do echo "== $s log"; docker compose logs "$s" 2>&1 | tail -25 | cut -c1-300; done
docker compose down -v 2>&1 | tail -1
