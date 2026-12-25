// kmc: the test client of the Kimai example, for hydo's workload. It talks to Kimai's REST API
// with an API token of the admin (Bearer), which `kmc init` inserts into kimai2_access_token.
//
//	kmc init         wait for Kimai, insert the token, make one customer, project and activity
//	kmc start <id>   start a timer for the admin (POST /api/timesheets without an end); its
//	                 description is <id>
//	kmc check        the final check: at most timesheet.active_entries.hard_limit (1) timers run,
//	                 and every acknowledged start is a timesheet (exit 100 when either fails)
//	kmc ready        exit 0 when Kimai serves its login page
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

	_ "github.com/go-sql-driver/mysql"
)

var (
	api     = envDef("KMC_API", "http://kimai:8001")
	dsn     = envDef("KMC_DSN", "kimaiuser:kimaipassword@tcp(sqldb:3306)/kimai")
	token   = "hydo-kimai-token-0123456789abcdef0123456789"
	dir     = envDef("KMC_DIR", "/data/kmc")
	journal = dir + "/outcomes"
	idsFile = dir + "/ids"
	httpc   = &http.Client{Timeout: 15 * time.Second}
)

func main() {
	if len(os.Args) < 2 {
		fmt.Fprintln(os.Stderr, "usage: kmc init | start <id> | check | ready")
		os.Exit(2)
	}
	switch os.Args[1] {
	case "init":
		os.Exit(initKimai())
	case "start":
		os.Exit(start(os.Args[2]))
	case "check":
		os.Exit(check())
	case "ready":
		// the login page: Kimai serves it once its migrations ran (no token before kmc init)
		r, err := httpc.Get(api + "/en/login")
		st := 0
		if err == nil {
			st = r.StatusCode
			r.Body.Close()
		}
		if st != 200 {
			fmt.Println("not ready", st, err)
			os.Exit(1)
		}
	default:
		os.Exit(2)
	}
}

func call(method, path string, body any) (int, []byte, error) {
	var rd io.Reader
	if body != nil {
		b, _ := json.Marshal(body)
		rd = bytes.NewReader(b)
	}
	req, _ := http.NewRequest(method, api+path, rd)
	req.Header.Set("Authorization", "Bearer "+token)
	req.Header.Set("Content-Type", "application/json")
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

func initKimai() int {
	deadline := time.Now().Add(280 * time.Second)
	// The token: Kimai creates the admin (ADMINMAIL) at its first start, after its migrations.
	for {
		if time.Now().After(deadline) {
			fmt.Println("no admin user in time")
			return 1
		}
		db, err := sql.Open("mysql", dsn)
		if err == nil {
			var uid int
			err = db.QueryRow("SELECT id FROM kimai2_users WHERE email = 'admin@kimai.local'").Scan(&uid)
			if err == nil {
				_, err = db.Exec("INSERT IGNORE INTO kimai2_access_token (user_id, token, name) VALUES (?, ?, 'hydo')", uid, token)
			}
			db.Close()
			if err == nil {
				fmt.Println("token for user", uid)
				break
			}
		}
		fmt.Println("token:", err)
		time.Sleep(3 * time.Second)
	}
	for {
		st, b, err := call("GET", "/api/users/me", nil)
		if st == 200 {
			break
		}
		if time.Now().After(deadline) {
			fmt.Println("api:", st, err, short(b))
			return 1
		}
		time.Sleep(2 * time.Second)
	}
	create := func(path string, body map[string]any) int {
		st, b, err := call("POST", path, body)
		var m struct {
			ID int `json:"id"`
		}
		json.Unmarshal(b, &m)
		fmt.Println("POST", path, st, err, short(b))
		return m.ID
	}
	cid := create("/api/customers", map[string]any{"name": "c1", "country": "DE", "currency": "EUR", "timezone": "UTC", "visible": true, "billable": true})
	pid := create("/api/projects", map[string]any{"name": "p1", "customer": cid, "visible": true, "billable": true})
	aid := create("/api/activities", map[string]any{"name": "a1", "project": pid, "visible": true, "billable": true})
	if cid == 0 || pid == 0 || aid == 0 {
		return 1
	}
	appendSynced(idsFile, fmt.Sprintf("%d %d", pid, aid))
	st, b, _ := call("GET", "/api/config/timesheet", nil)
	fmt.Println("config", st, short(b))
	return 0
}

func ids() (int, int) {
	var p, a int
	for _, l := range readLines(idsFile) {
		fmt.Sscanf(l, "%d %d", &p, &a)
	}
	return p, a
}

// start: one timer start. The answer's id is the timesheet's; a start without an answer may
// have made one.
func start(id string) int {
	p, a := ids()
	begin := time.Now().UTC().Format("2006-01-02T15:04:05")
	st, b, err := call("POST", "/api/timesheets", map[string]any{"begin": begin, "project": p, "activity": a, "description": id})
	switch {
	case st == 200 || st == 201:
		var m struct {
			ID int `json:"id"`
		}
		json.Unmarshal(b, &m)
		record(journal, id, "ack", fmt.Sprint(m.ID))
		event("kimai.start_acked")
		return 0
	case st >= 400 && st < 500:
		record(journal, id, "failed", "")
		fmt.Println("start", id, st, short(b))
		return 1
	default:
		record(journal, id, "unknown", "")
		fmt.Println("start", id, st, err, short(b))
		return 1
	}
}

type ts struct {
	ID          int     `json:"id"`
	Description string  `json:"description"`
	Begin       string  `json:"begin"`
	End         *string `json:"end"`
}

func check() int {
	limit := 1
	if st, b, _ := call("GET", "/api/config/timesheet", nil); st == 200 {
		var c struct {
			Limit int `json:"activeEntriesHardLimit"`
		}
		if json.Unmarshal(b, &c) == nil && c.Limit > 0 {
			limit = c.Limit
		}
	}
	var active []ts
	var all []ts
	deadline := time.Now().Add(150 * time.Second)
	for {
		st, b, err := call("GET", "/api/timesheets/active", nil)
		st2, b2, err2 := call("GET", "/api/timesheets?size=5000&full=false&orderBy=id", nil)
		if st == 200 && st2 == 200 && json.Unmarshal(b, &active) == nil && json.Unmarshal(b2, &all) == nil {
			break
		}
		if time.Now().After(deadline) {
			fmt.Println("no answer:", st, err, short(b), st2, err2)
			return 1
		}
		time.Sleep(2 * time.Second)
	}
	bad := 0
	if len(active) > limit {
		bad++
		var s []string
		for _, t := range active {
			s = append(s, fmt.Sprintf("%d (%s, begin %s)", t.ID, t.Description, t.Begin))
		}
		sort.Strings(s)
		fmt.Printf("%d timers run for the admin, the hard limit is %d: %s\n", len(active), limit, strings.Join(s, ", "))
	}
	have := map[string]bool{}
	for _, t := range all {
		have[t.Description] = true
	}
	idl, oc, _ := outcomes(journal)
	n, lost := 0, []string{}
	for _, id := range idl {
		if oc[id] != "ack" {
			continue
		}
		n++
		if !have[id] {
			lost = append(lost, id)
		}
	}
	if len(lost) > 0 {
		bad++
		fmt.Printf("%d of %d acknowledged starts have no timesheet: %s\n", len(lost), n, strings.Join(lost, " "))
	}
	fmt.Printf("%d acknowledged starts, %d timesheets, %d running (limit %d)\n", n, len(all), len(active), limit)
	if bad > 0 {
		return 100
	}
	return 0
}
