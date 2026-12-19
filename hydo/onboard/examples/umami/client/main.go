// umc is the test client of the Umami example: the workload's websites and page views through
// Umami's HTTP API, the read-back and the checks.
//
//	umc ready               Umami answers GET /api/heartbeat with 200
//	umc init                the login of the first user (admin, made by Umami's first start) and
//	                        the website hydo-events that takes the page views
//	umc op save             one website of the command: its create, one or two edits of its
//	                        domain, and in one command of four a delete
//	umc op send             eight page views of the command, one after the other (POST /api/send)
//	umc op claim            two clients at once create a website and a link with one new id
//	umc readback            the final: of the messages check: each website write's effect
//	umc check views         every page view that Umami acknowledged is counted once
//	umc check ids           no id names two entities
//	umc check serves        Umami saves a new website and shows it
//
// Umami listens on port 3000 of the address in $UMC_BASE (default below); its database is
// PostgreSQL. The client keeps the login token in /data/umc/token.
//
// Keys and values. A website is the register d<n> (n is the command that made it), named
// hydo-d<n>-<seed>. Its value is its domain's first label v<k>: k is the seq of the write that set
// it. The history w (a messages check) has one id per write, <letter>.<key>.<seq>.<value>:
//
//	create  p  POST /api/websites with the domain v1.hydo.test
//	edit    e  POST /api/websites/<id> with the domain v<seq>.hydo.test
//	delete  x  DELETE /api/websites/<id> (value x)
//
// Outcomes ($HYDO_ACKED, $HYDO_OUTCOMES "<id> ack|failed|unknown"): a 2xx acknowledges; a 4xx
// fails; every other answer, a timeout and no answer are unknown. A key whose write ended unknown
// takes no further writes. The page views and the claims have their own journals (views, claims).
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
	"sync"
	"syscall"
	"time"
)

const (
	keyDir = "/data/umc"
	user   = "admin"
	pass   = "umami" // the first user that Umami's first start makes
	prog   = "umc"
	views  = 8 // the page views of one send command
	// a browser's User-Agent: Umami drops the page views of a bot (isbot)
	agent = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0 Safari/537.36"
	// the prefix of the events of a reaction (A=um.save_acked+<ms>:cut)
	eventPrefix = "um"
)

var base = envDef("UMC_BASE", "http://10.89.0.11:3000")

func envDef(k, d string) string {
	if v := os.Getenv(k); v != "" {
		return v
	}
	return d
}

func atoiDef(s string, d int) int {
	if n, err := strconv.Atoi(strings.TrimSpace(s)); err == nil {
		return n
	}
	return d
}

func cmdID() int { return atoiDef(os.Getenv("HYDO_CMD_ID"), 0) }

// seed is the run's seed. init keeps it in /data/umc/seed: the read-back, a final command, may run
// without HYDO_SEED.
func seed() uint64 {
	if b, err := os.ReadFile(filepath.Join(keyDir, "seed")); err == nil {
		return uint64(atoiDef(string(b), 0))
	}
	return uint64(atoiDef(os.Getenv("HYDO_SEED"), 0))
}

func rng() *rand.Rand { return rand.New(rand.NewPCG(seed(), uint64(cmdID()))) }

func appendLine(path, line string) {
	if path == "" {
		return
	}
	f, err := os.OpenFile(path, os.O_WRONLY|os.O_APPEND|os.O_CREATE, 0o644)
	if err != nil {
		return
	}
	f.WriteString(line + "\n")
	f.Close()
}

// appendSynced appends a line and syncs the file and its directory: the read-back after a power
// cut needs it.
func appendSynced(path, line string) {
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

func uptimeNs() string {
	b, err := os.ReadFile("/proc/uptime")
	if err != nil {
		return "-"
	}
	f := strings.Fields(string(b))
	if len(f) == 0 {
		return "-"
	}
	return strings.Replace(f[0], ".", "", 1) + "0000000"
}

func hrec(hist string, proc any, typ string, args ...string) {
	out := envDef("HYDO_HIST_OUT", "/dev/console")
	if out == "off" {
		return
	}
	f, err := os.OpenFile(out, os.O_WRONLY|os.O_APPEND|os.O_CREATE, 0o644)
	if err != nil {
		return
	}
	defer f.Close()
	f.WriteString(fmt.Sprintf("HYDO-HIST %s %v %s %s %s\n", hist, proc, typ, uptimeNs(), strings.Join(args, " ")))
}

// event writes an SDK assertion record to the console, the event of a reaction
// (A=mb.save_acked+<ms>:cut, hydo explore --reactive-at mb.save_acked@20).
func event(id string) {
	f, err := os.OpenFile("/dev/console", os.O_WRONLY, 0)
	if err != nil {
		return
	}
	defer f.Close()
	fmt.Fprintf(f, "HYDO-ASSERT {\"t\":\"sometimes\",\"id\":%q,\"ok\":true}\n", id)
}

func enc(s string) string {
	var b strings.Builder
	for _, c := range []byte(s) {
		if c <= ' ' || strings.IndexByte("%@,[]:;=", c) >= 0 {
			fmt.Fprintf(&b, "%%%02X", c)
		} else {
			b.WriteByte(c)
		}
	}
	return b.String()
}

// ---- HTTP ----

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
	if len(t) > 300 {
		t = t[:300]
	}
	return fmt.Sprintf("%d %s", a.status, t)
}

func do(method, path string, hdr map[string]string, body []byte, timeout time.Duration) answer {
	req, err := http.NewRequest(method, base+path, bytes.NewReader(body))
	if err != nil {
		return answer{err: err}
	}
	for k, v := range hdr {
		req.Header.Set(k, v)
	}
	c := &http.Client{Timeout: timeout, CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse }}
	resp, err := c.Do(req)
	if err != nil {
		return answer{err: err}
	}
	defer resp.Body.Close()
	b, err := io.ReadAll(resp.Body)
	if err != nil {
		return answer{status: resp.StatusCode, err: err}
	}
	return answer{status: resp.StatusCode, body: b}
}

func jsonBody(v any) []byte {
	b, _ := json.Marshal(v)
	return b
}

func str(m map[string]any, name string) string {
	if s, ok := m[name].(string); ok {
		return s
	}
	return ""
}

// ---- the writes and their outcomes ----

type op struct {
	kind, key string
	seq       int
	val       string
}

func (o op) id() string { return fmt.Sprintf("%s.%s.%d.%s", o.kind, o.key, o.seq, o.val) }

func parseID(id string) (op, bool) {
	p := strings.Split(id, ".")
	if len(p) != 4 || len(p[0]) != 1 || !strings.Contains("pex", p[0]) {
		return op{}, false
	}
	return op{p[0], p[1], atoiDef(p[2], 0), p[3]}, true
}

func begin(o op) {
	appendLine(os.Getenv("HYDO_OUTCOMES"), o.id()+" unknown")
	hrec("w", cmdID(), "invoke", "send", "w", o.id())
}

func finish(o op, oc, sysID, why string) {
	// the client's own journal, synced before the history record: a write answered just before
	// a power cut is then judged even when the carried $HYDO_OUTCOMES lacks its last line
	appendSynced(filepath.Join(keyDir, "outcomes"), o.id()+" "+oc)
	appendLine(os.Getenv("HYDO_OUTCOMES"), o.id()+" "+oc)
	if oc == "ack" {
		appendLine(os.Getenv("HYDO_ACKED"), o.id())
	}
	t := map[string]string{"ack": "ok", "failed": "fail", "unknown": "info"}[oc]
	item := o.id()
	if sysID != "" {
		item += ";o=" + enc(sysID)
	}
	hrec("w", cmdID(), t, "send", "w", item)
	if oc == "ack" {
		event(eventPrefix + ".write_acked")
		if o.kind == "p" {
			event(eventPrefix + ".save_acked")
		}
	} else {
		fmt.Fprintf(os.Stderr, "%s: %s: %s: %s\n", prog, o.id(), oc, why)
	}
}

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

func opsByKey() (map[string][]op, map[string]string) {
	by := map[string][]op{}
	oc := map[string]string{}
	// the carried $HYDO_OUTCOMES, then the client's synced journal: the last line of an id wins,
	// and a certain outcome is never replaced by unknown
	lines := append(readLines(os.Getenv("HYDO_OUTCOMES")), readLines(filepath.Join(keyDir, "outcomes"))...)
	for _, l := range lines {
		f := strings.Fields(l)
		if len(f) != 2 {
			continue
		}
		o, ok := parseID(f[0])
		if !ok {
			continue
		}
		prev, seen := oc[f[0]]
		if !seen {
			by[o.key] = append(by[o.key], o)
		}
		if f[1] == "unknown" && seen && prev != "unknown" {
			continue
		}
		oc[f[0]] = f[1]
	}
	for k := range by {
		sort.SliceStable(by[k], func(i, j int) bool { return by[k][i].seq < by[k][j].seq })
	}
	return by, oc
}

// judge writes the read-back's status records of the history w. stored gives each key's final
// value ("x" when the system holds none) and how many objects hold it; more than one is a
// duplicate, which effects: at-most-one fails.
func judge(stored func(key string) (string, int)) {
	const proc = 100000
	by, oc := opsByKey()
	var keys []string
	for k := range by {
		keys = append(keys, k)
	}
	sort.Strings(keys)
	var ids, items []string
	odd := 0
	say := func(f string, a ...any) {
		if odd++; odd <= 12 {
			fmt.Printf(f+"\n", a...)
		}
	}
	for _, k := range keys {
		ops := by[k]
		v, n := stored(k)
		if n > 1 {
			say("%s: %d objects hold it", k, n)
		}
		lastAck := -1
		for i, o := range ops {
			if oc[o.id()] == "ack" {
				lastAck = i
			}
		}
		cand := map[string]bool{}
		if lastAck >= 0 {
			cand[ops[lastAck].val] = true
		} else {
			cand["x"] = true
		}
		for i, o := range ops {
			if i > lastAck && oc[o.id()] == "unknown" {
				cand[o.val] = true
			}
		}
		for i, o := range ops {
			it := o.id()
			switch {
			case o.kind == "p" && n > 1:
				switch oc[o.id()] {
				case "ack":
					it += ";s=ok"
				case "failed":
					it += ";s=fail;e=refused"
				default:
					it += ";s=info"
				}
				it += fmt.Sprintf(";f=%d", n)
			case oc[o.id()] == "ack":
				it += ";s=ok"
				if i == lastAck {
					if v == o.val {
						it += ";f=1"
					} else if !cand[v] {
						it += ";f=0;e=" + enc("the object is "+v)
					}
				}
			case oc[o.id()] == "failed":
				it += ";s=fail;e=refused"
				if lastAck < 0 && i == len(ops)-1 && o.kind == "p" {
					if v == "x" {
						it += ";f=0"
					} else {
						it += ";f=1"
					}
				}
			default:
				it += ";s=info"
			}
			ids, items = append(ids, o.id()), append(items, it)
		}
		if !cand[v] {
			var cs []string
			for x := range cand {
				cs = append(cs, x)
			}
			sort.Strings(cs)
			say("%s is %s, which no acknowledged or unknown write left (expected %s)", k, v, strings.Join(cs, " or "))
		}
	}
	for i := 0; i < len(items); i += 20 {
		j := min(i+20, len(items))
		hrec("w", proc, "invoke", append([]string{"status", "w"}, ids[i:j]...)...)
		hrec("w", proc, "ok", append([]string{"status", "w"}, items[i:j]...)...)
	}
	fmt.Printf("read back %d writes of %d keys\n", len(items), len(keys))
}

// ---- Umami's API ----

// token is the login token that init or the last login stored; login makes a new one.
func token() string {
	b, _ := os.ReadFile(filepath.Join(keyDir, "token"))
	return strings.TrimSpace(string(b))
}

func login() bool {
	a := do("POST", "/api/auth/login", map[string]string{"Content-Type": "application/json"},
		jsonBody(map[string]any{"username": user, "password": pass}), 60*time.Second)
	t := str(a.obj(), "token")
	if a.err != nil || a.status != 200 || t == "" {
		fmt.Fprintln(os.Stderr, "umc: login:", a.err, a.text())
		return false
	}
	appendSynced(filepath.Join(keyDir, "token.new"), t)
	os.Rename(filepath.Join(keyDir, "token.new"), filepath.Join(keyDir, "token"))
	return true
}

// call sends one request with the token; on 401 it logs in once and sends it again (a request
// that got 401 did nothing).
func call(method, path string, body any, timeout time.Duration) answer {
	var b []byte
	if body != nil {
		b = jsonBody(body)
	}
	send := func() answer {
		h := map[string]string{"Authorization": "Bearer " + token()}
		if body != nil {
			h["Content-Type"] = "application/json"
		}
		return do(method, path, h, b, timeout)
	}
	a := send()
	if a.err == nil && a.status == 401 && login() {
		a = send()
	}
	return a
}

func name(key string) string { return fmt.Sprintf("hydo-%s-%d", key, seed()) }

func domain(v string) string { return v + ".hydo.test" }

// eventsSite: the id of the website hydo-events, from init's file.
func eventsSite() string { return strings.Join(readLines(filepath.Join(keyDir, "events-site")), "") }

// siteIDs: key -> the id that the create's answer named, from the client's journal.
func siteIDs() map[string]string {
	out := map[string]string{}
	for _, l := range readLines(filepath.Join(keyDir, "ids")) {
		f := strings.Fields(l)
		if len(f) == 2 {
			out[f[0]] = f[1]
		}
	}
	return out
}

// website reads a website; status 404 when Umami has none.
func website(id string) (map[string]any, answer) {
	a := call("GET", "/api/websites/"+id, nil, 60*time.Second)
	if a.err == nil && a.status == 200 && strings.TrimSpace(string(a.body)) == "null" {
		// Umami answers 200 null for a website that it does not have (getWebsite)
		return nil, answer{status: 404, body: a.body}
	}
	if a.status != 200 || a.err != nil {
		return nil, a
	}
	m := a.obj()
	if m == nil {
		return nil, answer{status: a.status, body: a.body, err: fmt.Errorf("no JSON object")}
	}
	return m, a
}

// uuidOf makes a version 4 UUID from the seed, the command and a salt: the same run asks for the
// same ids.
func uuidOf(salt uint64) string {
	r := rand.New(rand.NewPCG(seed()^0x5eed, uint64(cmdID())<<8|salt))
	var b [16]byte
	for i := range b {
		b[i] = byte(r.IntN(256))
	}
	b[6] = b[6]&0x0f | 0x40
	b[8] = b[8]&0x3f | 0x80
	return fmt.Sprintf("%x-%x-%x-%x-%x", b[0:4], b[4:6], b[6:8], b[8:10], b[10:16])
}

// ---- init ----

func ready() int {
	a := do("GET", "/api/heartbeat", nil, nil, 5*time.Second)
	if a.err == nil && a.status == 200 {
		return 0
	}
	return 1
}

func initAll() int {
	os.MkdirAll(keyDir, 0o755)
	if len(readLines(filepath.Join(keyDir, "done"))) > 0 {
		fmt.Println("umc: init: done before")
		return 0
	}
	if len(readLines(filepath.Join(keyDir, "seed"))) == 0 {
		appendSynced(filepath.Join(keyDir, "seed"), os.Getenv("HYDO_SEED"))
	}
	if !login() {
		fmt.Println("umc: init: no login")
		return 1
	}
	if eventsSite() == "" {
		a := call("POST", "/api/websites", map[string]any{"name": name("events"), "domain": "events.hydo.test"}, 60*time.Second)
		id := str(a.obj(), "id")
		if a.err != nil || a.status != 200 || id == "" {
			fmt.Println("umc: init: website:", a.err, a.text())
			return 1
		}
		appendSynced(filepath.Join(keyDir, "events-site"), id)
	}
	appendSynced(filepath.Join(keyDir, "done"), "init")
	fmt.Println("umc: init: the login and the website", eventsSite())
	return 0
}

// ---- the workload ----

// serial: with the file /etc/umc-serial (the contrast's root), the two clients of a claim
// command run one after the other instead of at once.
func serial() bool {
	_, err := os.Stat("/etc/umc-serial")
	return err == nil
}

// opSave: the command's website. The create, then one or two edits of its domain, and in one
// command of four a delete. A write whose outcome is not certain ends the command.
func opSave() int {
	r := rng()
	key := "d" + strconv.Itoa(cmdID())
	seq := 1
	o := op{"p", key, seq, "v1"}
	begin(o)
	a := call("POST", "/api/websites", map[string]any{"name": name(key), "domain": domain("v1")}, 60*time.Second)
	oc, why := outcome(a)
	id := str(a.obj(), "id")
	if oc == "ack" && id == "" {
		oc, why = "unknown", "no id: "+a.text()
	}
	if oc == "ack" {
		appendSynced(filepath.Join(keyDir, "ids"), fmt.Sprintf("%s %s", key, id))
	}
	finish(o, oc, id, why)
	if oc != "ack" {
		return 0
	}
	edits := 1 + r.IntN(2)
	for i := 0; i < edits; i++ {
		time.Sleep(time.Duration(200+r.IntN(800)) * time.Millisecond)
		seq++
		o := op{"e", key, seq, "v" + strconv.Itoa(seq)}
		begin(o)
		a := call("POST", "/api/websites/"+id, map[string]any{"domain": domain(o.val)}, 60*time.Second)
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
		a := call("DELETE", "/api/websites/"+id, nil, 60*time.Second)
		oc, why := outcome(a)
		finish(o, oc, id, why)
	}
	return 0
}

// opSend: eight page views of the command on the website hydo-events, each with its own path
// /c<n>/<i>, from one visitor of the command (its own User-Agent). Each answer goes to the
// journal views: "<path> <outcome>".
func opSend() int {
	site := eventsSite()
	if site == "" {
		fmt.Fprintln(os.Stderr, "umc: send: no website hydo-events")
		return 0
	}
	r := rng()
	ua := fmt.Sprintf("%s hydo/%d", agent, cmdID())
	for i := 0; i < views; i++ {
		path := fmt.Sprintf("/c%d/%d", cmdID(), i)
		appendSynced(filepath.Join(keyDir, "views"), path+" unknown")
		hrec("v", cmdID(), "invoke", "send", "v", path)
		a := do("POST", "/api/send", map[string]string{"Content-Type": "application/json", "User-Agent": ua},
			jsonBody(map[string]any{"type": "event", "payload": map[string]any{
				"website": site, "hostname": "events.hydo.test", "url": path, "title": "hydo", "language": "en-US", "screen": "1920x1080",
			}}), 60*time.Second)
		oc, why := outcome(a)
		if oc == "ack" && a.obj()["beep"] != nil {
			oc, why = "failed", "taken for a bot: "+a.text()
		}
		appendSynced(filepath.Join(keyDir, "views"), path+" "+oc)
		hrec("v", cmdID(), map[string]string{"ack": "ok", "failed": "fail", "unknown": "info"}[oc], "send", "v", path)
		if oc == "ack" {
			event(eventPrefix + ".view_acked")
		} else {
			fmt.Fprintf(os.Stderr, "umc: view %s: %s: %s\n", path, oc, why)
			if oc == "unknown" {
				return 0
			}
		}
		time.Sleep(time.Duration(100+r.IntN(400)) * time.Millisecond)
	}
	return 0
}

// opClaim: two clients at once create an entity with one new id: a website and a link. Umami's
// ids share one namespace ("a caller-supplied id must not match any of them", src/lib/entity.ts),
// and each create refuses an id in use with 400 "ID already in use." Each answer goes to the
// journal claims: "<claim> <outcome> <kind> <id>".
func opClaim() int {
	id := uuidOf(1)
	var wg sync.WaitGroup
	for c := 0; c < 2; c++ {
		wg.Add(1)
		go func(c int) {
			defer wg.Done()
			claim := fmt.Sprintf("claim.%d.%d", cmdID(), c)
			hrec("c", cmdID()*2+c, "invoke", "claim", "c", claim)
			var a answer
			kind := "website"
			if c == 0 {
				a = call("POST", "/api/websites", map[string]any{"id": id, "name": name(fmt.Sprintf("c%d", cmdID())), "domain": "claim.hydo.test"}, 60*time.Second)
			} else {
				kind = "link"
				a = call("POST", "/api/links", map[string]any{"id": id, "name": name(fmt.Sprintf("c%d", cmdID())),
					"url": "https://claim.hydo.test/", "slug": fmt.Sprintf("hydo-slug-%d-%d", seed()%100000, cmdID())}, 60*time.Second)
			}
			oc, why := outcome(a)
			appendSynced(filepath.Join(keyDir, "claims"), fmt.Sprintf("%s %s %s %s", claim, oc, kind, id))
			hrec("c", cmdID()*2+c, map[string]string{"ack": "ok", "failed": "fail", "unknown": "info"}[oc], "claim", "c", claim)
			if oc != "ack" {
				fmt.Fprintf(os.Stderr, "umc: %s (%s %s): %s: %s\n", claim, kind, id, oc, why)
			}
		}(c)
		if serial() {
			wg.Wait()
		}
	}
	wg.Wait()
	return 0
}

// ---- the read-back ----

// noReadBack says why the read-back read nothing, on its output and on the console (the run's
// log keeps the console; the final command's output stays in the guest).
func noReadBack(f string, a ...any) int {
	line := "no read-back: " + fmt.Sprintf(f, a...)
	fmt.Println(line)
	if c, err := os.OpenFile("/dev/console", os.O_WRONLY, 0); err == nil {
		fmt.Fprintln(c, "umc: "+line)
		c.Close()
	}
	return 0
}

func waitServing(until time.Time) bool {
	for {
		if ready() == 0 {
			a := call("GET", "/api/websites/"+eventsSite(), nil, 20*time.Second)
			if a.err == nil && a.status == 200 {
				return true
			}
		}
		if time.Now().After(until) {
			return false
		}
		time.Sleep(3 * time.Second)
	}
}

// names lists the user's websites by name: key -> how many hold the name.
func names() (map[string]int, error) {
	out := map[string]int{}
	suffix := fmt.Sprintf("-%d", seed())
	for page := 1; page < 100; page++ {
		a := call("GET", fmt.Sprintf("/api/websites?page=%d&pageSize=100", page), nil, 60*time.Second)
		if a.err != nil || a.status != 200 {
			return nil, fmt.Errorf("GET /api/websites: %v %s", a.err, a.text())
		}
		var r struct {
			Data []struct {
				Name string `json:"name"`
			} `json:"data"`
			Count int `json:"count"`
		}
		if err := json.Unmarshal(a.body, &r); err != nil {
			return nil, err
		}
		for _, w := range r.Data {
			if strings.HasPrefix(w.Name, "hydo-d") && strings.HasSuffix(w.Name, suffix) {
				out[strings.TrimSuffix(strings.TrimPrefix(w.Name, "hydo-"), suffix)]++
			}
		}
		if len(r.Data) < 100 || page*100 >= r.Count {
			break
		}
	}
	return out, nil
}

func readBack() int {
	if !waitServing(time.Now().Add(300 * time.Second)) {
		return noReadBack("Umami did not answer within 300 s of the heal")
	}
	by, _ := opsByKey()
	ids := siteIDs()
	listed, err := names()
	if err != nil {
		return noReadBack("%v", err)
	}
	vals := map[string]string{}
	for k := range by {
		id, ok := ids[k]
		if !ok {
			if listed[k] > 0 {
				vals[k] = "v1"
			} else {
				vals[k] = "x"
			}
			continue
		}
		m, a := website(id)
		switch {
		case a.err == nil && (a.status == 404 || (a.status == 400 && strings.Contains(string(a.body), "not found"))):
			vals[k] = "x"
		case a.err == nil && a.status == 401 && listed[k] == 0:
			// a deleted website: Umami answers 401 for an id that the user cannot see
			vals[k] = "x"
		case a.err != nil || a.status != 200:
			return noReadBack("GET website %v: %v %v", id, a.err, a.text())
		case m["deletedAt"] != nil:
			vals[k] = "x"
		default:
			vals[k] = strings.TrimSuffix(str(m, "domain"), ".hydo.test")
		}
	}
	judge(func(k string) (string, int) {
		if vals[k] == "x" {
			return "x", listed[k]
		}
		return vals[k], max(1, listed[k])
	})
	return 0
}

// ---- the checks ----

// counted lists the page views of the website hydo-events: path -> how many events hold it.
func counted() (map[string]int, int, error) {
	out := map[string]int{}
	total := 0
	end := time.Now().Add(400*24*time.Hour).UnixMilli()
	for page := 1; page < 1000; page++ {
		a := call("GET", fmt.Sprintf("/api/websites/%s/events?startAt=0&endAt=%d&page=%d&pageSize=500", eventsSite(), end, page), nil, 120*time.Second)
		if a.err != nil || a.status != 200 {
			return nil, 0, fmt.Errorf("GET the events: %v %s", a.err, a.text())
		}
		var r struct {
			Data []struct {
				URLPath string `json:"urlPath"`
			} `json:"data"`
			Count int `json:"count"`
		}
		if err := json.Unmarshal(a.body, &r); err != nil {
			return nil, 0, err
		}
		for _, e := range r.Data {
			out[e.URLPath]++
			total++
		}
		if len(r.Data) < 500 || page*500 >= r.Count {
			break
		}
	}
	return out, total, nil
}

// checkViews: every page view that Umami acknowledged is counted once; a page view whose answer
// was unknown is counted at most once, and a refused one never.
func checkViews() int {
	if !waitServing(time.Now().Add(300 * time.Second)) {
		fmt.Println("umc: check views: Umami did not answer within 300 s of the heal")
		return 1
	}
	last := map[string]string{}
	for _, l := range readLines(filepath.Join(keyDir, "views")) {
		f := strings.Fields(l)
		if len(f) == 2 && !(f[1] == "unknown" && last[f[0]] != "" && last[f[0]] != "unknown") {
			last[f[0]] = f[1]
		}
	}
	got, total, err := counted()
	if err != nil {
		fmt.Println("umc: check views:", err)
		return 1
	}
	var paths []string
	for p := range last {
		paths = append(paths, p)
	}
	sort.Strings(paths)
	var lost, twice, refused []string
	acked := 0
	for _, p := range paths {
		switch oc, n := last[p], got[p]; {
		case oc == "ack" && n == 0:
			lost = append(lost, p)
		case n > 1:
			twice = append(twice, fmt.Sprintf("%s %d times (%s)", p, n, oc))
		case oc == "failed" && n > 0:
			refused = append(refused, p)
		}
		if last[p] == "ack" {
			acked++
		}
	}
	bad := 0
	if len(lost) > 0 {
		bad++
		fmt.Printf("umc: check views: %d acknowledged page views are not counted: %s\n", len(lost), strings.Join(lost, " "))
	}
	if len(twice) > 0 {
		bad++
		fmt.Printf("umc: check views: page views counted more than once: %s\n", strings.Join(twice, " "))
	}
	if len(refused) > 0 {
		bad++
		fmt.Printf("umc: check views: refused page views that are counted: %s\n", strings.Join(refused, " "))
	}
	if bad > 0 {
		return 1
	}
	fmt.Printf("umc: check views: %d acknowledged page views counted once (%d events in all)\n", acked, total)
	return 0
}

// checkIDs: no id names two entities. For each claim's id whose two creates were both
// acknowledged, Umami holds a website and a link with one id.
func checkIDs() int {
	type ans struct{ claim, kind string }
	acked := map[string][]ans{}
	last := map[string][]string{}
	for _, l := range readLines(filepath.Join(keyDir, "claims")) {
		f := strings.Fields(l)
		if len(f) == 4 {
			last[f[0]] = f
		}
	}
	for _, f := range last {
		if f[1] == "ack" {
			acked[f[3]] = append(acked[f[3]], ans{f[0], f[2]})
		}
	}
	var ids []string
	for id := range acked {
		ids = append(ids, id)
	}
	sort.Strings(ids)
	bad := 0
	for _, id := range ids {
		if len(acked[id]) > 1 {
			bad++
			var parts []string
			for _, x := range acked[id] {
				parts = append(parts, x.kind+" ("+x.claim+")")
			}
			sort.Strings(parts)
			if bad <= 12 {
				fmt.Printf("umc: check ids: Umami acknowledged two creates with the id %s: %s\n", id, strings.Join(parts, " and "))
			}
		}
	}
	if bad > 0 {
		fmt.Printf("umc: check ids: %d of %d ids name two entities\n", bad, len(ids))
		return 1
	}
	fmt.Printf("umc: check ids: %d ids, each acknowledged once\n", len(ids))
	return 0
}

func checkServes() int {
	a := call("POST", "/api/websites", map[string]any{"name": fmt.Sprintf("hydo-serves-%d", time.Now().UnixNano()%1000000), "domain": "serves.hydo.test"}, 60*time.Second)
	id := str(a.obj(), "id")
	if a.err != nil || a.status != 200 || id == "" {
		fmt.Println("umc: check serves: create:", a.err, a.text())
		return 1
	}
	if _, g := website(id); g.err != nil || g.status != 200 {
		fmt.Println("umc: check serves: read:", g.err, g.text())
		return 1
	}
	call("DELETE", "/api/websites/"+id, nil, 30*time.Second)
	return 0
}

func main() {
	arg := func(i int) string {
		if len(os.Args) > i {
			return os.Args[i]
		}
		return ""
	}
	var rc int
	switch arg(1) + " " + arg(2) {
	case "ready ":
		rc = ready()
	case "init ":
		rc = initAll()
	case "op save":
		rc = opSave()
	case "op send":
		rc = opSend()
	case "op claim":
		rc = opClaim()
	case "readback ":
		rc = readBack()
	case "check views":
		rc = checkViews()
	case "check ids":
		rc = checkIDs()
	case "check serves":
		rc = checkServes()
	default:
		fmt.Fprintln(os.Stderr, "usage: umc ready|init|op save|op send|op claim|readback|check views|check ids|check serves")
		rc = 2
	}
	os.Exit(rc)
}
