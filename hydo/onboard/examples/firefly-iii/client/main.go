// ffc is the test client of the Firefly III example: the workload's transfers, the read-back and
// the checks. It speaks Firefly III's JSON API with a personal access token, as a script of a
// Firefly III user does, and reads the ledger's rows through MariaDB's own client in the db
// service (hydo-oci).
//
//	ffc ready               Firefly III answers GET /health
//	ffc init                the first user (the page /register), its personal access token and
//	                        two asset accounts with an opening balance of 1000.00 each
//	ffc op transfer         one transfer between the two accounts, and in some commands an edit
//	                        of its amount or its delete (the composer's HYDO_*)
//	ffc readback            the final: of the messages check: each write's effect, read back
//	ffc check ledger        every journal has two legs that sum to zero, and the two accounts'
//	                        balances sum to 2000.00 (transfers move money, they do not make it)
//	ffc check serves        Firefly III takes a transfer and shows it
//
// Keys and values. A transfer is the register t<n> (n is the command that made it). Its
// description is "hydo-<seed>-t<n>", and its value is its amount in cents, a<cents>. The
// history w (a messages check) has one id per write, <letter>.<key>.<seq>.<value>:
//
//	create  p  POST /api/v1/transactions (value a<cents>)
//	edit    e  PUT /api/v1/transactions/<group> with a new amount (value a<cents>)
//	delete  x  DELETE /api/v1/transactions/<group> (value x)
//
// Outcomes ($HYDO_ACKED, $HYDO_OUTCOMES "<id> ack|failed|unknown"): a 2xx answer acknowledges; a
// 4xx answer fails; a closed connection, a timeout and a 5xx answer are unknown. A key whose
// write ended unknown takes no further writes.
package main

import (
	"bytes"
	"encoding/json"
	"fmt"
	"io"
	"math"
	"net/http"
	"net/http/cookiejar"
	"net/url"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"sort"
	"strconv"
	"strings"
	"time"
)

const (
	host     = "10.89.0.11:8080"
	keyDir   = "/data/ffc"
	email    = "hydo@example.com"
	password = "Hydo-firefly-pass-2026!"
	dbUser   = "firefly"
	dbPass   = "secret_firefly_password"
	dbName   = "firefly"
	date     = "2026-12-17"
)

func desc(key string) string { return fmt.Sprintf("hydo-%d-%s", seed(), key) }

func conf(name string) string {
	l := readLines(filepath.Join(keyDir, name))
	if len(l) == 0 {
		return ""
	}
	return l[len(l)-1]
}

func cents(c int) string { return fmt.Sprintf("%d.%02d", c/100, c%100) }

// ---- HTTP ----

type answer struct {
	code int
	body []byte
	err  error
}

func (a answer) obj() map[string]any {
	var m map[string]any
	json.Unmarshal(a.body, &m)
	return m
}

func (a answer) text() string {
	s := strings.TrimSpace(string(a.body))
	if len(s) > 300 {
		s = s[:300] + "..."
	}
	return s
}

// outcome: 2xx acknowledges, 4xx fails, anything else (no answer, 5xx) is unknown.
func (a answer) outcome() (string, string) {
	switch {
	case a.err != nil:
		return "unknown", a.err.Error()
	case a.code >= 200 && a.code < 300:
		return "ack", ""
	case a.code >= 400 && a.code < 500:
		return "failed", fmt.Sprintf("%d %s", a.code, a.text())
	}
	return "unknown", fmt.Sprintf("%d %s", a.code, a.text())
}

func api(method, path string, body any, timeout time.Duration) answer {
	a := api1(method, path, body, timeout)
	if a.err == nil && a.code == 401 && conf("accounts") != "" {
		// a token whose time of issue lies ahead of the clock (after a step back) is refused;
		// a refused request had no effect, so sign in again, make a new token, and send it once more
		if err := newToken(false); err == nil {
			a = api1(method, path, body, timeout)
		} else {
			fmt.Fprintln(os.Stderr, "ffc: a new token:", err)
		}
	}
	return a
}

func api1(method, path string, body any, timeout time.Duration) answer {
	var rd io.Reader
	if body != nil {
		b, _ := json.Marshal(body)
		rd = bytes.NewReader(b)
	}
	req, err := http.NewRequest(method, "http://"+host+path, rd)
	if err != nil {
		return answer{err: err}
	}
	req.Header.Set("Authorization", "Bearer "+conf("token"))
	req.Header.Set("Accept", "application/json")
	if body != nil {
		req.Header.Set("Content-Type", "application/json")
	}
	c := &http.Client{Timeout: timeout}
	resp, err := c.Do(req)
	if err != nil {
		return answer{err: err}
	}
	defer resp.Body.Close()
	b, err := io.ReadAll(resp.Body)
	return answer{code: resp.StatusCode, body: b, err: err}
}

func ready() int {
	c := &http.Client{Timeout: 5 * time.Second}
	resp, err := c.Get("http://" + host + "/health")
	if err != nil {
		return 1
	}
	resp.Body.Close()
	if resp.StatusCode == 200 {
		return 0
	}
	return 1
}

// ---- init: the user, its token and the two accounts ----

// the CSRF token of a page: a form's hidden _token, or the layout's meta tag csrf-token
var tokenRe = regexp.MustCompile(`name="_token"\s+value="([^"]+)"|name="csrf-token"\s+content="([^"]+)"`)

func formToken(c *http.Client, path string) (string, error) {
	resp, err := c.Get("http://" + host + path)
	if err != nil {
		return "", err
	}
	defer resp.Body.Close()
	b, _ := io.ReadAll(resp.Body)
	m := tokenRe.FindSubmatch(b)
	if m == nil {
		return "", fmt.Errorf("GET %s: %d, no _token in the page", path, resp.StatusCode)
	}
	if len(m[1]) > 0 {
		return string(m[1]), nil
	}
	return string(m[2]), nil
}

// newToken signs in as a browser does (the page /register for the first user, /login later),
// opens the profile's OAuth page, as a user opens it: its first view makes the client of the
// personal access tokens, and it holds the CSRF token for the page's JSON request. Then it makes
// a personal access token there and keeps it.
func newToken(register bool) error {
	jar, _ := cookiejar.New(nil)
	c := &http.Client{Jar: jar, Timeout: 60 * time.Second,
		CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse }}
	page := "/login"
	f := url.Values{"email": {email}, "password": {password}}
	if register {
		page = "/register"
		f.Set("password_confirmation", password)
	}
	tok, err := formToken(c, page)
	if err != nil {
		return err
	}
	f.Set("_token", tok)
	resp, err := c.PostForm("http://"+host+page, f)
	if err != nil {
		return fmt.Errorf("POST %s: %v", page, err)
	}
	b, _ := io.ReadAll(resp.Body)
	resp.Body.Close()
	if resp.StatusCode != 302 || strings.Contains(resp.Header.Get("Location"), page) {
		s := strings.TrimSpace(string(b))
		return fmt.Errorf("POST %s: %d %s %s", page, resp.StatusCode, resp.Header.Get("Location"), s[:min(300, len(s))])
	}
	tok, err = formToken(c, "/profile/oauth")
	if err != nil {
		return err
	}
	req, _ := http.NewRequest("POST", "http://"+host+"/oauth/personal-access-tokens", strings.NewReader(`{"name":"hydo"}`))
	req.Header.Set("Content-Type", "application/json")
	req.Header.Set("Accept", "application/json")
	req.Header.Set("X-CSRF-TOKEN", tok)
	req.Header.Set("X-Requested-With", "XMLHttpRequest")
	resp, err = c.Do(req)
	if err != nil {
		return fmt.Errorf("token: %v", err)
	}
	b, _ = io.ReadAll(resp.Body)
	resp.Body.Close()
	var m map[string]any
	json.Unmarshal(b, &m)
	at, _ := m["accessToken"].(string)
	if at == "" {
		return fmt.Errorf("token: %d %s", resp.StatusCode, strings.TrimSpace(string(b)))
	}
	appendSynced(filepath.Join(keyDir, "token"), at)
	return nil
}

func initAll() int {
	os.MkdirAll(keyDir, 0o755)
	if conf("accounts") != "" {
		fmt.Println("ffc: init: done before")
		return 0
	}
	appendSynced(filepath.Join(keyDir, "seed"), os.Getenv("HYDO_SEED"))
	if conf("token") == "" {
		if err := newToken(true); err != nil {
			fmt.Println("ffc: init:", err)
			return 1
		}
	}
	var ids []string
	for _, name := range []string{"hydo-a", "hydo-b"} {
		a := api("POST", "/api/v1/accounts", map[string]any{
			"name": name, "type": "asset", "account_role": "defaultAsset", "currency_code": "EUR",
			"opening_balance": "1000.00", "opening_balance_date": date,
		}, 60*time.Second)
		d, _ := a.obj()["data"].(map[string]any)
		id, _ := d["id"].(string)
		if a.code != 200 || id == "" {
			fmt.Println("ffc: init: account", name+":", a.code, a.err, a.text())
			return 1
		}
		ids = append(ids, id)
	}
	appendSynced(filepath.Join(keyDir, "accounts"), strings.Join(ids, " "))
	fmt.Println("ffc: init: the user", email, "with the accounts", strings.Join(ids, " "))
	return 0
}

// ---- the workload ----

func accounts() []string { return strings.Fields(conf("accounts")) }

// groupJournal takes the group's id and its first journal's id from an answer of the API.
func groupJournal(a answer) (string, string) {
	d, _ := a.obj()["data"].(map[string]any)
	gid, _ := d["id"].(string)
	at, _ := d["attributes"].(map[string]any)
	ts, _ := at["transactions"].([]any)
	jid := ""
	if len(ts) > 0 {
		t, _ := ts[0].(map[string]any)
		jid, _ = t["transaction_journal_id"].(string)
	}
	return gid, jid
}

func opTransfer() int {
	r := rng()
	acc := accounts()
	if len(acc) != 2 {
		fmt.Fprintln(os.Stderr, "ffc: op transfer: no accounts (init did not run)")
		return 0
	}
	key := "t" + strconv.Itoa(cmdID())
	src, dst := acc[0], acc[1]
	if r.IntN(2) == 1 {
		src, dst = dst, src
	}
	c := 100 + r.IntN(9900)
	seq := 1
	o := op{"p", key, seq, "a" + strconv.Itoa(c)}
	begin(o)
	event("ff.create_sent") // the event of an aimed kill: A=ff.create_sent+<ms>:kill-now-app
	a := api("POST", "/api/v1/transactions", map[string]any{
		"error_if_duplicate_hash": false, "apply_rules": false, "fire_webhooks": false,
		"transactions": []any{map[string]any{
			"type": "transfer", "date": date, "amount": cents(c), "description": desc(key),
			"source_id": src, "destination_id": dst,
		}},
	}, 60*time.Second)
	oc, why := a.outcome()
	gid, jid := groupJournal(a)
	if oc == "ack" && (gid == "" || jid == "") {
		oc, why = "unknown", "a 2xx answer without the group: "+a.text()
	}
	if oc == "ack" {
		appendSynced(filepath.Join(keyDir, "ids"), key+" "+gid+" "+jid)
	}
	finish(o, oc, gid, why)
	if oc != "ack" {
		return 0
	}
	plan := r.IntN(6) // 0: delete; 1, 2: an edit of the amount; else the transfer only
	if plan > 2 {
		return 0
	}
	time.Sleep(time.Duration(200+r.IntN(800)) * time.Millisecond)
	seq++
	if plan == 0 {
		o := op{"x", key, seq, "x"}
		begin(o)
		event("ff.delete_sent")
		a := api("DELETE", "/api/v1/transactions/"+gid, nil, 60*time.Second)
		oc, why := a.outcome()
		finish(o, oc, gid, why)
		return 0
	}
	c = 100 + r.IntN(9900)
	o = op{"e", key, seq, "a" + strconv.Itoa(c)}
	begin(o)
	event("ff.edit_sent")
	a = api("PUT", "/api/v1/transactions/"+gid, map[string]any{
		"apply_rules": false, "fire_webhooks": false,
		"transactions": []any{map[string]any{"transaction_journal_id": jid, "amount": cents(c)}},
	}, 60*time.Second)
	oc, why = a.outcome()
	finish(o, oc, gid, why)
	return 0
}

// ---- the ledger's rows, through MariaDB's client in the db service ----

func sql(q string) ([][]string, error) {
	var out []byte
	var err error
	for i := 0; i < 20; i++ {
		// --skip-ssl: MariaDB's own certificate starts at the server's first start, and the
		// client refuses it ("not yet valid") after a step of the clock back
		cmd := exec.Command("hydo-oci", "db", "mariadb", "--skip-ssl", "-h", "127.0.0.1", "-u", dbUser, "-p"+dbPass,
			dbName, "-N", "-B", "-e", q)
		out, err = cmd.CombinedOutput()
		if err == nil {
			break
		}
		time.Sleep(3 * time.Second)
	}
	if err != nil {
		return nil, fmt.Errorf("mariadb: %v: %s", err, strings.TrimSpace(string(out)))
	}
	var rows [][]string
	for _, l := range strings.Split(string(out), "\n") {
		if l != "" {
			rows = append(rows, strings.Split(l, "\t"))
		}
	}
	return rows, nil
}

func waitServing(until time.Time) bool {
	for {
		if ready() == 0 {
			a := api("GET", "/api/v1/about", nil, 20*time.Second)
			if a.code == 200 {
				return true
			}
		}
		if time.Now().After(until) {
			return false
		}
		time.Sleep(3 * time.Second)
	}
}

// ---- the read-back ----

type journal struct {
	id, legs int
	amount   string // the positive leg's amount, in cents (a<cents>)
}

// journals reads the journals of this run that are not deleted, by description, with their
// legs that are not deleted.
func journals() (map[string][]journal, error) {
	rows, err := sql(fmt.Sprintf(`SELECT j.description, j.id, COUNT(t.id), COALESCE(MAX(t.amount), 0)
FROM transaction_journals j LEFT JOIN transactions t ON t.transaction_journal_id = j.id AND t.deleted_at IS NULL
WHERE j.deleted_at IS NULL AND j.description LIKE 'hydo-%d-%%' GROUP BY j.id`, seed()))
	if err != nil {
		return nil, err
	}
	out := map[string][]journal{}
	pre := fmt.Sprintf("hydo-%d-", seed())
	for _, r := range rows {
		if len(r) != 4 {
			continue
		}
		f, _ := strconv.ParseFloat(r[3], 64)
		out[strings.TrimPrefix(r[0], pre)] = append(out[strings.TrimPrefix(r[0], pre)],
			journal{atoiDef(r[1], 0), atoiDef(r[2], 0), "a" + strconv.Itoa(int(math.Round(f*100)))})
	}
	return out, nil
}

func readBack() int {
	by, oc := opsByKey()
	if !waitServing(time.Now().Add(300 * time.Second)) {
		fmt.Println("no read-back: Firefly III did not answer within 300 s of the heal")
		return 0
	}
	js, err := journals()
	if err != nil {
		fmt.Println("no read-back:", err)
		return 0
	}
	var keys []string
	for k := range by {
		keys = append(keys, k)
	}
	sort.Strings(keys)
	var ids, items []string
	odd := 0
	for _, k := range keys {
		v, copies := "x", len(js[k])
		switch {
		case copies == 1:
			v = js[k][0].amount
		case copies > 1:
			v = fmt.Sprintf("dup%d", copies)
			if odd++; odd <= 12 {
				fmt.Printf("%s: %d journals hold its description\n", k, copies)
			}
		}
		i, it, o := statusItems(k, by[k], oc, v, copies)
		ids, items = append(ids, i...), append(items, it...)
		if o != "" {
			if odd++; odd <= 12 {
				fmt.Println(o)
			}
		}
	}
	writeStatus(ids, items)
	fmt.Printf("read back %d writes of %d keys (%d journals of this run)\n", len(items), len(keys), len(js))
	return 0
}

// ---- the checks ----

func balance(id string) (float64, error) {
	// the balance at a date after every transfer: the transfers are dated 2026-12-17, and after
	// a step of the clock back the balance of "now" leaves them out
	a := api("GET", "/api/v1/accounts/"+id+"?date=2030-12-31", nil, 30*time.Second)
	if a.code != 200 {
		return 0, fmt.Errorf("GET /api/v1/accounts/%s: %d %v %s", id, a.code, a.err, a.text())
	}
	d, _ := a.obj()["data"].(map[string]any)
	at, _ := d["attributes"].(map[string]any)
	s, _ := at["current_balance"].(string)
	f, err := strconv.ParseFloat(s, 64)
	if err != nil {
		return 0, fmt.Errorf("account %s: current_balance %q", id, s)
	}
	return f, nil
}

func checkLedger() int {
	if !waitServing(time.Now().Add(300 * time.Second)) {
		fmt.Println("ffc: check ledger: Firefly III did not answer within 300 s of the heal")
		return 1
	}
	bad := 0
	// double entry: every journal that is not deleted has two legs that sum to zero
	rows, err := sql(`SELECT j.id, j.description, COUNT(t.id), COALESCE(SUM(t.amount), 0)
FROM transaction_journals j LEFT JOIN transactions t ON t.transaction_journal_id = j.id AND t.deleted_at IS NULL
WHERE j.deleted_at IS NULL GROUP BY j.id HAVING COUNT(t.id) <> 2 OR SUM(t.amount) <> 0`)
	if err != nil {
		fmt.Println("ffc: check ledger:", err)
		return 1
	}
	for _, r := range rows {
		if bad++; bad <= 12 {
			fmt.Printf("ffc: check ledger: journal %s (%s) has %s legs that sum to %s\n", r[0], r[1], r[2], r[3])
		}
	}
	// what a user sees: the two accounts' balances still hold the 2000.00 that they opened with
	acc := accounts()
	if len(acc) == 2 {
		a, err1 := balance(acc[0])
		b, err2 := balance(acc[1])
		switch {
		case err1 != nil || err2 != nil:
			fmt.Println("ffc: check ledger: the balances:", err1, err2)
			return 1
		case math.Abs(a+b-2000) > 0.004:
			bad++
			fmt.Printf("ffc: check ledger: the accounts hold %.2f and %.2f, together %.2f, not the 2000.00 that transfers between them keep\n", a, b, a+b)
		}
	}
	if bad > 0 {
		return 1
	}
	fmt.Println("ffc: check ledger: every journal balances, and the two accounts hold 2000.00")
	return 0
}

func checkServes() int {
	acc := accounts()
	if len(acc) != 2 {
		fmt.Println("ffc: check serves: no accounts")
		return 1
	}
	a := api("POST", "/api/v1/transactions", map[string]any{
		"error_if_duplicate_hash": false, "apply_rules": false, "fire_webhooks": false,
		"transactions": []any{map[string]any{
			"type": "transfer", "date": date, "amount": "1.00", "description": "hydo-serves",
			"source_id": acc[0], "destination_id": acc[1],
		}},
	}, 30*time.Second)
	gid, _ := groupJournal(a)
	if a.code != 200 || gid == "" {
		fmt.Println("ffc: check serves: create:", a.code, a.err, a.text())
		return 1
	}
	if g := api("GET", "/api/v1/transactions/"+gid, nil, 30*time.Second); g.code != 200 {
		fmt.Println("ffc: check serves: read:", g.code, g.err, g.text())
		return 1
	}
	if d := api("DELETE", "/api/v1/transactions/"+gid, nil, 30*time.Second); d.code != 204 {
		fmt.Println("ffc: check serves: delete:", d.code, d.err, d.text())
		return 1
	}
	return 0
}

func main() {
	if len(os.Args) < 2 {
		fmt.Fprintln(os.Stderr, "usage: ffc ready|init|op transfer|readback|check ledger|check serves")
		os.Exit(2)
	}
	var rc int
	switch strings.Join(os.Args[1:], " ") {
	case "ready":
		rc = ready()
	case "init":
		rc = initAll()
	case "op transfer":
		rc = opTransfer()
	case "readback":
		rc = readBack()
	case "check ledger":
		rc = checkLedger()
	case "check serves":
		rc = checkServes()
	default:
		rc = 2
	}
	os.Exit(rc)
}
