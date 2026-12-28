#!/bin/bash
# EverShop on the runner's Docker, without hydo and without faults: a product with 5 in stock
# (manage stock on), 20 guest carts with one item each, then the 20 checkouts sent at once.
# Expected: at most 5 orders, and the stock never below 0.
cd "$(dirname "$0")/.."
docker compose up -d 2>&1 | tail -1
A=http://localhost:3000
t0=$(date +%s); until curl -sf -o /dev/null $A/; do sleep 3; [ $(( $(date +%s) - t0 )) -gt 400 ] && { echo "not ready"; docker compose logs app | tail -40; exit 1; }; done
echo "ready after $(( $(date +%s) - t0 )) s"
docker compose exec -T app npm run user:create -- --name Admin --email admin@example.com --password Passw0rd123 2>&1 | tail -2 | grep -q 'not found' && \
  docker compose exec -T app node packages/evershop/dist/bin/evershop.js user:create --name Admin --email admin@example.com --password Passw0rd123 2>&1 | tail -2
tok=$(curl -s -X POST $A/api/user/tokens -H 'content-type: application/json' -d '{"email":"admin@example.com","password":"Passw0rd123"}')
echo "token answer: ${tok:0:200}"
T=$(echo "$tok" | jq -r '.data.accessToken // .accessToken // empty')
SQL() { docker compose exec -T database psql -U postgres -At -c "$1"; }
mk() { curl -s -X POST $A/api/products -H "authorization: Bearer $T" -H 'content-type: application/json' -d "{\"name\":\"Limited $1\",\"sku\":\"$1\",\"price\":$2,\"qty\":5,\"manage_stock\":1,\"stock_availability\":1,\"status\":1,\"visibility\":1,\"url_key\":\"$(echo $1 | tr A-Z a-z)\",\"group_id\":1,\"weight\":0,\"no_shipping_required\":true}"; }
echo "product: $(mk LIM0 0 | head -c 300)"
SQL "\d product" | grep -iE 'shipping|qty|stock' 
SQL "\d product_inventory" | head -20
SQL "UPDATE product SET no_shipping_required = TRUE WHERE sku LIKE 'LIM%';" 2>&1
round() { local sku=$1 n=$2 mode=${3:-parallel}
  SQL "UPDATE product_inventory SET qty = 5 FROM product WHERE product_inventory_product_id = product_id AND sku = '$sku';" >/dev/null
  local ids=()
  for i in $(seq 1 $n); do
    c=$(curl -s -X POST $A/api/carts -H 'content-type: application/json' -d "{\"customer_email\":\"b$i@example.com\",\"items\":[{\"sku\":\"$sku\",\"qty\":1}]}")
    [ $i = 1 ] && echo "cart keys: $(echo "$c" | jq -c '.data | keys')"
    # the answer's cartId has no dashes, and the cart APIs want the dashed uuid (#1218)
    ids+=("$(echo "$c" | jq -r '.data.cartId // empty' | sed -E 's/^(.{8})(.{4})(.{4})(.{4})(.{12})$/\1-\2-\3-\4-\5/')")
  done
  mkdir -p /tmp/ev; rm -f /tmp/ev/*
  for i in $(seq 1 $n); do
    [ "$mode" = serial ] && wait
    ( curl -s -o /tmp/ev/$i.json -w '%{http_code}' -X POST $A/api/carts/${ids[$((i-1))]}/checkout -H 'content-type: application/json' -d "{\"cart_id\":\"${ids[$((i-1))]}\",\"customer\":{\"email\":\"b$i@example.com\"},\"paymentMethod\":\"zero_checkout\"}" > /tmp/ev/$i.code ) &
  done
  wait
  echo "checkout answers: $(cat /tmp/ev/*.code | sort | uniq -c | tr '\n' ' ')"
  head -c 300 /tmp/ev/1.json; echo
  for f in /tmp/ev/*.json; do jq -r '.error.message // empty' $f 2>/dev/null || echo non-json; done | sort | uniq -c | head -5
  echo "first cart id: ${ids[0]}"
  echo "RESULT $sku: orders $(SQL "SELECT count(*) FROM order_item WHERE product_sku = '$sku';"), stock $(SQL "SELECT qty FROM product_inventory JOIN product ON product_inventory_product_id = product_id WHERE sku = '$sku';") (5 in stock, $n checkouts, $mode, $(grep -c 200 /tmp/ev/*.code | grep -c ':1') accepted)"
}
fresh() { local sku=$1 n=$2 ok=0
  SQL "UPDATE product_inventory SET qty = 5 FROM product WHERE product_inventory_product_id = product_id AND sku = '$sku';" >/dev/null
  for i in $(seq 1 $n); do
    c=$(curl -s -X POST $A/api/carts -H 'content-type: application/json' -d "{\"customer_email\":\"f$i@example.com\",\"items\":[{\"sku\":\"$sku\",\"qty\":1}]}")
    id=$(echo "$c" | jq -r '.data.cartId // empty' | sed -E 's/^(.{8})(.{4})(.{4})(.{4})(.{12})$/\1-\2-\3-\4-\5/')
    [ -z "$id" ] && { echo "cart $i refused: $(echo "$c" | jq -r '.error.message // empty')"; continue; }
    code=$(curl -s -o /tmp/ev/f.json -w '%{http_code}' -X POST $A/api/carts/$id/checkout -H 'content-type: application/json' -d "{\"cart_id\":\"$id\",\"customer\":{\"email\":\"f$i@example.com\"},\"paymentMethod\":\"zero_checkout\"}")
    [ "$code" = 200 ] && ok=$((ok+1)) || echo "checkout $i: $code $(jq -r '.error.message // empty' /tmp/ev/f.json 2>/dev/null)"
  done
  echo "RESULT $sku fresh (cart then checkout, one buyer after another): $ok accepted, stock $(SQL "SELECT qty FROM product_inventory JOIN product ON product_inventory_product_id = product_id WHERE sku = '$sku';") (5 in stock)"
}
mkdir -p /tmp/ev
fresh LIM0 8
round LIM0 20 serial
round LIM0 20 parallel
round LIM0 20 parallel
docker compose logs app 2>&1 | grep -iE 'error|exception' | cut -c1-250 | sort | uniq -c | sort -rn | head -10
