// evc: the test client of the EverShop example, for hydo's workload.
//
//	evc init           wait for the store, take an admin token (POST /api/user/tokens), and create
//	                   the product LIM: $EVC_STOCK in stock, stock managed, price 0, no shipping
//	                   (so a guest checkout needs only an email and the zero-total payment method)
//	evc buy <id> [n]   n guest buyers (default $EVC_BURST): each creates a cart with one LIM, then
//	                   all n checkouts are sent at once (POST /api/carts/<cart>/checkout); each
//	                   order that the store answers with 200 is acknowledged
//	evc check          the final check: no more orders acknowledged than LIM had in stock
//	evc ready          exit 0 when the store answers
package main

import (
	"bytes"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"os"
	"strings"
	"sync"
	"time"
)

var (
	api     = envDef("EVC_API", "http://app:3000")
	dir     = envDef("EVC_DIR", "/data/evc")
	stock   = atoiDef(os.Getenv("EVC_STOCK"), 10)
	burst   = atoiDef(os.Getenv("EVC_BURST"), 4)
	sku     = envDef("EVC_SKU", "LIM")
	journal = dir + "/outcomes"
	httpc   = &http.Client{Timeout: 30 * time.Second}
)

func main() {
	if len(os.Args) < 2 {
		fmt.Fprintln(os.Stderr, "usage: evc init | buy <id> [n] | check | ready")
		os.Exit(2)
	}
	switch os.Args[1] {
	case "init":
		os.Exit(initStore())
	case "buy":
		n := burst
		if len(os.Args) > 3 {
			n = atoiDef(os.Args[3], burst)
		}
		os.Exit(buy(os.Args[2], n))
	case "check":
		os.Exit(check())
	case "ready":
		r, err := httpc.Get(api + "/")
		if err != nil || r.StatusCode != 200 {
			fmt.Println("not ready", err)
			os.Exit(1)
		}
		r.Body.Close()
	default:
		os.Exit(2)
	}
}

func post(path, token string, body any) (int, []byte, error) {
	b, _ := json.Marshal(body)
	req, _ := http.NewRequest("POST", api+path, bytes.NewReader(b))
	req.Header.Set("Content-Type", "application/json")
	if token != "" {
		req.Header.Set("Authorization", "Bearer "+token)
	}
	r, err := httpc.Do(req)
	if err != nil {
		return 0, nil, err
	}
	defer r.Body.Close()
	out, _ := io.ReadAll(r.Body)
	return r.StatusCode, out, nil
}

func short(b []byte) string {
	s := strings.TrimSpace(string(b))
	return s[:min(300, len(s))]
}

func initStore() int {
	end := time.Now().Add(280 * time.Second)
	var token string
	for time.Now().Before(end) {
		st, b, err := post("/api/user/tokens", "", map[string]string{"email": "admin@example.com", "password": "Passw0rd123"})
		var m struct {
			Data struct {
				AccessToken string `json:"accessToken"`
			} `json:"data"`
		}
		json.Unmarshal(b, &m)
		if st == 200 && m.Data.AccessToken != "" {
			token = m.Data.AccessToken
			break
		}
		fmt.Println("init: token", st, err, short(b))
		time.Sleep(3 * time.Second)
	}
	if token == "" {
		return 1
	}
	product := map[string]any{
		"name": "Limited " + sku, "sku": sku, "price": 0, "qty": stock, "manage_stock": 1,
		"stock_availability": 1, "status": 1, "visibility": 1, "url_key": strings.ToLower(sku),
		"group_id": 1, "weight": 0, "no_shipping_required": true,
	}
	for i := 0; i < 10; i++ {
		st, b, err := post("/api/products", token, product)
		if st == 200 || st == 201 || strings.Contains(string(b), "already") {
			return 0
		}
		fmt.Println("init: product", st, err, short(b))
		time.Sleep(3 * time.Second)
	}
	return 1
}

// dashed: the cart API answers a cart id without dashes, and the checkout wants the uuid.
func dashed(id string) string {
	if len(id) != 32 {
		return id
	}
	return id[0:8] + "-" + id[8:12] + "-" + id[12:16] + "-" + id[16:20] + "-" + id[20:]
}

func buy(id string, n int) int {
	type buyer struct {
		key, email, cart string
	}
	var bs []buyer
	for k := 1; k <= n; k++ {
		key := fmt.Sprintf("o%s.%d", id, k)
		email := fmt.Sprintf("%s@example.com", strings.ReplaceAll(key, ".", "-"))
		st, b, err := post("/api/carts", "", map[string]any{"customer_email": email, "items": []map[string]any{{"sku": sku, "qty": 1}}})
		var m struct {
			Data struct {
				CartID string `json:"cartId"`
			} `json:"data"`
		}
		json.Unmarshal(b, &m)
		if st != 200 || m.Data.CartID == "" {
			// no cart: the store refused the item (out of stock) or did not answer; no order
			fmt.Println("cart", key, st, err, short(b))
			continue
		}
		bs = append(bs, buyer{key, email, dashed(m.Data.CartID)})
	}
	// all checkouts at once
	var wg sync.WaitGroup
	gate := make(chan struct{})
	res := make([]string, len(bs))
	for i, b := range bs {
		wg.Add(1)
		go func(i int, b buyer) {
			defer wg.Done()
			<-gate
			st, body, err := post("/api/carts/"+b.cart+"/checkout", "", map[string]any{
				"cart_id": b.cart, "customer": map[string]string{"email": b.email}, "paymentMethod": "zero_checkout"})
			var m struct {
				Data struct {
					OrderNumber string `json:"order_number"`
				} `json:"data"`
			}
			json.Unmarshal(body, &m)
			switch {
			case st == 200 && m.Data.OrderNumber != "":
				record(journal, b.key, "ack", m.Data.OrderNumber)
				event("evershop.order_acked")
			case st >= 400 && st < 500, st == 500 && strings.Contains(string(body), "validation failed"):
				record(journal, b.key, "failed", "")
				res[i] = fmt.Sprintf("%s %d %s", b.key, st, short(body))
			default:
				record(journal, b.key, "unknown", "")
				res[i] = fmt.Sprintf("%s %d %v %s", b.key, st, err, short(body))
			}
		}(i, b)
	}
	close(gate)
	wg.Wait()
	for _, r := range res {
		if r != "" {
			fmt.Println("checkout", r)
		}
	}
	return 0
}

func check() int {
	ids, oc, sid := outcomes(journal)
	var acked []string
	nUnknown := 0
	for _, id := range ids {
		switch oc[id] {
		case "ack":
			acked = append(acked, id+"="+sid[id])
		case "unknown":
			nUnknown++
		}
	}
	fmt.Printf("%d orders of %s acknowledged (%d unknown), %d in stock at the start\n", len(acked), sku, nUnknown, stock)
	if len(acked) > stock {
		fmt.Printf("the store sold more than it had: %d orders acknowledged for %d in stock: %s\n", len(acked), stock, strings.Join(acked, ", "))
		return 1
	}
	return 0
}
