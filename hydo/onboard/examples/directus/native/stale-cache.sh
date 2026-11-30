#!/bin/bash
# stale-cache.sh: Directus's data studio reads a list from its Redis cache that misses tasks
# Directus acknowledged, without hydo, with Docker and the example's docker-compose.yaml (the
# deployment of Directus's documentation).
#
#   sh native/stale-cache.sh restart   # Redis is stopped and started while a task is created
#   sh native/stale-cache.sh crash     # Redis crashes and starts again from its last snapshot
#
# Each prints the titles that a read like the data studio's gets (a GET with the studio's
# Referer, which Directus serves from the cache) next to the rows of PostgreSQL.
set -eu
cd "$(dirname "$0")/.."
P=directus-native
B=http://localhost:8055
mode=${1:-restart}
# the Compose file's bind mounts (./data, ./uploads, ./extensions) go into a folder of its own
W=$(mktemp -d)
cp docker-compose.yaml "$W/"
dc() { docker compose -p $P -f "$W/docker-compose.yaml" "$@"; }
dc up -d >/dev/null 2>&1
for i in $(seq 1 60); do curl -sf $B/server/ping >/dev/null && break; sleep 2; done
ADMIN_EMAIL=admin@example.com ADMIN_PASSWORD=hydo-pass-1 SEED_URL=$B node hydo/seed/seed.mjs | tail -1
T=$(curl -s -X POST $B/auth/login -H 'content-type: application/json' \
  -d '{"email":"ana@example.com","password":"hydo-pass-1"}' | sed 's/.*"access_token":"\([^"]*\)".*/\1/')
studio() { curl -s -m 30 "$B/items/tasks" -H "authorization: Bearer $T" -H "Referer: $B/admin/content/tasks" | grep -o '"title":"[^"]*"' | tr '\n' ' '; echo; }
create() { curl -s -m 60 -X POST "$B/items/tasks" -H "authorization: Bearer $T" -H 'content-type: application/json' -d "{\"title\":\"$1\"}" -o /dev/null -w "POST /items/tasks $1: %{http_code} after %{time_total} s\n"; }
db() { dc exec -T database psql -U directus -Atc 'select title from tasks order by id' | tr '\n' ' '; echo; }

echo "studio before: $(studio)"
if [ "$mode" = restart ]; then
  dc stop cache >/dev/null 2>&1          # SIGTERM: Redis writes its snapshot and stops
  create "made-while-redis-restarts"     # Directus commits it, cannot purge the cache, answers 200
  dc start cache >/dev/null 2>&1         # Redis loads its snapshot, the list cached before
else
  dc exec -T cache redis-cli BGSAVE >/dev/null   # one of Redis's default save points
  sleep 2
  create "made-after-the-snapshot"       # purged in Redis's memory, not in its snapshot
  dc kill -s KILL cache >/dev/null 2>&1  # a crash: Redis starts again from the snapshot
  dc start cache >/dev/null 2>&1
fi
sleep 3
echo "studio after:  $(studio)"
echo "PostgreSQL:    $(db)"
dc down -v >/dev/null 2>&1
docker run --rm -v "$W:/w" alpine:3 sh -c 'rm -r /w/data /w/uploads /w/extensions' >/dev/null 2>&1 || true
rm -r "$W"
