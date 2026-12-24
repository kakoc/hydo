#!/bin/bash
# Papra 26.8.0 with its documented Compose file; app-data on an ext4 loop device. Five document
# uploads answered 200, then a copy of the device (the disk at a power loss) and a copy after sync.
set -x
mkdir -p /tmp/papra && cd /tmp/papra
truncate -s 512M /tmp/data.img && mkfs.ext4 -q /tmp/data.img
mkdir app-data && sudo mount -o loop /tmp/data.img app-data && sudo mkdir -p app-data/db app-data/documents && sudo chown -R 1000:1000 app-data
cat > docker-compose.yml <<'YML'
services:
  papra:
    image: ghcr.io/papra-hq/papra:26.8.0-rootless
    ports: ["1221:1221"]
    environment:
      AUTH_SECRET: 3f0c9a6d2b7e41c58a90d1e2f3a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f6071829304a5b6c
      APP_BASE_URL: http://localhost:1221
    volumes: ["./app-data:/app/app-data"]
    user: "1000:1000"
YML
docker compose up -d
for i in $(seq 1 60); do curl -fs localhost:1221/api/health >/dev/null && break; sleep 2; done
curl -s -X POST localhost:1221/api/auth/sign-up/email -H 'content-type: application/json' -d '{"email":"a@example.com","password":"pass-for-a-test","name":"a"}'; echo
curl -s -c jar -X POST localhost:1221/api/auth/sign-in/email -H 'content-type: application/json' -d '{"email":"a@example.com","password":"pass-for-a-test"}'; echo
org=$(curl -s -b jar -X POST localhost:1221/api/organizations -H 'content-type: application/json' -d '{"name":"test"}' | python3 -c 'import json,sys; print(json.load(sys.stdin)["organization"]["id"])')
echo "org=$org"
head -c 2000 /dev/urandom | base64 > f0.txt; curl -s -o /dev/null -w "upload 0: %{http_code}\n" -b jar -F "file=@f0.txt" localhost:1221/api/organizations/$org/documents
sync; sleep 1   # the database, the organization and a first document are on the disk
for i in 1 2 3 4 5; do head -c 20000 /dev/urandom | base64 > f$i.txt; curl -s -o /dev/null -w "upload $i: %{http_code}\n" -b jar -F "file=@f$i.txt" localhost:1221/api/organizations/$org/documents; done
cp --sparse=always /tmp/data.img /tmp/cut.img
sleep 4; cp --sparse=always /tmp/data.img /tmp/cut5.img
sleep 10; cp --sparse=always /tmp/data.img /tmp/cut15.img
docker compose logs --no-color | tail -40
sync; sleep 1
cp --sparse=always /tmp/data.img /tmp/synced.img
for c in cut cut5 cut15 synced; do
  mkdir -p /tmp/m-$c && sudo mount -o loop /tmp/$c.img /tmp/m-$c
  echo "== the copy $c: document files"; sudo find /tmp/m-$c/documents -type f -printf '%s %p\n' | sort
  echo "== the copy $c: document rows"; sudo sqlite3 /tmp/m-$c/db/db.sqlite 'select id, original_size, original_storage_key from documents' 2>&1 || sudo ls -l /tmp/m-$c/db
done
