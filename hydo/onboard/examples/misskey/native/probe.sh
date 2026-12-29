#!/bin/bash
# Misskey 2026.12.1 on the runner's Docker, without hydo: an admin, 20 users, and a note with a
# single-choice poll (multiple: false). (1) One user votes for choice 0, then for choice 1: the
# second vote is refused (ALREADY_VOTED). (2) Each of 19 users sends a vote for choice 0 and one
# for choice 1 at the same time. Expected: one vote per user, and the poll's counts sum to the
# number of voters.
cd "$(dirname "$0")/.."
docker compose up -d 2>&1 | tail -2
A=http://localhost:3000/api
t0=$(date +%s)
until [ "$(curl -s -o /dev/null -w '%{http_code}' -X POST -H 'content-type: application/json' -d '{}' $A/meta)" = 200 ]; do sleep 5; [ $(( $(date +%s) - t0 )) -gt 600 ] && { echo "not ready"; docker compose logs web | tail -40; exit 1; }; done
echo "ready after $(( $(date +%s) - t0 )) s"
P() { curl -s -X POST -H 'content-type: application/json' -d "$2" $A/$1; }
adm=$(P admin/accounts/create '{"username":"admin","password":"Passw0rd123"}'); echo "admin: ${adm:0:200}"
AT=$(echo "$adm" | jq -r '.token // empty')
declare -a TOK
for i in $(seq 1 20); do r=$(P admin/accounts/create "{\"i\":\"$AT\",\"username\":\"u$i\",\"password\":\"Passw0rd123\"}"); TOK[$i]=$(echo "$r" | jq -r '.token // empty'); [ $i = 1 ] && echo "user: ${r:0:200}"; done
echo "users with tokens: $(for i in $(seq 1 20); do [ -n "${TOK[$i]}" ] && echo x; done | wc -l)"
SQL() { docker compose exec -T db psql -U misskey -d misskey -At -c "$1"; }
mkpoll() { P notes/create "{\"i\":\"$AT\",\"text\":\"$1\",\"poll\":{\"choices\":[\"yes\",\"no\",\"maybe\"],\"multiple\":false}}" | jq -r '.createdNote.id // empty'; }
N1=$(mkpoll serial); echo "poll note: $N1"
vote() { curl -s -o /tmp/v.$4.json -w '%{http_code}' -X POST -H 'content-type: application/json' -d "{\"i\":\"$1\",\"noteId\":\"$2\",\"choice\":$3}" $A/notes/polls/vote; }
a=$(vote ${TOK[1]} $N1 0 s0); b=$(vote ${TOK[1]} $N1 1 s1); echo "RESULT serial: first $a, second $b $(head -c 200 /tmp/v.s1.json)"
for round in 1 2 3; do
  N=$(mkpoll burst$round); mkdir -p /tmp/vb; rm -f /tmp/vb/*
  for i in $(seq 2 20); do ( vote ${TOK[$i]} $N 0 r$round-$i-0 > /tmp/vb/$i-0 ) & ( vote ${TOK[$i]} $N 1 r$round-$i-1 > /tmp/vb/$i-1 ) & done; wait
  echo "RESULT burst $round: answers $(cat /tmp/vb/* | sort | uniq -c | tr '\n' ' ') users with two votes: $(SQL "SELECT count(*) FROM (SELECT \"userId\" FROM poll_vote WHERE \"noteId\"='$N' GROUP BY \"userId\" HAVING count(*) > 1) t;") of 19, poll counts $(SQL "SELECT votes FROM poll WHERE \"noteId\"='$N';")"
done
docker compose logs web 2>&1 | grep -iE 'error' | cut -c1-200 | sort | uniq -c | sort -rn | head -5
