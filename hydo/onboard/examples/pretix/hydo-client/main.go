// pxc: the test client of the Pretix example, for hydo's workload. It talks to Pretix's REST API
// with a team API token that `pxc init` inserts into the database (the web UI makes one by hand).
//
//	pxc init         wait for Pretix's migrations, insert the organizer "hydo", a team with every
//	                 permission and its API token, then make the event e1, the item "Ticket" and the
//	                 quota "q" (PXC_QUOTA tickets) through the API
//	pxc order <id>   create one order of one ticket with the header X-Idempotency-Key: k<id>, and
//	                 retry it with the same key as Pretix's API documentation says (on no answer,
//	                 409, 429, 5xx) until PXC_ORDER_DEADLINE seconds pass
//	pxc check        the final check: the quota is never oversold, every acknowledged order exists
//	                 exactly once, no key made two orders, and no key stays locked (409 "Concurrent
//	                 request with idempotency key") after the faults
//	pxc ready        exit 0 when Pretix answers its API
package main

import (
	"bytes"
	"database/sql"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"os"
	"sort"
	"strings"
	"time"

	_ "github.com/lib/pq"
)

var (
	api      = envDef("PXC_API", "http://pretix:80")
	dsn      = envDef("PXC_DSN", "postgres://pretix:pretix@postgres:5432/pretix?sslmode=disable")
	token    = "hydopretixtoken0123456789abcdefghijklmnopqrstuvwxyz0123456789ab"
	dir      = envDef("PXC_DIR", "/data/pxc")
	journal  = dir + "/outcomes"
	idsFile  = dir + "/ids-" + envDef("PXC_EVENT", "e1")
	quota    = atoiDef(os.Getenv("PXC_QUOTA"), 25)
	deadline = atoiDef(os.Getenv("PXC_ORDER_DEADLINE"), 50)
	httpc    = &http.Client{Timeout: time.Duration(atoiDef(os.Getenv("PXC_HTTP_TIMEOUT"), 15)) * time.Second}
	evSlug   = envDef("PXC_EVENT", "e1")
	evPath   = "/api/v1/organizers/hydo/events/" + evSlug
)

func main() {
	if len(os.Args) < 2 {
		fmt.Fprintln(os.Stderr, "usage: pxc init | order <id> | check | ready | keys")
		os.Exit(2)
	}
	switch os.Args[1] {
	case "init":
		os.Exit(initPretix())
	case "order":
		os.Exit(order(os.Args[2]))
	case "check":
		os.Exit(check())
	case "keys":
		os.Exit(keys())
	case "ready":
		st, _, err := call("GET", "/api/v1/", nil, "")
		if st == 0 || st >= 500 {
			fmt.Println("not ready", st, err)
			os.Exit(1)
		}
	default:
		os.Exit(2)
	}
}

func call(method, path string, body any, key string) (int, []byte, error) {
	var rd io.Reader
	if body != nil {
		b, _ := json.Marshal(body)
		rd = bytes.NewReader(b)
	}
	req, _ := http.NewRequest(method, api+path, rd)
	req.Header.Set("Authorization", "Token "+token)
	req.Header.Set("Content-Type", "application/json")
	if key != "" {
		req.Header.Set("X-Idempotency-Key", key)
	}
	r, err := httpc.Do(req)
	if err != nil {
		return 0, nil, err
	}
	defer r.Body.Close()
	b, _ := io.ReadAll(r.Body)
	return r.StatusCode, b, nil
}

func short(b []byte) string {
	s := strings.TrimSpace(string(b))
	return s[:min(300, len(s))]
}

// insertRow inserts one row and fills every other NOT NULL column without a default with its
// type's zero value (Django keeps defaults in Python, not in the schema).
func insertRow(db *sql.DB, table string, vals map[string]any) (int, error) {
	rows, err := db.Query(`SELECT column_name, data_type, is_nullable, coalesce(column_default, '') FROM information_schema.columns WHERE table_name = $1`, table)
	if err != nil {
		return 0, err
	}
	defer rows.Close()
	var cols []string
	var args []any
	for rows.Next() {
		var name, typ, nullable, def string
		if err := rows.Scan(&name, &typ, &nullable, &def); err != nil {
			return 0, err
		}
		if v, ok := vals[name]; ok {
			cols = append(cols, name)
			args = append(args, v)
			continue
		}
		if nullable == "YES" || def != "" || name == "id" {
			continue
		}
		var z any
		switch {
		case typ == "boolean":
			z = false
		case strings.Contains(typ, "int") || typ == "numeric" || typ == "double precision" || typ == "real":
			z = 0
		case strings.HasPrefix(typ, "json"):
			z = "{}"
		case strings.HasPrefix(typ, "timestamp") || typ == "date":
			z = time.Now().UTC()
		case typ == "uuid":
			z = "00000000-0000-4000-8000-000000000001"
		default:
			z = ""
		}
		cols = append(cols, name)
		args = append(args, z)
	}
	if len(cols) == 0 {
		return 0, fmt.Errorf("no columns of %s", table)
	}
	var ph []string
	for i := range cols {
		ph = append(ph, fmt.Sprintf("$%d", i+1))
	}
	q := fmt.Sprintf("INSERT INTO %s (%s) VALUES (%s) RETURNING id", table, strings.Join(cols, ", "), strings.Join(ph, ", "))
	var id int
	err = db.QueryRow(q, args...).Scan(&id)
	return id, err
}

func initPretix() int {
	end := time.Now().Add(280 * time.Second)
	for {
		if time.Now().After(end) {
			fmt.Println("no token in time")
			return 1
		}
		err := func() error {
			db, err := sql.Open("postgres", dsn)
			if err != nil {
				return err
			}
			defer db.Close()
			var n int
			if err := db.QueryRow(`SELECT count(*) FROM pretixbase_teamapitoken WHERE token = $1`, token).Scan(&n); err != nil {
				return err
			}
			if n > 0 {
				return nil
			}
			var oid int
			if err := db.QueryRow(`SELECT id FROM pretixbase_organizer WHERE slug = 'hydo'`).Scan(&oid); err != nil {
				if oid, err = insertRow(db, "pretixbase_organizer", map[string]any{"slug": "hydo", "name": "hydo"}); err != nil {
					return fmt.Errorf("organizer: %w", err)
				}
			}
			// the "web" sales channel that Organizer.create_default_sales_channels makes (the
			// order API looks it up)
			var nsc int
			if err := db.QueryRow(`SELECT count(*) FROM pretixbase_saleschannel WHERE organizer_id = $1 AND identifier = 'web'`, oid).Scan(&nsc); err != nil {
				return err
			}
			if nsc == 0 {
				if _, err := insertRow(db, "pretixbase_saleschannel", map[string]any{"organizer_id": oid, "identifier": "web", "type": "web",
					"label": `{"en": "Online shop"}`, "position": 0}); err != nil {
					return fmt.Errorf("sales channel: %w", err)
				}
			}
			tid, err := insertRow(db, "pretixbase_team", map[string]any{"organizer_id": oid, "name": "api",
				"all_events": true, "all_event_permissions": true, "all_organizer_permissions": true})
			if err != nil {
				return fmt.Errorf("team: %w", err)
			}
			_, err = insertRow(db, "pretixbase_teamapitoken", map[string]any{"team_id": tid, "name": "hydo", "active": true, "token": token})
			return err
		}()
		if err == nil {
			fmt.Println("token ready")
			break
		}
		fmt.Println("token:", err)
		time.Sleep(3 * time.Second)
	}
	for {
		st, b, err := call("GET", "/api/v1/organizers/", nil, "")
		if st == 200 {
			break
		}
		if time.Now().After(end) {
			fmt.Println("api:", st, err, short(b))
			return 1
		}
		time.Sleep(2 * time.Second)
	}
	post := func(path string, body map[string]any) (int, int) {
		st, b, err := call("POST", path, body, "")
		var m struct {
			ID int `json:"id"`
		}
		json.Unmarshal(b, &m)
		fmt.Println("POST", path, st, err, short(b))
		return st, m.ID
	}
	if st, _, _ := call("GET", evPath+"/", nil, ""); st != 200 {
		post("/api/v1/organizers/hydo/events/", map[string]any{"name": map[string]string{"en": "hydo"}, "slug": evSlug, "currency": "EUR",
			"date_from": "2027-06-01T10:00:00Z", "live": false, "has_subevents": false})
	}
	_, item := post(evPath+"/items/", map[string]any{"name": map[string]string{"en": "Ticket"}, "default_price": "0.00", "admission": true, "active": true})
	_, q := post(evPath+"/quotas/", map[string]any{"name": "q", "size": quota, "items": []int{item}, "variations": []int{}})
	if item == 0 || q == 0 {
		return 1
	}
	appendSynced(idsFile, fmt.Sprintf("%d %d", item, q))
	return 0
}

func ids() (int, int) {
	var i, q int
	for _, l := range readLines(idsFile) {
		fmt.Sscanf(l, "%d %d", &i, &q)
	}
	return i, q
}

func email(id string) string { return "o" + id + "@hydo.test" }

// order: one order of one ticket. The first answer that is not one of the documented "retry"
// answers decides; an order still without one at the deadline is unknown.
func order(id string) int {
	item, _ := ids()
	key := "k" + id
	body := map[string]any{"email": email(id), "locale": "en", "sales_channel": "web", "payment_provider": "free",
		"positions": []map[string]any{{"item": item, "attendee_name": "a" + id}}}
	end := time.Now().Add(time.Duration(deadline) * time.Second)
	tries, locked := 0, 0
	last := ""
	for {
		tries++
		st, b, err := call("POST", evPath+"/orders/", body, key)
		s := short(b)
		switch {
		case st == 201:
			var m struct {
				Code string `json:"code"`
			}
			json.Unmarshal(b, &m)
			record(journal, id, "ack", m.Code)
			event("pretix.order_acked")
			fmt.Println("order", id, "code", m.Code, "tries", tries)
			return 0
		case st == 400:
			// sold out (quota) or a refused order: Pretix made no order
			record(journal, id, "failed", "")
			if strings.Contains(s, "quota") {
				event("pretix.sold_out")
			}
			fmt.Println("order", id, st, s)
			return 1
		case st == 409 && strings.Contains(s, "Concurrent request with idempotency key"):
			locked++
		}
		last = fmt.Sprintf("%d %v %s", st, err, s)
		if time.Now().After(end) {
			break
		}
		if st == 409 || st == 429 {
			time.Sleep(5 * time.Second) // Retry-After: 5
		} else {
			time.Sleep(time.Second)
		}
	}
	record(journal, id, "unknown", "")
	fmt.Printf("order %s: no answer after %d tries (%d answered 409 'Concurrent request with idempotency key'), last: %s\n", id, tries, locked, last)
	return 1
}

type pos struct {
	Item int `json:"item"`
}

type ord struct {
	Code      string `json:"code"`
	Status    string `json:"status"`
	Email     string `json:"email"`
	Positions []pos  `json:"positions"`
}

func allOrders() ([]ord, error) {
	var out []ord
	for page := 1; page < 200; page++ {
		st, b, err := call("GET", fmt.Sprintf("%s/orders/?page=%d", evPath, page), nil, "")
		if st != 200 {
			return nil, fmt.Errorf("orders page %d: %d %v %s", page, st, err, short(b))
		}
		var r struct {
			Next    *string `json:"next"`
			Results []ord   `json:"results"`
		}
		if err := json.Unmarshal(b, &r); err != nil {
			return nil, err
		}
		out = append(out, r.Results...)
		if r.Next == nil {
			break
		}
	}
	return out, nil
}

// keyState asks Pretix about one idempotency key (GET /api/v1/idempotency_query).
func keyState(key string) (int, string) {
	st, b, err := call("GET", "/api/v1/idempotency_query?key="+key, nil, "")
	if err != nil {
		return 0, err.Error()
	}
	return st, short(b)
}

// keys prints the idempotency keys that the database holds locked.
func keys() int {
	db, err := sql.Open("postgres", dsn)
	if err != nil {
		fmt.Println(err)
		return 1
	}
	defer db.Close()
	rows, err := db.Query(`SELECT idempotency_key, request_path, created, locked FROM pretixapi_apicall WHERE locked IS NOT NULL ORDER BY created`)
	if err != nil {
		fmt.Println("apicall:", err)
		return 1
	}
	defer rows.Close()
	for rows.Next() {
		var k, p string
		var c, l time.Time
		rows.Scan(&k, &p, &c, &l)
		fmt.Printf("locked key %s %s created %s locked %s\n", k, p, c.Format(time.RFC3339Nano), l.Format(time.RFC3339Nano))
	}
	return 0
}

func check() int {
	item, qid := ids()
	var orders []ord
	end := time.Now().Add(120 * time.Second)
	for {
		var err error
		if orders, err = allOrders(); err == nil {
			break
		}
		if time.Now().After(end) {
			fmt.Println("no answer:", err)
			return 2
		}
		time.Sleep(2 * time.Second)
	}
	bad := 0
	sold := 0
	byEmail := map[string][]string{}
	for _, o := range orders {
		byEmail[o.Email] = append(byEmail[o.Email], o.Code+"/"+o.Status)
		if o.Status == "c" {
			continue
		}
		for _, p := range o.Positions {
			if p.Item == item {
				sold++
			}
		}
	}
	if st, b, _ := call("GET", fmt.Sprintf("%s/quotas/%d/availability/", evPath, qid), nil, ""); st == 200 {
		fmt.Println("quota availability:", short(b))
	}
	// the quota's size as Pretix holds it (pxc init sets it from PXC_QUOTA)
	if st, b, _ := call("GET", fmt.Sprintf("%s/quotas/%d/", evPath, qid), nil, ""); st == 200 {
		var q struct {
			Size int `json:"size"`
		}
		if json.Unmarshal(b, &q) == nil && q.Size > 0 {
			quota = q.Size
		}
	}
	if sold > quota {
		bad++
		fmt.Printf("the quota of %d tickets is oversold: %d tickets in orders that are not canceled\n", quota, sold)
	}
	idl, oc, codes := outcomes(journal)
	acked, lost, dup := 0, []string{}, []string{}
	for _, id := range idl {
		n := len(byEmail[email(id)])
		if n > 1 {
			dup = append(dup, fmt.Sprintf("%s (%s)", id, strings.Join(byEmail[email(id)], " ")))
		}
		if oc[id] == "ack" {
			acked++
			if n == 0 {
				lost = append(lost, id+" ("+codes[id]+")")
			}
		}
	}
	if len(lost) > 0 {
		bad++
		fmt.Printf("acknowledged orders missing: %s\n", strings.Join(lost, " "))
	}
	if len(dup) > 0 {
		bad++
		fmt.Printf("one idempotency key, several orders: %s\n", strings.Join(dup, ", "))
	}
	// Every key that the client could not settle: Pretix must answer it again once the faults
	// are over (a stored answer, or no record). A key that stays locked blocks its order for 24 h.
	var stuck []string
	kend := time.Now().Add(75 * time.Second)
	for _, id := range idl {
		if oc[id] == "ack" || oc[id] == "failed" {
			continue
		}
		key := "k" + id
		var st int
		var s string
		for {
			st, s = keyState(key)
			if st != 409 && st != 0 && st < 500 {
				break
			}
			if time.Now().After(kend) {
				break
			}
			time.Sleep(5 * time.Second)
		}
		fmt.Printf("key %s (order %s, %d orders): %d %s\n", key, id, len(byEmail[email(id)]), st, s)
		if st == 409 {
			stuck = append(stuck, fmt.Sprintf("%s (%d orders)", key, len(byEmail[email(id)])))
		}
	}
	if len(stuck) > 0 {
		bad++
		keys()
		fmt.Printf("idempotency keys still locked after the faults (every retry answers 409 for 24 h): %s\n", strings.Join(stuck, ", "))
	}
	sort.Strings(dup)
	fmt.Printf("%d acknowledged orders, %d orders, %d tickets sold of %d, %d lost, %d keys with several orders, %d locked keys\n",
		acked, len(orders), sold, quota, len(lost), len(dup), len(stuck))
	if bad > 0 {
		return 1
	}
	return 0
}
