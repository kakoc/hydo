#!/bin/bash
# power-cut-copy.sh [nosync|sync]: Grist v1.7.23 from its Docker image, without hydo, with
# GRIST_SQLITE_MODE as given (nosync is the default). /persist is an ext4 file system on a loop
# device. A document with a table, a sync, then 5 records added through the REST API; a copy of the
# device file made at once stands for the disk at a power loss, a copy made after sync for a clean
# shutdown. Needs Docker, sudo for mount, python3 and Linux.
set -u
MODE=${1:-nosync}
W=$(mktemp -d); cd "$W"
truncate -s 512M data.img && mkfs.ext4 -q data.img
mkdir persist && sudo mount -o loop data.img persist && sudo chown 1001:1001 persist
docker run -d --name grist-cut -p 127.0.0.1:8484:8484 -v "$W/persist:/persist" \
  -e GRIST_IN_SERVICE=true -e GRIST_DEFAULT_EMAIL=test@example.com -e GRIST_SQLITE_MODE=$MODE \
  gristlabs/grist:1.7.23 > /dev/null
for _ in $(seq 1 90); do curl -fs -o /dev/null localhost:8484/status && break; sleep 2; done
B=localhost:8484; J=$W/cookies; H='Content-Type: application/json'
curl -s -c $J -o /dev/null $B/login     # the minimal login: the session of the default user
org=$(curl -s -b $J $B/api/orgs | python3 -c 'import json,sys; print(json.load(sys.stdin)[0]["id"])')
ws=$(curl -s -b $J $B/api/orgs/$org/workspaces | python3 -c 'import json,sys; print(json.load(sys.stdin)[0]["id"])')
doc=$(curl -s -b $J -H "$H" -d '{"name":"test"}' $B/api/workspaces/$ws/docs | tr -d '"')
curl -s -b $J -H "$H" -d '{"tables":[{"id":"Items","columns":[{"id":"V","fields":{"type":"Text"}}]}]}' $B/api/docs/$doc/tables > /dev/null
sync; sleep 1   # the document and its table are on the disk before the new records
for i in 1 2 3 4 5; do
  curl -s -b $J -H "$H" -d "{\"records\":[{\"fields\":{\"V\":\"record $i\"}}]}" -w " %{http_code}\n" $B/api/docs/$doc/tables/Items/records
done
curl -s -b $J "$B/api/docs/$doc/sql?q=SELECT%20count(*)%20AS%20n%20FROM%20Items" ; echo
cp --sparse=always data.img cut.img     # the disk as a power loss leaves it
sync; sleep 1
cp --sparse=always data.img synced.img
for c in cut synced; do
  mkdir -p m-$c && sudo mount -o loop $c.img m-$c
  echo "== the copy $c ($MODE): rows of Items in docs/$doc.grist"
  rm -rf chk && mkdir chk && sudo cp m-$c/docs/$doc.grist* chk/ && sudo chown -R "$(id -u)" chk && ls -l chk
  python3 -c 'import sqlite3,sys; c=sqlite3.connect(sys.argv[1]); print(c.execute("pragma integrity_check").fetchall(), c.execute("select id, V from Items").fetchall())' chk/$doc.grist
  sudo umount m-$c
done
docker rm -f grist-cut > /dev/null; sudo umount persist; cd /; rm -rf "$W"
