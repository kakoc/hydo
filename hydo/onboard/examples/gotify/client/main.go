// gtc is the test client of the Gotify example: the workload's applications and messages
// through Gotify's REST API, the read-back and the checks.
//
//	gtc ready               Gotify answers GET /health with a green database
//	gtc init                the application hydo (its token in /data/gtc/app), as the user
//	                        admin of the Compose file
//	gtc op save             one application of the command: its create, one or two edits of its
//	                        description, and one to three messages, of which one in three is
//	                        deleted again (the composer's HYDO_* variables)
//	gtc readback            the final: of the messages check: each write's effect, read back
//	gtc check paging        the message list, read page by page with since=, holds every message
//	                        once, newest first, and agrees with each application's own list
//	gtc check serves        Gotify takes a new message and lists it
//
// Gotify listens on 10.89.0.11:80. Keys and values:
//
//	a<n>     the application of command n, named hydo-a<n>-<seed>; its value is its
//	         description v<k>
//	m<n>x<i> message i of command n, titled hydo-m<n>x<i>-<seed>, in the application hydo;
//	         its value is its text v1, or x once deleted
//
// The history w (a messages check) has one id per write, <letter>.<key>.<seq>.<value>:
//
//	create  p  POST /application or POST /message (value v1)
//	edit    e  PUT /application/<id> (value v<seq>)
//	delete  x  DELETE /message/<id> (value x)
//
// Outcomes ($HYDO_ACKED, $HYDO_OUTCOMES "<id> ack|failed|unknown"): a 2xx acknowledges; a 4xx
// fails; every other answer, a timeout and no answer are unknown. A key whose write ended unknown
// takes no further writes. A create is never sent again: Gotify chooses the id, so a second try
// would make a second object.
package main

import (
	"bytes"
	"encoding/base64"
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
	base   = "http://10.89.0.11:80"
	keyDir = "/data/gtc"
	user   = "admin"
	pass   = "admin" // GOTIFY_DEFAULTUSER_PASS of the Compose file
	prog   = "gtc"
	// the prefix of the events of a reaction (A=gt.save_acked+<ms>:cut)
	eventPrefix = "gt"
)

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

// seed is the run's seed. init keeps it in /data/gtc/seed: the read-back, a final command, may run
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
// (A=gt.save_acked+<ms>:cut, hydo explore --reactive-at gt.save_acked@20).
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

// ---- the API ----

func basicAuth() string {
	return "Basic " + base64.StdEncoding.EncodeToString([]byte(user+":"+pass))
}

// call sends one request as the user admin.
func call(method, path string, body any, timeout time.Duration) answer {
	h := map[string]string{"Authorization": basicAuth()}
	var b []byte
	if body != nil {
		b = jsonBody(body)
		h["Content-Type"] = "application/json"
	}
	return do(method, path, h, b, timeout)
}

func appToken() string {
	l := readLines(filepath.Join(keyDir, "app"))
	if len(l) == 0 {
		return ""
	}
	f := strings.Fields(l[0])
	if len(f) != 2 {
		return ""
	}
	return f[1]
}

func appID() string {
	l := readLines(filepath.Join(keyDir, "app"))
	if len(l) == 0 {
		return ""
	}
	return strings.Fields(l[0])[0]
}

func name(key string) string { return fmt.Sprintf("hydo-%s-%d", key, seed()) }

// ---- init ----

func ready() int {
	a := do("GET", "/health", nil, nil, 5*time.Second)
	if a.err == nil && a.status == 200 && strings.Contains(string(a.body), `"database":"green"`) {
		return 0
	}
	return 1
}

func initAll() int {
	os.MkdirAll(keyDir, 0o755)
	if appToken() != "" {
		fmt.Println("gtc: init: done before")
		return 0
	}
	appendSynced(filepath.Join(keyDir, "seed"), os.Getenv("HYDO_SEED"))
	a := call("POST", "/application", map[string]any{"name": "hydo", "description": "the workload's messages"}, 30*time.Second)
	o := a.obj()
	tok := str(o, "token")
	id, _ := o["id"].(float64)
	if a.err != nil || a.status != 200 || tok == "" {
		fmt.Println("gtc: init: application:", a.err, a.text())
		return 1
	}
	appendSynced(filepath.Join(keyDir, "app"), fmt.Sprintf("%d %s", int(id), tok))
	fmt.Println("gtc: init: application", int(id))
	return 0
}

// ---- the workload ----

func numID(a answer) string {
	if id, ok := a.obj()["id"].(float64); ok {
		return strconv.Itoa(int(id))
	}
	return ""
}

// opSave: the command's application (a create, then one or two edits of its description) and one
// to three messages, one in three deleted again. A write whose outcome is not certain ends the
// writes of its key.
func opSave() int {
	r := rng()
	n := strconv.Itoa(cmdID())
	ak := "a" + n
	o := op{"p", ak, 1, "v1"}
	begin(o)
	a := call("POST", "/application", map[string]any{"name": name(ak), "description": "v1"}, 30*time.Second)
	oc, why := outcome(a)
	aid := numID(a)
	if oc == "ack" && aid == "" {
		oc, why = "unknown", "no id in the answer: "+a.text()
	}
	finish(o, oc, aid, why)
	msgs := 1 + r.IntN(3)
	appOK := oc == "ack"
	seq := 1
	for i := 0; i < msgs; i++ {
		time.Sleep(time.Duration(100+r.IntN(500)) * time.Millisecond)
		if appOK && r.IntN(2) == 0 {
			seq++
			o := op{"e", ak, seq, "v" + strconv.Itoa(seq)}
			begin(o)
			a := call("PUT", "/application/"+aid, map[string]any{"name": name(ak), "description": o.val}, 30*time.Second)
			oc, why := outcome(a)
			finish(o, oc, aid, why)
			appOK = oc == "ack"
		}
		mk := fmt.Sprintf("m%sx%d", n, i)
		o := op{"p", mk, 1, "v1"}
		begin(o)
		a := do("POST", "/message", map[string]string{"X-Gotify-Key": appToken(), "Content-Type": "application/json"},
			jsonBody(map[string]any{"title": name(mk), "message": "v1", "priority": 5}), 30*time.Second)
		oc, why := outcome(a)
		mid := numID(a)
		if oc == "ack" && mid == "" {
			oc, why = "unknown", "no id in the answer: "+a.text()
		}
		finish(o, oc, mid, why)
		if oc == "ack" && r.IntN(3) == 0 {
			time.Sleep(time.Duration(100+r.IntN(500)) * time.Millisecond)
			o := op{"x", mk, 2, "x"}
			begin(o)
			a := call("DELETE", "/message/"+mid, nil, 30*time.Second)
			oc, why := outcome(a)
			finish(o, oc, mid, why)
		}
	}
	return 0
}

// ---- the read-back ----

func waitServing(until time.Time) bool {
	for {
		if ready() == 0 {
			a := call("GET", "/current/user", nil, 10*time.Second)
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

type message struct {
	ID    int    `json:"id"`
	AppID int    `json:"appid"`
	Title string `json:"title"`
	Text  string `json:"message"`
}

// allMessages reads a message list page by page (since= the last page's next id).
func allMessages(path string) ([]message, error) {
	var out []message
	since := 0
	for page := 0; page < 1000; page++ {
		p := path + "?limit=50"
		if since > 0 {
			p += "&since=" + strconv.Itoa(since)
		}
		a := call("GET", p, nil, 60*time.Second)
		if a.err != nil || a.status != 200 {
			return nil, fmt.Errorf("GET %s: %v %s", p, a.err, a.text())
		}
		var pg struct {
			Messages []message `json:"messages"`
			Paging   struct {
				Since int `json:"since"`
				Size  int `json:"size"`
			} `json:"paging"`
		}
		if err := json.Unmarshal(a.body, &pg); err != nil {
			return nil, fmt.Errorf("GET %s: %v", p, err)
		}
		out = append(out, pg.Messages...)
		if pg.Paging.Since == 0 || len(pg.Messages) == 0 {
			return out, nil
		}
		since = pg.Paging.Since
	}
	return out, fmt.Errorf("GET %s: more than 1000 pages", path)
}

type application struct {
	ID          int    `json:"id"`
	Name        string `json:"name"`
	Description string `json:"description"`
}

func readBack() int {
	if !waitServing(time.Now().Add(300 * time.Second)) {
		fmt.Println("no read-back: Gotify did not answer within 300 s of the heal")
		return 0
	}
	a := call("GET", "/application", nil, 60*time.Second)
	var apps []application
	if a.err != nil || a.status != 200 || json.Unmarshal(a.body, &apps) != nil {
		fmt.Println("no read-back: GET /application:", a.err, a.text())
		return 0
	}
	msgs, err := allMessages("/message")
	if err != nil {
		fmt.Println("no read-back:", err)
		return 0
	}
	vals := map[string][]string{}
	suffix := fmt.Sprintf("-%d", seed())
	keyOf := func(s string) (string, bool) {
		if !strings.HasPrefix(s, "hydo-") || !strings.HasSuffix(s, suffix) {
			return "", false
		}
		return strings.TrimSuffix(strings.TrimPrefix(s, "hydo-"), suffix), true
	}
	for _, ap := range apps {
		if k, ok := keyOf(ap.Name); ok {
			vals[k] = append(vals[k], ap.Description)
		}
	}
	for _, m := range msgs {
		if k, ok := keyOf(m.Title); ok {
			vals[k] = append(vals[k], m.Text)
		}
	}
	judge(func(k string) (string, int) {
		v := vals[k]
		switch len(v) {
		case 0:
			return "x", 0
		case 1:
			return v[0], 1
		}
		return fmt.Sprintf("dup%d", len(v)), len(v)
	})
	return 0
}

// ---- the checks ----

// checkPaging: the client's message list, read page by page, is newest first with each message
// once, and the application hydo's own list holds the same messages of that application.
func checkPaging() int {
	if !waitServing(time.Now().Add(300 * time.Second)) {
		fmt.Println("gtc: check paging: Gotify did not answer within 300 s of the heal")
		return 1
	}
	all, err := allMessages("/message")
	if err != nil {
		fmt.Println("gtc: check paging:", err)
		return 1
	}
	bad := 0
	seen := map[int]bool{}
	mine := map[int]bool{}
	app := atoiDef(appID(), -1)
	for i, m := range all {
		if seen[m.ID] {
			bad++
			fmt.Printf("gtc: check paging: message %d is listed twice\n", m.ID)
		}
		seen[m.ID] = true
		if i > 0 && all[i-1].ID <= m.ID {
			bad++
			fmt.Printf("gtc: check paging: message %d follows %d (newest first)\n", m.ID, all[i-1].ID)
		}
		if m.AppID == app {
			mine[m.ID] = true
		}
	}
	if app >= 0 {
		own, err := allMessages("/application/" + strconv.Itoa(app) + "/message")
		if err != nil {
			fmt.Println("gtc: check paging:", err)
			return 1
		}
		got := map[int]bool{}
		for _, m := range own {
			got[m.ID] = true
			if !mine[m.ID] {
				bad++
				fmt.Printf("gtc: check paging: message %d is in the application's list only\n", m.ID)
			}
		}
		for id := range mine {
			if !got[id] {
				bad++
				fmt.Printf("gtc: check paging: message %d is in the user's list only\n", id)
			}
		}
	}
	if bad > 0 {
		return 1
	}
	fmt.Printf("gtc: check paging: %d messages, each once, newest first\n", len(all))
	return 0
}

func checkServes() int {
	t := fmt.Sprintf("hydo-serves-%d", time.Now().UnixNano()%1000000)
	a := do("POST", "/message", map[string]string{"X-Gotify-Key": appToken(), "Content-Type": "application/json"},
		jsonBody(map[string]any{"title": t, "message": "s", "priority": 1}), 20*time.Second)
	id := numID(a)
	if a.err != nil || a.status != 200 || id == "" {
		fmt.Println("gtc: check serves: message:", a.err, a.text())
		return 1
	}
	g := call("GET", "/message?limit=5", nil, 20*time.Second)
	if g.err != nil || g.status != 200 || !strings.Contains(string(g.body), t) {
		fmt.Println("gtc: check serves: list:", g.err, g.text())
		return 1
	}
	call("DELETE", "/message/"+id, nil, 20*time.Second)
	return 0
}

func main() {
	if len(os.Args) < 2 {
		fmt.Fprintln(os.Stderr, "usage: gtc ready|init|op save|readback|check paging|check serves")
		os.Exit(2)
	}
	var rc int
	switch os.Args[1] {
	case "ready":
		rc = ready()
	case "init":
		rc = initAll()
	case "op":
		if len(os.Args) > 2 && os.Args[2] == "save" {
			rc = opSave()
		} else {
			rc = 2
		}
	case "readback":
		rc = readBack()
	case "check":
		switch {
		case len(os.Args) > 2 && os.Args[2] == "paging":
			rc = checkPaging()
		case len(os.Args) > 2 && os.Args[2] == "serves":
			rc = checkServes()
		default:
			rc = 2
		}
	default:
		rc = 2
	}
	os.Exit(rc)
}
