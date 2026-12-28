#!/bin/bash
# Why the app does not sync: start the stack, wait, then show the app's log, the server's apps
# (GraphQL) and the /dev answer, and one signed-less PUT to the app.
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
docker compose up -d 2>&1 | tail -1
sleep 60
docker compose exec -T client sh -c 'apk add -q curl >/dev/null 2>&1; echo "== gql"; curl -s -m 10 -X POST http://inngest:8288/v0/gql -H "content-type: application/json" -d "{\"query\":\"{ apps { id name url error functionCount connected } }\"}"; echo; echo "== dev"; curl -s -m 10 http://inngest:8288/dev | head -c 1500; echo; echo "== PUT app"; curl -s -m 10 -i -X PUT http://app:3000/api/inngest | head -20; echo; echo "== GET app"; curl -s -m 10 -i http://app:3000/api/inngest | head -30'
echo "== app log"; docker compose logs app | tail -40
echo "== inngest log (no event lines)"; docker compose logs inngest | grep -viE "publishing event|received event" | cut -c1-400 | tail -40
docker compose exec -T client /x/igc-amd64 sync; echo "sync rc=$?"
