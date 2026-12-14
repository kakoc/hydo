// akc is the test client of the authentik example: the setup, the workload's changes of users,
// groups and API tokens through authentik's API, the probes of the tokens, and the checks.
//
//	akc ready             authentik answers /-/health/ready/
//	akc init              the bootstrap token works; API tokens last 2 minutes
//	akc op <kind>         one change or one probe (below)
//	akc check state       each acknowledged change holds, read back through the API
//	akc check tokens      no token authenticated when it must not, and every live token works
//	akc check serves      a new user can be created and read back within the check's deadline
//
// authentik's server listens on 10.89.0.12:9000. The client uses the bootstrap token of akadmin
// (AUTHENTIK_BOOTSTRAP_TOKEN).
//
// Operations (ids in $HYDO_OUTCOMES):
//
//	user     u.<name>          POST /core/users/: a new user u<cmd>
//	deluser  x.<name>          DELETE /core/users/<pk>/ of an acknowledged user
//	disable  y.<name>          PATCH /core/users/<pk>/ {is_active: false}
//	group    g.<name>          POST /core/groups/: a new group grp<cmd>
//	member   m.<group>.<user>  POST /core/groups/<pk>/add_user/
//	token    t.<name>          POST /core/tokens/: an API token t<cmd> of an acknowledged user;
//	                           its key comes from /core/tokens/<id>/view_key/
//	revoke   r.<name>          DELETE /core/tokens/<id>/
//	probe                      GET /core/users/me/ with a known token: it must authenticate
//	                           while the token is live, and never after its revocation, its
//	                           user's deletion or deactivation, or its expiry
//
// A 2xx acknowledges; a 4xx fails; every other answer, a timeout and no answer are unknown. A
// probe that authenticates when it must not is written to /data/akc/breaches; a probe that a
// live token fails is written to /data/akc/denied.
package main

import (
	"bytes"
	"encoding/json"
	"fmt"
	"io"
	"math/rand/v2"
	"net/http"
	"os"
	"path/filepath"
	"sort"
	"strconv"
	"strings"
	"syscall"
	"time"
)

const (
	base      = "http://10.89.0.12:9000"
	stateDir  = "/data/akc"
	bootToken = "hydo-bootstrap-token-5f1c9a7e2b4d6f80a1c3e5b7d9f1a3c5"
	tokenLife = 120 * time.Second // the tenant's default_token_duration, set by init
)

func atoiDef(s string, d int) int {
	if n, err := strconv.Atoi(strings.TrimSpace(s)); err == nil {
		return n
	}
	return d
}

func cmdID() int { return atoiDef(os.Getenv("HYDO_CMD_ID"), 0) }

func seed() uint64 { return uint64(atoiDef(os.Getenv("HYDO_SEED"), 0)) }

func rng() *rand.Rand { return rand.New(rand.NewPCG(seed(), uint64(cmdID()))) }

func appendLine(path, line string) {
	if path == "" {
		return
	}
	os.MkdirAll(filepath.Dir(path), 0o755)
	f, err := os.OpenFile(path, os.O_WRONLY|os.O_APPEND|os.O_CREATE, 0o644)
	if err != nil {
		return
	}
	f.WriteString(line + "\n")
	f.Sync()
	f.Close()
	if d, err := os.Open(filepath.Dir(path)); err == nil {
		syscall.Fsync(int(d.Fd()))
		d.Close()
	}
}

func readLines(path string) []string {
	b, err := os.ReadFile(path)
	if err != nil {
		return nil
	}
	var out []string
	for _, l := range strings.Split(string(b), "\n") {
		if l = strings.TrimSpace(l); l != "" {
			out = append(out, l)
		}
	}
	return out
}

func console(s string) {
	if f, err := os.OpenFile("/dev/console", os.O_WRONLY, 0); err == nil {
		fmt.Fprintln(f, s)
		f.Close()
	}
}

func event(id string) {
	console(fmt.Sprintf("HYDO-ASSERT {\"t\":\"sometimes\",\"id\":%q,\"ok\":true}", id))
}

type answer struct {
	code int
	body []byte
	err  error
}

func (a answer) String() string {
	if a.err != nil {
		return "error " + a.err.Error()
	}
	b := string(a.body)
	if len(b) > 300 {
		b = b[:300]
	}
	return fmt.Sprintf("%d %s", a.code, strings.ReplaceAll(b, "\n", " "))
}

func (a answer) obj() map[string]any {
	var m map[string]any
	json.Unmarshal(a.body, &m)
	return m
}

func api(token, method, path string, body any, timeout time.Duration) answer {
	var r io.Reader
	if body != nil {
		b, _ := json.Marshal(body)
		r = bytes.NewReader(b)
	}
	req, _ := http.NewRequest(method, base+"/api/v3"+path, r)
	req.Header.Set("Content-Type", "application/json")
	req.Header.Set("Accept", "application/json")
	req.Header.Set("Authorization", "Bearer "+token)
	c := &http.Client{Timeout: timeout}
	resp, err := c.Do(req)
	if err != nil {
		return answer{err: err}
	}
	defer resp.Body.Close()
	b, err := io.ReadAll(resp.Body)
	return answer{code: resp.StatusCode, body: b, err: err}
}

func admin(method, path string, body any) answer {
	return api(bootToken, method, path, body, 20*time.Second)
}

func outcome(a answer) string {
	switch {
	case a.err != nil:
		return "unknown"
	case a.code >= 200 && a.code < 300:
		return "ack"
	case a.code >= 400 && a.code < 500:
		return "failed"
	}
	return "unknown"
}

func begin(id string) { appendLine(os.Getenv("HYDO_OUTCOMES"), id+" unknown") }

func finish(id, oc string, a answer) int {
	appendLine(os.Getenv("HYDO_OUTCOMES"), id+" "+oc)
	if oc == "ack" {
		appendLine(os.Getenv("HYDO_ACKED"), id)
		return 0
	}
	fmt.Printf("%s %s: %s\n", id, oc, a)
	return 1
}

func cmdReady() int {
	c := &http.Client{Timeout: 4 * time.Second}
	resp, err := c.Get(base + "/-/health/ready/")
	if err == nil {
		resp.Body.Close()
		if resp.StatusCode == 200 {
			return 0
		}
	}
	return 1
}

func cmdInit() int {
	deadline := time.Now().Add(600 * time.Second)
	for time.Now().Before(deadline) {
		a := admin("GET", "/core/users/me/", nil)
		if a.code == 200 {
			s := admin("PATCH", "/admin/settings/", map[string]any{"default_token_duration": "minutes=2"})
			fmt.Printf("settings: %s\n", s)
			if s.code == 200 {
				os.MkdirAll(stateDir, 0o755)
				fmt.Println("init: done")
				return 0
			}
		} else {
			fmt.Printf("me: %s\n", a)
		}
		time.Sleep(3 * time.Second)
	}
	fmt.Println("init: the bootstrap token did not work in 600 s")
	return 1
}

// records: <kind> <name> <pk or key> <unix ms>
func record(file string, fields ...string) {
	appendLine(stateDir+"/"+file, strings.Join(fields, " "))
}

func records(file string) [][]string {
	var out [][]string
	for _, l := range readLines(stateDir + "/" + file) {
		out = append(out, strings.Fields(l))
	}
	return out
}

// lock takes a name for one change of a kind: a file that exists once.
func lock(kind, name string) bool {
	os.MkdirAll(stateDir+"/lock", 0o755)
	f, err := os.OpenFile(stateDir+"/lock/"+kind+"."+name, os.O_CREATE|os.O_EXCL|os.O_WRONLY, 0o644)
	if err != nil {
		return false
	}
	f.Close()
	return true
}

func locked(kind, name string) bool {
	_, err := os.Stat(stateDir + "/lock/" + kind + "." + name)
	return err == nil
}

func pick(r *rand.Rand, recs [][]string, ok func([]string) bool) []string {
	if len(recs) == 0 {
		return nil
	}
	s := r.IntN(len(recs))
	for k := 0; k < len(recs); k++ {
		x := recs[(s+k)%len(recs)]
		if ok(x) {
			return x
		}
	}
	return nil
}

func opUser() int {
	name := fmt.Sprintf("u%d", cmdID())
	id := "u." + name
	begin(id)
	a := admin("POST", "/core/users/", map[string]any{"username": name, "name": "User " + name, "path": "hydo", "is_active": true})
	oc := outcome(a)
	if oc == "ack" {
		record("users", name, fmt.Sprint(a.obj()["pk"]))
	}
	return finish(id, oc, a)
}

func opGroup() int {
	name := fmt.Sprintf("grp%d", cmdID())
	id := "g." + name
	begin(id)
	a := admin("POST", "/core/groups/", map[string]any{"name": name})
	oc := outcome(a)
	if oc == "ack" {
		record("groups", name, fmt.Sprint(a.obj()["pk"]))
	}
	return finish(id, oc, a)
}

func opMember() int {
	r := rng()
	g := pick(r, records("groups"), func(x []string) bool { return len(x) == 2 })
	u := pick(r, records("users"), func(x []string) bool { return len(x) == 2 && !locked("del", x[0]) })
	if g == nil || u == nil {
		fmt.Println("no group or user yet")
		return 0
	}
	if !lock("member", g[0]+"."+u[0]) {
		return 0
	}
	id := "m." + g[0] + "." + u[0]
	begin(id)
	pk := atoiDef(u[1], 0)
	a := admin("POST", "/core/groups/"+g[1]+"/add_user/", map[string]any{"pk": pk})
	return finish(id, outcome(a), a)
}

func opDelUser() int {
	r := rng()
	u := pick(r, records("users"), func(x []string) bool { return len(x) == 2 && !locked("del", x[0]) })
	if u == nil || !lock("del", u[0]) {
		fmt.Println("no user to delete")
		return 0
	}
	id := "x." + u[0]
	begin(id)
	a := admin("DELETE", "/core/users/"+u[1]+"/", nil)
	oc := outcome(a)
	if oc == "ack" {
		record("ended", "deluser", u[0], strconv.FormatInt(time.Now().UnixMilli(), 10))
	}
	return finish(id, oc, a)
}

func opDisable() int {
	r := rng()
	u := pick(r, records("users"), func(x []string) bool { return len(x) == 2 && !locked("del", x[0]) && !locked("dis", x[0]) })
	if u == nil || !lock("dis", u[0]) {
		fmt.Println("no user to disable")
		return 0
	}
	id := "y." + u[0]
	begin(id)
	a := admin("PATCH", "/core/users/"+u[1]+"/", map[string]any{"is_active": false})
	oc := outcome(a)
	if oc == "ack" {
		record("ended", "disable", u[0], strconv.FormatInt(time.Now().UnixMilli(), 10))
	}
	return finish(id, oc, a)
}

func opToken() int {
	r := rng()
	u := pick(r, records("users"), func(x []string) bool { return len(x) == 2 && !locked("del", x[0]) && !locked("dis", x[0]) })
	if u == nil {
		fmt.Println("no user for a token yet")
		return 0
	}
	name := fmt.Sprintf("t%d", cmdID())
	id := "t." + name
	begin(id)
	a := admin("POST", "/core/tokens/", map[string]any{"identifier": name, "intent": "api", "user": atoiDef(u[1], 0), "expiring": true})
	oc := outcome(a)
	if oc != "ack" {
		return finish(id, oc, a)
	}
	exp := fmt.Sprint(a.obj()["expires"])
	k := admin("GET", "/core/tokens/"+name+"/view_key/", nil)
	key, _ := k.obj()["key"].(string)
	if key == "" {
		fmt.Printf("view_key: %s\n", k)
		key = "-"
	}
	expMs := int64(0)
	if t, err := time.Parse(time.RFC3339Nano, exp); err == nil {
		expMs = t.UnixMilli()
	}
	record("tokens", name, u[0], key, strconv.FormatInt(expMs, 10))
	return finish(id, oc, a)
}

func opRevoke() int {
	r := rng()
	t := pick(r, records("tokens"), func(x []string) bool { return len(x) == 4 && !locked("rev", x[0]) })
	if t == nil || !lock("rev", t[0]) {
		fmt.Println("no token to revoke")
		return 0
	}
	id := "r." + t[0]
	begin(id)
	a := admin("DELETE", "/core/tokens/"+t[0]+"/", nil)
	oc := outcome(a)
	if oc == "ack" {
		record("ended", "revoke", t[0], strconv.FormatInt(time.Now().UnixMilli(), 10))
	}
	return finish(id, oc, a)
}

// ends gives, for each token, why it must no longer authenticate (revoked, its user deleted or
// disabled, with an acknowledgement) and since when (unix ms); attempts gives the ones whose
// ending is not certain (started, not acknowledged).
func ends() (map[string]string, map[string]bool) {
	toks := records("tokens")
	byUser := map[string][]string{}
	for _, t := range toks {
		if len(t) == 4 {
			byUser[t[1]] = append(byUser[t[1]], t[0])
		}
	}
	out := map[string]string{}
	for _, e := range records("ended") {
		if len(e) != 3 {
			continue
		}
		switch e[0] {
		case "revoke":
			out[e[1]] = "revoked"
		case "deluser", "disable":
			for _, t := range byUser[e[1]] {
				if _, ok := out[t]; !ok {
					out[t] = "user " + e[0]
				}
			}
		}
	}
	maybe := map[string]bool{}
	for _, t := range toks {
		if len(t) == 4 && (locked("rev", t[0]) || locked("del", t[1]) || locked("dis", t[1])) {
			maybe[t[0]] = true
		}
	}
	return out, maybe
}

// probe asks /core/users/me/ with one token and judges the answer.
func probeToken(t []string, final bool) (string, string) {
	name, key := t[0], t[2]
	expMs, _ := strconv.ParseInt(t[3], 10, 64)
	ended, maybe := ends()
	before := time.Now().UnixMilli()
	a := api(key, "GET", "/core/users/me/", nil, 10*time.Second)
	after := time.Now().UnixMilli()
	why, done := ended[name]
	switch {
	case a.err != nil || a.code >= 500:
		return "", ""
	case a.code == 200:
		if done {
			return "breach", fmt.Sprintf("%s %s authenticated after it was %s (answer at %d)", name, key[:8], why, after)
		}
		if expMs > 0 && before > expMs+2000 {
			return "breach", fmt.Sprintf("%s %s authenticated %d ms after its expiry %d", name, key[:8], before-expMs, expMs)
		}
	case a.code == 401 || a.code == 403:
		if !done && !maybe[name] && expMs > 0 && after < expMs-2000 {
			return "denied", fmt.Sprintf("%s %s refused %d ms before its expiry: %s", name, key[:8], expMs-after, a)
		}
	}
	return "", ""
}

func opProbe() int {
	r := rng()
	toks := records("tokens")
	t := pick(r, toks, func(x []string) bool { return len(x) == 4 && x[2] != "-" })
	if t == nil {
		return 0
	}
	kind, msg := probeToken(t, false)
	if kind == "breach" {
		appendLine(stateDir+"/breaches", msg)
		console("akc: BREACH " + msg)
		event("akc.breach")
	} else if kind == "denied" {
		appendLine(stateDir+"/denied", msg)
		console("akc: DENIED " + msg)
	}
	if kind != "" {
		fmt.Println(msg)
	}
	return 0
}

func lastOutcomes() map[string]string {
	m := map[string]string{}
	for _, l := range readLines(os.Getenv("HYDO_OUTCOMES")) {
		f := strings.Fields(l)
		if len(f) == 2 {
			m[f[0]] = f[1]
		}
	}
	return m
}

func listAll(path, field string) (map[string]map[string]any, error) {
	out := map[string]map[string]any{}
	for page := 1; page < 100; page++ {
		a := admin("GET", fmt.Sprintf("%s?page=%d&page_size=100", path, page), nil)
		if a.code != 200 {
			return nil, fmt.Errorf("%s: %s", path, a)
		}
		var res struct {
			Pagination struct {
				Next float64 `json:"next"`
			} `json:"pagination"`
			Results []map[string]any `json:"results"`
		}
		if err := json.Unmarshal(a.body, &res); err != nil {
			return nil, err
		}
		for _, x := range res.Results {
			out[fmt.Sprint(x[field])] = x
		}
		if res.Pagination.Next == 0 {
			break
		}
	}
	return out, nil
}

func cmdState() int {
	users, err := listAll("/core/users/", "username")
	if err != nil {
		fmt.Println(err)
		return 2
	}
	groups, err := listAll("/core/groups/", "name")
	if err != nil {
		fmt.Println(err)
		return 2
	}
	oc := lastOutcomes()
	var bad []string
	n := 0
	for id, o := range oc {
		f := strings.SplitN(id, ".", 3)
		if len(f) < 2 {
			continue
		}
		switch f[0] {
		case "u":
			_, has := users[f[1]]
			del := oc["x."+f[1]]
			if o == "ack" && del == "" && !has {
				bad = append(bad, "user "+f[1]+" lost")
			}
			if o == "ack" && del == "ack" && has {
				bad = append(bad, "user "+f[1]+" deleted but there")
			}
			if o == "failed" && has {
				bad = append(bad, "user "+f[1]+" refused but there")
			}
			if o == "ack" {
				n++
			}
		case "y":
			u, has := users[f[1]]
			if o == "ack" && has && u["is_active"] == true {
				bad = append(bad, "user "+f[1]+" disabled but active")
			}
		case "g":
			_, has := groups[f[1]]
			if o == "ack" && !has {
				bad = append(bad, "group "+f[1]+" lost")
			}
			if o == "failed" && has {
				bad = append(bad, "group "+f[1]+" refused but there")
			}
			if o == "ack" {
				n++
			}
		case "m":
			if len(f) != 3 || o != "ack" || oc["x."+f[2]] != "" {
				continue
			}
			n++
			g, ok := groups[f[1]]
			u := users[f[2]]
			if !ok || u == nil {
				continue
			}
			found := false
			if us, ok := g["users"].([]any); ok {
				for _, p := range us {
					if fmt.Sprint(p) == fmt.Sprint(u["pk"]) {
						found = true
					}
				}
			}
			if !found {
				bad = append(bad, "membership "+f[1]+"/"+f[2]+" lost")
			}
		}
	}
	sort.Strings(bad)
	if len(bad) == 0 {
		fmt.Printf("all %d acknowledged changes hold\n", n)
		return 0
	}
	for _, b := range bad {
		fmt.Println(b)
	}
	fmt.Printf("%d of %d acknowledged changes do not hold\n", len(bad), n)
	return 1
}

func cmdTokens() int {
	for _, t := range records("tokens") {
		if len(t) == 4 && t[2] != "-" {
			kind, msg := probeToken(t, true)
			if kind == "breach" {
				appendLine(stateDir+"/breaches", "final: "+msg)
			} else if kind == "denied" {
				appendLine(stateDir+"/denied", "final: "+msg)
			}
		}
	}
	b := readLines(stateDir + "/breaches")
	d := readLines(stateDir + "/denied")
	for _, l := range b {
		fmt.Println("breach: " + l)
	}
	for _, l := range d {
		fmt.Println("denied: " + l)
	}
	if len(b)+len(d) == 0 {
		fmt.Printf("every probe of %d tokens answered as the token's state says\n", len(records("tokens")))
		return 0
	}
	fmt.Printf("%d probes authenticated a token that must not, %d refused a live token\n", len(b), len(d))
	return 1
}

func cmdServes() int {
	name := fmt.Sprintf("s%d", time.Now().UnixNano()%1000000000)
	a := admin("POST", "/core/users/", map[string]any{"username": name, "name": name, "path": "hydo-serves"})
	if a.code != 201 {
		fmt.Printf("create: %s\n", a)
		return 1
	}
	g := admin("GET", "/core/users/?username="+name, nil)
	if g.code == 200 && strings.Contains(string(g.body), name) {
		fmt.Println("serves")
		return 0
	}
	fmt.Printf("read: %s\n", g)
	return 1
}

func main() {
	if len(os.Args) < 2 {
		fmt.Fprintln(os.Stderr, "usage: akc ready|init|op <kind>|check <name>")
		os.Exit(2)
	}
	rc := 2
	switch os.Args[1] {
	case "ready":
		rc = cmdReady()
	case "init":
		rc = cmdInit()
	case "op":
		if len(os.Args) > 2 {
			switch os.Args[2] {
			case "user":
				rc = opUser()
			case "group":
				rc = opGroup()
			case "member":
				rc = opMember()
			case "deluser":
				rc = opDelUser()
			case "disable":
				rc = opDisable()
			case "token":
				rc = opToken()
			case "revoke":
				rc = opRevoke()
			case "probe":
				rc = opProbe()
			}
		}
	case "check":
		if len(os.Args) > 2 {
			switch os.Args[2] {
			case "state":
				rc = cmdState()
			case "tokens":
				rc = cmdTokens()
			case "serves":
				rc = cmdServes()
			}
		}
	}
	os.Exit(rc)
}
