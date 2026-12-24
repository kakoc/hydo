#!/bin/bash
# book-at-once.sh: Easy!Appointments 1.6.1 with the Compose file of compose/, without hydo. The web
# installation, then six bookings of one free slot sent at the same time with curl, then the
# appointments per start time through the admin's API. Needs Docker and curl.
set -u
cd "$(dirname "$0")/../compose"
docker compose up -d 2>/dev/null
B=localhost:80
for _ in $(seq 1 120); do [ "$(curl -s -o /dev/null -w '%{http_code}' $B/)" = 307 ] && break; sleep 2; done
T=0123456789abcdef0123456789abcdef   # CodeIgniter's CSRF check compares the form's token with the cookie
curl -s -b "csrf_cookie=$T" $B/index.php/installation/perform --data-urlencode "csrf_token=$T" \
  --data-urlencode 'admin[first_name]=A' --data-urlencode 'admin[last_name]=B' \
  --data-urlencode 'admin[email]=admin@example.com' --data-urlencode 'admin[username]=admin1' \
  --data-urlencode 'admin[password]=pass-for-a-test' --data-urlencode 'admin[language]=english' \
  --data-urlencode 'company[company_name]=Test' --data-urlencode 'company[company_email]=info@example.com' \
  --data-urlencode 'company[company_link]=https://example.com'; echo
book() {
  curl -s -o /dev/null -w "booking $1: %{http_code}\n" $B/index.php/booking/register -H 'Content-Type: application/json' \
    -d "{\"post_data\":{\"customer\":{\"first_name\":\"C$1\",\"last_name\":\"T\",\"email\":\"c$1@example.com\",\"phone_number\":\"+1 555 0$1\",\"timezone\":\"UTC\"},\"appointment\":{\"start_datetime\":\"2026-12-28 10:00:00\",\"end_datetime\":\"2026-12-28 10:30:00\",\"id_users_provider\":2,\"id_services\":1},\"manage_mode\":false}}"
}
for i in 1 2 3 4 5 6; do book $i & done; wait
echo "appointments per start time:"
curl -s -u admin1:pass-for-a-test "$B/index.php/api/v1/appointments?length=100" | grep -o '"start":"[^"]*"' | sort | uniq -c
docker compose down -v 2>/dev/null
