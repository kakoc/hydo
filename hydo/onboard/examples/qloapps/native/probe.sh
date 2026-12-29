#!/bin/bash
# QloApps 1.8.0 on the runner's Docker, without hydo: install from the command line, enable the
# webservice with a key that may POST bookings, then (1) bookings of one room type for one night
# one after another until it refuses, (2) a burst of 12 bookings at once for another night.
# Expected: no room booked twice for the same night without the back-order (overbooking) flag,
# and no more bookings without the flag than the room type has rooms.
cd "$(dirname "$0")/.."
docker compose up -d 2>&1 | tail -2
X() { docker compose exec -T qlo bash -c "$1"; }
sleep 20; X 'ps aux | head -30; ls /home/qloapps/www/QloApps | head -50; ls /etc/supervisor/conf.d 2>/dev/null; cat /etc/os-release | head -2'
docker compose logs qlo | tail -20
t0=$(date +%s); until X 'mysqladmin -uroot -phydo-root-pass ping' 2>/dev/null | grep -q alive; do sleep 3; [ $(( $(date +%s) - t0 )) -gt 300 ] && { echo "no mysql"; break; }; done
R=/home/qloapps/www/QloApps
I=$(X "ls -d $R/install $R/install-dev 2>/dev/null | head -1" | tr -d '\r')
echo "installer: $I"
X "cd $I && php index_cli.php --domain=localhost:8080 --db_server=127.0.0.1 --db_user=root --db_password=hydo-root-pass --db_name=qloapps --db_create=1 --email=admin@hydo.dev --password=Passw0rd123 --country=us --name=HydoHotel 2>&1 | tail -15"
X "ls $R | head -40; ls $R/config | head"
Q() { X "mysql -uroot -phydo-root-pass qloapps -N -e \"$1\"" 2>/dev/null; }
Q "SHOW TABLES LIKE '%webservice%'; SELECT id_hotel, hotel_name FROM qlo_htl_branch_info; SELECT id_product, COUNT(*) FROM qlo_htl_room_information GROUP BY id_product;"
K=HYDOCAMPAIGNABWEBSERVICEKEY00001
Q "UPDATE qlo_configuration SET value='1' WHERE name='PS_WEBSERVICE'; INSERT INTO qlo_webservice_account (\\\`key\\\`, description, class_name, is_module, active) VALUES ('$K','hydo','WebserviceRequest',0,1); SET @w=LAST_INSERT_ID(); INSERT INTO qlo_webservice_account_shop (id_webservice_account, id_shop) VALUES (@w,1); INSERT INTO qlo_webservice_permission (resource, method, id_webservice_account) VALUES ('bookings','GET',@w),('bookings','POST',@w),('bookings','HEAD',@w),('hotels','GET',@w),('room_types','GET',@w);"
Q "SELECT * FROM qlo_webservice_account; SELECT COUNT(*) FROM qlo_configuration WHERE name='PS_WEBSERVICE' AND value='1';"
X "rm -rf $I; sed -i \"s/define('_PS_MODE_DEV_', true)/define('_PS_MODE_DEV_', false)/\" $R/config/defines.inc.php; grep _PS_MODE_DEV_ $R/config/defines.inc.php | head -1"
U="http://localhost:8080/webservice/dispatcher.php"
curl -s "$U?url=bookings&ws_key=$K&output_format=JSON" | head -c 400; echo
RT=$(Q "SELECT id_product FROM qlo_htl_room_information GROUP BY id_product ORDER BY COUNT(*) LIMIT 1" | tr -d '\r')
NR=$(Q "SELECT COUNT(*) FROM qlo_htl_room_information WHERE id_product=$RT" | tr -d '\r')
HID=$(Q "SELECT id_hotel FROM qlo_htl_room_information WHERE id_product=$RT LIMIT 1" | tr -d '\r')
echo "room type $RT of hotel $HID has $NR rooms"
book() { # book <checkin> <checkout> <tag>: prints the HTTP code
  curl -s -o /tmp/q.$3.json -w '%{http_code}' -X POST "$U?url=bookings&ws_key=$K&output_format=JSON" -H 'content-type: application/json' -d "{\"booking\":{\"id_property\":$HID,\"currency\":\"USD\",\"booking_status\":1,\"payment_status\":3,\"source\":\"hydo\",\"customer_detail\":{\"firstname\":\"Guest\",\"lastname\":\"Guest$(echo $3 | tr 0-9 a-j)\",\"email\":\"$3@hydo.dev\",\"phone\":\"0123456789\",\"address\":\"1 Main St\",\"city\":\"Albany\",\"zip\":\"12207\",\"state_code\":\"NY\",\"country_code\":\"US\"},\"payment_detail\":{\"payment_type\":\"pay at hotel\",\"payment_method\":\"cash\"},\"room_types\":[{\"id_room_type\":$RT,\"checkin_date\":\"$1\",\"checkout_date\":\"$2\",\"number_of_rooms\":1}]}}"
}
nights() { Q "SELECT COUNT(*), SUM(is_back_order=0), COUNT(DISTINCT CASE WHEN is_back_order=0 THEN id_room END) FROM qlo_htl_booking_detail WHERE id_product=$RT AND date_from='$1 00:00:00';"; }
dups() { Q "SELECT id_room, COUNT(*), GROUP_CONCAT(id_order) FROM qlo_htl_booking_detail WHERE id_product=$RT AND date_from='$1 00:00:00' AND is_back_order=0 GROUP BY id_room HAVING COUNT(*)>1;"; }
c=""; for i in $(seq 1 $((NR+2))); do c="$c $(book 2027-03-01 2027-03-02 s$i)"; done
echo "RESULT serial: answers [$c] bookings/without back order/distinct rooms: $(nights 2027-03-01) (rooms $NR)"
head -c 600 /tmp/q.s1.json; echo; head -c 400 /tmp/q.s$((NR+2)).json; echo
mkdir -p /tmp/qb; rm -f /tmp/qb/*
for i in $(seq 1 12); do ( book 2027-03-10 2027-03-11 p$i > /tmp/qb/$i ) & done; wait
echo "RESULT burst 12: answers $(cat /tmp/qb/* | sort | uniq -c | tr '\n' ' ') bookings/without back order/distinct rooms: $(nights 2027-03-10) (rooms $NR); rooms twice: $(dups 2027-03-10 | tr '\n' ';')"
for i in 1 2 3; do head -c 300 /tmp/q.p$i.json; echo; done
for r in 2 3; do rm -f /tmp/qb/*; d=2027-04-0$r; for i in $(seq 1 12); do ( book $d 2027-04-0$((r+1)) r$r$i > /tmp/qb/$i ) & done; wait
echo "RESULT burst 12 ($d): answers $(cat /tmp/qb/* | sort | uniq -c | tr '\n' ' ') bookings/without back order/distinct rooms: $(nights $d) (rooms $NR); rooms twice: $(dups $d | tr '\n' ';')"; done
X "tail -20 $R/log/*.log 2>/dev/null; tail -20 /var/log/apache2/error.log 2>/dev/null" | cut -c1-250
