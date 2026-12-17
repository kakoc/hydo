// twc is the test client of the Twenty example: the workload's company records through Twenty's
// REST API, the read-back and the checks.
//
//	twc ready               Twenty answers GET /healthz
//	twc init                a user and its workspace, as the sign-up page makes them (GraphQL:
//	                        signUp, signUpInNewWorkspace, getAuthTokensFromLoginToken,
//	                        activateWorkspace, with the session cookie), and an API key with
//	                        the role Admin (createApiKey, generateApiKeyToken) in /data/twc
//	twc op company          one company: its create, one or two renames, and in one command of
//	                        four its delete (the composer's HYDO_* variables)
//	twc readback            the final: of the messages check: each write's effect, read back
//	twc check count         the API's totalCount of companies is the number of companies that it
//	                        lists, and that PostgreSQL holds
//	twc check serves        Twenty takes a new company and shows it
//	twc sql <query>         one psql query in the database (for a look by hand)
//
// The server listens on 10.89.0.11:3000, PostgreSQL on 10.89.0.13:5432.
//
// Keys and values. A company is the register c<n> (n is the command that made it). Its name is
// "hydo-<key>-<seed> v<k>": k is the seq of the write that set it. The history w (a messages check)
// has one id per write, <letter>.<key>.<seq>.<value>:
//
//	create  p  POST /rest/companies (value v1)
//	rename  e  PATCH /rest/companies/<id> (value v<seq>)
//	delete  x  DELETE /rest/companies/<id> (value x; Twenty keeps the record with deletedAt)
//
// Outcomes ($HYDO_ACKED, $HYDO_OUTCOMES "<id> ack|failed|unknown"): a 2xx acknowledges; a 4xx
// fails; every other answer, a timeout and no answer are unknown. A key whose write ended unknown
// takes no further writes.
package main

import (
	"bytes"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"net/http/cookiejar"
	"os"
	"os/exec"
	"path/filepath"
	"sort"
	"strconv"
	"strings"
	"time"
)

const (
	base     = "http://10.89.0.11:3000"
	keyDir   = "/data/twc"
	email    = "hydo@example.test"
	password = "Hydo-pass-1!"
	origin   = "http://localhost:3000"
)

// ---- HTTP ----

// jar keeps the session cookies of the sign-up (Twenty answers its sign-in mutations with a
// session cookie, not with tokens); init is one process, so the jar lives in memory.
var jar, _ = cookiejar.New(nil)

type answer struct {
	status int
	body   []byte
	err    error
}

func (a answer) obj() map[string]any {
	var m map[string]any
	json.Unmarshal(a.body, &m)
	return m
}

func (a answer) text() string {
	t := strings.TrimSpace(string(a.body))
	if len(t) > 400 {
		t = t[:400]
	}
	return fmt.Sprintf("%d %s", a.status, t)
}

func do(method, path, tok string, body any, timeout time.Duration) answer {
	var b []byte
	if body != nil {
		b, _ = json.Marshal(body)
	}
	req, err := http.NewRequest(method, base+path, bytes.NewReader(b))
	if err != nil {
		return answer{err: err}
	}
	req.Header.Set("Content-Type", "application/json")
	// Twenty sends and reads its session cookie only for a request that opts in, as its web
	// app's requests do (twenty-shared, SESSION_COOKIE_OPT_IN_HEADER_NAME)
	req.Header.Set("X-Twenty-Session-Cookie", "1")
	// a request with the session cookie must come from the server's own origin
	// (CookieSessionCsrfMiddleware, isRequestOriginAllowed: the request's base URL)
	req.Header.Set("Origin", base)
	if tok != "" {
		req.Header.Set("Authorization", "Bearer "+tok)
	}
	resp, err := (&http.Client{Timeout: timeout, Jar: jar}).Do(req)
	if err != nil {
		return answer{err: err}
	}
	defer resp.Body.Close()
	rb, err := io.ReadAll(resp.Body)
	if err != nil {
		return answer{status: resp.StatusCode, err: err}
	}
	return answer{status: resp.StatusCode, body: rb}
}

// path follows dotted names through decoded JSON.
func path(v any, p string) any {
	for _, k := range strings.Split(p, ".") {
		m, ok := v.(map[string]any)
		if !ok {
			return nil
		}
		v = m[k]
	}
	return v
}

func pstr(v any, p string) string {
	s, _ := path(v, p).(string)
	return s
}

// gql sends one GraphQL operation to /metadata, where Twenty serves its sign-up, sign-in and
// workspace mutations, and to /graphql (the workspace's records) when /metadata does not know
// the field.
func gql(tok, q string, vars map[string]any) (map[string]any, error) {
	var last string
	for _, ep := range []string{"/metadata", "/graphql"} {
		a := do("POST", ep, tok, map[string]any{"query": q, "variables": vars}, 120*time.Second)
		if a.err != nil {
			return nil, a.err
		}
		o := a.obj()
		if errs, ok := o["errors"].([]any); ok && len(errs) > 0 {
			last = a.text()
			if strings.Contains(last, "Cannot query field") || strings.Contains(last, "Unknown argument") {
				continue
			}
			return nil, fmt.Errorf("%s: %s", ep, last)
		}
		if a.status/100 != 2 {
			return nil, fmt.Errorf("%s: %s", ep, a.text())
		}
		d, _ := o["data"].(map[string]any)
		return d, nil
	}
	return nil, fmt.Errorf("graphql: %s", last)
}

// ---- the session ----

// apiKey is the workspace's API key that init made: the REST API takes it as a bearer token, and
// it outlives every clock step of a run (it expires in 2100).
func apiKey() string {
	l := readLines(filepath.Join(keyDir, "apikey"))
	if len(l) == 0 {
		return ""
	}
	return l[len(l)-1]
}

func call(method, p string, body any, timeout time.Duration) answer {
	return do(method, p, apiKey(), body, timeout)
}

// ---- init ----

func ready() int {
	a := do("GET", "/healthz", "", nil, 5*time.Second)
	if a.err == nil && a.status == 200 {
		return 0
	}
	return 1
}

func initAll() int {
	os.MkdirAll(keyDir, 0o755)
	if apiKey() != "" {
		fmt.Println("twc: init: done before")
		return 0
	}
	appendSynced(filepath.Join(keyDir, "seed"), os.Getenv("HYDO_SEED"))
	step := func(name, q string, vars map[string]any) map[string]any {
		d, err := gql("", q, vars)
		if err != nil {
			fmt.Printf("twc: init: %s: %v\n", name, err)
			return nil
		}
		return d
	}
	// the sign-up page's mutations (twenty-front, auth/graphql/mutations); each answer sets the
	// session cookie that the next one presents
	if step("signUp", `mutation($email: String!, $password: String!) { signUp(email: $email, password: $password) { __typename } }`,
		map[string]any{"email": email, "password": password}) == nil {
		return 1
	}
	d := step("signUpInNewWorkspace", `mutation { signUpInNewWorkspace(input: {displayName: "hydo"}) { loginToken { token } workspace { id } } }`, nil)
	if d == nil {
		return 1
	}
	lt := pstr(d, "signUpInNewWorkspace.loginToken.token")
	if step("getAuthTokensFromLoginToken", `mutation($t: String!, $origin: String!) { getAuthTokensFromLoginToken(loginToken: $t, origin: $origin) { __typename } }`,
		map[string]any{"t": lt, "origin": origin}) == nil {
		return 1
	}
	if _, err := gql("", `mutation { activateWorkspace(data: {displayName: "hydo"}) { id } }`, nil); err != nil {
		fmt.Println("twc: init: activateWorkspace (goes on):", err)
	}
	// an API key with the role Admin, as Settings > APIs makes it
	d = step("getRoles", `query { getRoles { id label } }`, nil)
	if d == nil {
		return 1
	}
	role := ""
	roles, _ := d["getRoles"].([]any)
	for _, r := range roles {
		if strings.EqualFold(pstr(r, "label"), "Admin") {
			role = pstr(r, "id")
		}
	}
	if role == "" {
		fmt.Println("twc: init: no role Admin:", d)
		return 1
	}
	const expires = "2100-01-01T00:00:00.000Z"
	d = step("createApiKey", `mutation($r: UUID!, $e: String!) { createApiKey(input: {name: "hydo", expiresAt: $e, roleId: $r}) { id } }`,
		map[string]any{"r": role, "e": expires})
	if d == nil {
		return 1
	}
	kid := pstr(d, "createApiKey.id")
	d = step("generateApiKeyToken", `mutation($k: UUID!, $e: String!) { generateApiKeyToken(apiKeyId: $k, expiresAt: $e) { token } }`,
		map[string]any{"k": kid, "e": expires})
	if d == nil {
		return 1
	}
	tok := pstr(d, "generateApiKeyToken.token")
	if tok == "" {
		fmt.Println("twc: init: no API key token:", d)
		return 1
	}
	appendSynced(filepath.Join(keyDir, "apikey"), tok)
	// the workspace's tables come with the activation; wait until the REST API lists companies
	until := time.Now().Add(300 * time.Second)
	for {
		a := call("GET", "/rest/companies?limit=1", nil, 30*time.Second)
		if a.err == nil && a.status == 200 {
			break
		}
		if time.Now().After(until) {
			fmt.Println("twc: init: GET /rest/companies:", a.err, a.text())
			return 1
		}
		time.Sleep(3 * time.Second)
	}
	fmt.Println("twc: init: the workspace hydo is active, with an API key")
	return 0
}

// ---- the workload ----

func outcome(a answer) (string, string) {
	switch {
	case a.err != nil:
		return "unknown", a.err.Error()
	case a.status >= 200 && a.status < 300:
		return "ack", ""
	case a.status >= 400 && a.status < 500 && a.status != 408 && a.status != 429:
		return "failed", a.text()
	}
	return "unknown", a.text()
}

func companyName(key string, version int) string {
	return fmt.Sprintf("hydo-%s-%d v%d", key, seed(), version)
}

func opCompany() int {
	r := rng()
	key := "c" + strconv.Itoa(cmdID())
	seq := 1
	o := op{"p", key, seq, "v1"}
	begin(o)
	a := call("POST", "/rest/companies", map[string]any{"name": companyName(key, seq)}, 60*time.Second)
	oc, why := outcome(a)
	id := pstr(a.obj(), "data.createCompany.id")
	if oc == "ack" && id == "" {
		oc, why = "unknown", "no id: "+a.text()
	}
	if oc == "ack" {
		appendSynced(filepath.Join(keyDir, "ids"), key+" "+id)
	}
	finish(o, oc, id, why)
	if oc != "ack" {
		return 0
	}
	for i := 0; i < 1+r.IntN(2); i++ {
		time.Sleep(time.Duration(200+r.IntN(800)) * time.Millisecond)
		seq++
		o := op{"e", key, seq, "v" + strconv.Itoa(seq)}
		begin(o)
		a := call("PATCH", "/rest/companies/"+id, map[string]any{"name": companyName(key, seq)}, 60*time.Second)
		oc, why := outcome(a)
		finish(o, oc, id, why)
		if oc != "ack" {
			return 0
		}
	}
	if r.IntN(4) == 0 {
		time.Sleep(time.Duration(200+r.IntN(800)) * time.Millisecond)
		seq++
		o := op{"x", key, seq, "x"}
		begin(o)
		a := call("DELETE", "/rest/companies/"+id, nil, 60*time.Second)
		oc, why := outcome(a)
		finish(o, oc, id, why)
	}
	return 0
}

// ---- PostgreSQL ----

func sql(q string) ([][]string, error) {
	var out []byte
	var err error
	for try := 0; try < 30; try++ {
		cmd := exec.Command("hydo-oci", "db", "psql", "-h", "127.0.0.1", "-U", "postgres", "-d", "default",
			"-At", "-F", "\t", "-v", "ON_ERROR_STOP=1", "-c", q)
		cmd.Env = append(os.Environ(), "PGPASSWORD=postgres")
		out, err = cmd.CombinedOutput()
		if err == nil {
			break
		}
		time.Sleep(5 * time.Second)
	}
	if err != nil {
		return nil, fmt.Errorf("psql: %v: %s", err, strings.TrimSpace(string(out)))
	}
	var rows [][]string
	for _, l := range strings.Split(strings.TrimRight(string(out), "\n"), "\n") {
		if l != "" {
			rows = append(rows, strings.Split(l, "\t"))
		}
	}
	return rows, nil
}

// companyTable names the workspace's table of companies (each workspace has its own schema).
func companyTable() (string, error) {
	rows, err := sql(`select table_schema from information_schema.tables where table_name = 'company' and table_schema like 'workspace_%'`)
	if err != nil {
		return "", err
	}
	if len(rows) != 1 {
		return "", fmt.Errorf("%d workspace schemas hold a table company", len(rows))
	}
	return fmt.Sprintf("%q.company", rows[0][0]), nil
}

// ---- the read-back ----

func waitServing(until time.Time) bool {
	for {
		a := call("GET", "/rest/companies?limit=1", nil, 20*time.Second)
		if a.err == nil && a.status == 200 {
			return true
		}
		if time.Now().After(until) {
			return false
		}
		time.Sleep(3 * time.Second)
	}
}

// stored reads this seed's companies from PostgreSQL: key -> versions of the rows that are not
// deleted, and key -> the number of deleted rows.
func stored() (map[string][]string, map[string]int, error) {
	t, err := companyTable()
	if err != nil {
		return nil, nil, err
	}
	rows, err := sql(fmt.Sprintf(`select name, "deletedAt" is not null from %s where name like 'hydo-%%-%d v%%'`, t, seed()))
	if err != nil {
		return nil, nil, err
	}
	live, gone := map[string][]string{}, map[string]int{}
	suffix := fmt.Sprintf("-%d", seed())
	for _, r := range rows {
		f := strings.Fields(r[0])
		if len(f) != 2 || len(r) != 2 {
			continue
		}
		k := strings.TrimSuffix(strings.TrimPrefix(f[0], "hydo-"), suffix)
		if r[1] == "t" {
			gone[k]++
		} else {
			live[k] = append(live[k], f[1])
		}
	}
	return live, gone, nil
}

func readBack() int {
	by, oc := opsByKey()
	if !waitServing(time.Now().Add(300 * time.Second)) {
		fmt.Println("no read-back: Twenty did not answer within 300 s of the heal")
		return 0
	}
	live, gone, err := stored()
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
		v, copies := "x", len(live[k])+gone[k]
		switch {
		case len(live[k]) == 1:
			v = live[k][0]
		case len(live[k]) > 1:
			v = fmt.Sprintf("dup%d", len(live[k]))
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
	fmt.Printf("read back %d writes of %d keys\n", len(items), len(keys))
	return 0
}

// ---- the checks ----

// checkCount: the REST API's totalCount of companies, the companies that it lists, and the rows
// of PostgreSQL that are not deleted are one number.
func checkCount() int {
	if !waitServing(time.Now().Add(300 * time.Second)) {
		fmt.Println("twc: check count: Twenty did not answer within 300 s of the heal")
		return 1
	}
	n, total, after := 0, -1, ""
	var listed []string
	pages := 0
	for {
		p := "/rest/companies?limit=60"
		if after != "" {
			p += "&starting_after=" + after
		}
		a := call("GET", p, nil, 60*time.Second)
		if a.err != nil || a.status != 200 {
			fmt.Println("twc: check count:", a.err, a.text())
			return 1
		}
		o := a.obj()
		list, _ := path(o, "data.companies").([]any)
		n += len(list)
		for _, c := range list {
			listed = append(listed, pstr(c, "id")+" "+pstr(c, "name")+" deletedAt="+fmt.Sprint(path(c, "deletedAt")))
		}
		pages++
		if t, ok := o["totalCount"].(float64); ok && total < 0 {
			total = int(t)
		}
		next, _ := path(o, "pageInfo.hasNextPage").(bool)
		after = pstr(o, "pageInfo.endCursor")
		if !next || after == "" || len(list) == 0 {
			break
		}
	}
	t, err := companyTable()
	if err != nil {
		fmt.Println("twc: check count:", err)
		return 1
	}
	rows, err := sql(fmt.Sprintf(`select id, "deletedAt" is not null from %s`, t))
	if err != nil {
		fmt.Println("twc: check count:", err)
		return 1
	}
	live, deleted := map[string]bool{}, map[string]bool{}
	for _, r := range rows {
		if len(r) == 2 && r[1] == "t" {
			deleted[r[0]] = true
		} else if len(r) == 2 {
			live[r[0]] = true
		}
	}
	db := len(live)
	if total != n || n != db {
		fmt.Printf("twc: check count: totalCount %d, listed %d in %d pages, PostgreSQL %d companies not deleted\n", total, n, pages, db)
		seen := map[string]int{}
		for _, l := range listed {
			id := strings.Fields(l)[0]
			seen[id]++
			switch {
			case seen[id] == 2:
				fmt.Println("twc: check count: listed twice:", l)
			case deleted[id]:
				fmt.Println("twc: check count: listed, but deleted in PostgreSQL:", l)
			case !live[id]:
				fmt.Println("twc: check count: listed, but not in PostgreSQL:", l)
			}
		}
		for id := range live {
			if seen[id] == 0 {
				fmt.Println("twc: check count: in PostgreSQL, not listed:", id)
			}
		}
		return 1
	}
	fmt.Printf("twc: check count: %d companies\n", n)
	return 0
}

func checkServes() int {
	key := fmt.Sprintf("s%d", time.Now().UnixNano()%1000000)
	a := call("POST", "/rest/companies", map[string]any{"name": companyName(key, 1)}, 30*time.Second)
	id := pstr(a.obj(), "data.createCompany.id")
	if a.err != nil || a.status/100 != 2 || id == "" {
		fmt.Println("twc: check serves: create:", a.err, a.text())
		return 1
	}
	g := call("GET", "/rest/companies/"+id, nil, 30*time.Second)
	if g.err != nil || g.status != 200 {
		fmt.Println("twc: check serves: read:", g.err, g.text())
		return 1
	}
	call("DELETE", "/rest/companies/"+id, nil, 30*time.Second)
	return 0
}

func main() {
	if len(os.Args) < 2 {
		fmt.Fprintln(os.Stderr, "usage: twc ready|init|op company|readback|check count|check serves|sql <query>")
		os.Exit(2)
	}
	var rc int
	switch strings.Join(os.Args[1:min(3, len(os.Args))], " ") {
	case "ready":
		rc = ready()
	case "init":
		rc = initAll()
	case "op company":
		rc = opCompany()
	case "readback":
		rc = readBack()
	case "check count":
		rc = checkCount()
	case "check serves":
		rc = checkServes()
	default:
		if os.Args[1] == "sql" && len(os.Args) > 2 {
			rows, err := sql(strings.Join(os.Args[2:], " "))
			for _, r := range rows {
				fmt.Println(strings.Join(r, "\t"))
			}
			if err != nil {
				fmt.Println(err)
				rc = 1
			}
		} else {
			rc = 2
		}
	}
	os.Exit(rc)
}
