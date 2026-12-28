#!/bin/bash
# Pretix's idempotency keys and quota on the runner's Docker, without hydo: the documented
# Compose setup plus a client container (alpine with bin/pxc-amd64).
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
P() { docker compose exec -T -e PXC_DIR=/tmp/pxc "$@"; }
for i in $(seq 1 90); do P client /x/pxc-amd64 ready >/dev/null 2>&1 && break; sleep 3; done
echo "== init e1 (quota 25) and e2 (quota 100000)"
P -e PXC_EVENT=e1 -e PXC_QUOTA=25 client /x/pxc-amd64 init 2>&1 | tail -4
P -e PXC_EVENT=e2 -e PXC_QUOTA=100000 client /x/pxc-amd64 init 2>&1 | tail -2
echo "== burst: 40 orders at once on a quota of 25"
for i in $(seq 1 40); do P -e PXC_EVENT=e1 client /x/pxc-amd64 order b$i > /tmp/b$i.out 2>&1 & done; wait
cat /tmp/b*.out | cut -c1-120 | sort | uniq -c | sort -rn | head -5
P -e PXC_EVENT=e1 client /x/pxc-amd64 check 2>&1 | tail -4
loops() { # loops <prefix> <seconds>: 4 loops of orders on e2 (each with a 4 s deadline)
  local end=$(( $(date +%s) + $2 ))
  for w in 1 2 3 4; do ( n=0; while [ $(date +%s) -lt $end ]; do n=$((n+1)); P -e PXC_EVENT=e2 -e PXC_ORDER_DEADLINE=4 client /x/pxc-amd64 order $1$w-$n > /dev/null 2>&1; done ) & done
}
pc=$(docker compose ps -q pretix); pg=$(docker compose ps -q postgres)
for round in 1 2 3; do
  echo "== kill round $round: SIGKILL of the pretix container while 4 clients create orders"
  loops kill$round- 8; sleep 4; docker kill -s KILL $pc >/dev/null; wait; docker start $pc >/dev/null
  for i in $(seq 1 60); do P client /x/pxc-amd64 ready >/dev/null 2>&1 && break; sleep 2; done
  P client /x/pxc-amd64 keys 2>&1 | tail -8
done
echo "== pause: postgres paused 45 s while 4 clients create orders (gunicorn's 30 s timeout)"
loops pause- 6; sleep 3; docker pause $pg >/dev/null; sleep 45; docker unpause $pg >/dev/null; wait
sleep 5; P client /x/pxc-amd64 keys 2>&1 | tail -8
docker compose logs pretix 2>&1 | grep -i "timeout\|killed\|SIGKILL\|SIGABRT\|WORKER" | tail -8
echo "== after 75 s: each locked key, asked again"
sleep 75
P client /x/pxc-amd64 keys 2>&1 > /tmp/keys.txt; cat /tmp/keys.txt | tail -12
for k in $(awk '/locked key/{print $3}' /tmp/keys.txt | head -6); do
  echo "$k: $(P client sh -c "wget -q -S -O - --header 'Authorization: Token hydopretixtoken0123456789abcdefghijklmnopqrstuvwxyz0123456789ab' 'http://pretix/api/v1/idempotency_query?key=$k' 2>&1 | grep -E 'HTTP/|detail' | tr '\n' ' '")"
done
echo "== orders of e2 per locked key"
P -e PXC_EVENT=e2 client /x/pxc-amd64 check 2>&1 | tail -6
docker compose ps
