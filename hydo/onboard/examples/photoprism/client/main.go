// ppc is the test client of the PhotoPrism example: the workload's albums through PhotoPrism's
// HTTP API, the read-back and the checks.
//
//	ppc ready               PhotoPrism answers GET /api/v1/status with 200
//	ppc init                the login of the administrator (PHOTOPRISM_ADMIN_USER and _PASSWORD
//	                        of the Compose file)
//	ppc op save             one album of the command: its create, one or two edits of its
//	                        description, and in one command of four a delete
//	ppc op pair             the command's album, then two clients at once edit two different
//	                        fields of it (its caption and its notes)
//	ppc readback            the final: of the messages check: each album write's effect
//	ppc check pairs         each pair's album holds both edits that PhotoPrism acknowledged
//	ppc check serves        PhotoPrism saves a new album and shows it
//
// PhotoPrism listens on port 2342 of the address in $PPC_BASE (default below); its database is
// MariaDB. The client keeps the session's access token in /data/ppc/token.
//
// Keys and values. An album is the register d<n> (n is the command that made it), titled
// hydo-d<n>-<seed>. Its value is its description v<k>: k is the seq of the write that set it. The
// history w (a messages check) has one id per write, <letter>.<key>.<seq>.<value>:
//
//	create  p  POST /api/v1/albums with the title (value v1, the description v1 follows in the
//	           same command's first edit)
//	edit    e  PUT /api/v1/albums/<uid> with the description v<seq> only
//	delete  x  DELETE /api/v1/albums/<uid> (value x)
//
// Outcomes ($HYDO_ACKED, $HYDO_OUTCOMES "<id> ack|failed|unknown"): a 2xx acknowledges; a 4xx
// fails; every other answer, a timeout and no answer are unknown. A key whose write ended unknown
// takes no further writes. The pairs have their own journal (pairs).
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
	keyDir = "/data/ppc"
	user   = "admin"
	pass   = "insecure" // PHOTOPRISM_ADMIN_PASSWORD of the documentation's Compose file
	prog   = "ppc"
	// the prefix of the events of a reaction (A=pp.save_acked+<ms>:cut)
	eventPrefix = "pp"
)

var base = envDef("PPC_BASE", "http://10.89.0.11:2342")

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

// seed is the run's seed. init keeps it in /data/ppc/seed: the read-back, a final command, may run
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

// ---- PhotoPrism's API ----

// token is the access token that init or the last login stored; login makes a new one.
func token() string {
	b, _ := os.ReadFile(filepath.Join(keyDir, "token"))
	return strings.TrimSpace(string(b))
}

func login() bool {
	a := do("POST", "/api/v1/session", map[string]string{"Content-Type": "application/json"},
		jsonBody(map[string]any{"username": user, "password": pass}), 60*time.Second)
	t := str(a.obj(), "access_token")
	if a.err != nil || a.status != 200 || t == "" {
		fmt.Fprintln(os.Stderr, "ppc: login:", a.err, a.text())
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
		h := map[string]string{"Authorization": "Bearer " + token(), "X-Auth-Token": token()}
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

func title(key string) string { return fmt.Sprintf("hydo-%s-%d", key, seed()) }

// albumUIDs: key -> the uid that the create's answer named, from the client's journal.
func albumUIDs() map[string]string {
	out := map[string]string{}
	for _, l := range readLines(filepath.Join(keyDir, "ids")) {
		f := strings.Fields(l)
		if len(f) == 2 {
			out[f[0]] = f[1]
		}
	}
	return out
}

// album reads an album; status 404 when PhotoPrism has none.
func album(uid string) (map[string]any, answer) {
	a := call("GET", "/api/v1/albums/"+uid, nil, 60*time.Second)
	if a.status != 200 || a.err != nil {
		return nil, a
	}
	m := a.obj()
	if m == nil {
		return nil, answer{status: a.status, body: a.body, err: fmt.Errorf("no JSON object")}
	}
	return m, a
}

// create makes an album with a title; PhotoPrism answers 201, or 200 with an album of the same
// title that it had.
func create(t string) (answer, string) {
	a := call("POST", "/api/v1/albums", map[string]any{"Title": t}, 60*time.Second)
	return a, str(a.obj(), "UID")
}

// ---- init ----

func ready() int {
	a := do("GET", "/api/v1/status", nil, nil, 5*time.Second)
	if a.err == nil && a.status == 200 {
		return 0
	}
	return 1
}

func initAll() int {
	os.MkdirAll(keyDir, 0o755)
	if len(readLines(filepath.Join(keyDir, "done"))) > 0 {
		fmt.Println("ppc: init: done before")
		return 0
	}
	if len(readLines(filepath.Join(keyDir, "seed"))) == 0 {
		appendSynced(filepath.Join(keyDir, "seed"), os.Getenv("HYDO_SEED"))
	}
	if !login() {
		fmt.Println("ppc: init: no login")
		return 1
	}
	appendSynced(filepath.Join(keyDir, "done"), "init")
	fmt.Println("ppc: init: the login")
	return 0
}

// ---- the workload ----

// serial: with the file /etc/ppc-serial (the contrast's root), the two clients of a pair command
// run one after the other instead of at once.
func serial() bool {
	_, err := os.Stat("/etc/ppc-serial")
	return err == nil
}

// opSave: the command's album. The create with its title, then one or two edits of its
// description, and in one command of four a delete. A write whose outcome is not certain ends
// the command. The create's value is v1: an album made without a description reads back as v1.
func opSave() int {
	r := rng()
	key := "d" + strconv.Itoa(cmdID())
	seq := 1
	o := op{"p", key, seq, "v1"}
	begin(o)
	a, uid := create(title(key))
	oc, why := outcome(a)
	if oc == "ack" && uid == "" {
		oc, why = "unknown", "no UID: "+a.text()
	}
	if oc == "ack" {
		appendSynced(filepath.Join(keyDir, "ids"), fmt.Sprintf("%s %s", key, uid))
	}
	finish(o, oc, uid, why)
	if oc != "ack" {
		return 0
	}
	edits := 1 + r.IntN(2)
	for i := 0; i < edits; i++ {
		time.Sleep(time.Duration(200+r.IntN(800)) * time.Millisecond)
		seq++
		o := op{"e", key, seq, "v" + strconv.Itoa(seq)}
		begin(o)
		a := call("PUT", "/api/v1/albums/"+uid, map[string]any{"Description": o.val}, 60*time.Second)
		oc, why := outcome(a)
		finish(o, oc, uid, why)
		if oc != "ack" {
			return 0
		}
	}
	if r.IntN(4) == 0 {
		time.Sleep(time.Duration(200+r.IntN(800)) * time.Millisecond)
		seq++
		o := op{"x", key, seq, "x"}
		begin(o)
		a := call("DELETE", "/api/v1/albums/"+uid, nil, 60*time.Second)
		oc, why := outcome(a)
		finish(o, oc, uid, why)
	}
	return 0
}

// opPair: the command's album q<n>, then two clients at once: one sets its caption to c<n>, the
// other its notes to n<n>, each with a PUT of that one field, as PhotoPrism's web app sends only
// the changed fields of an album. Each answer goes to the journal pairs:
// "<id> <outcome> q<n> <uid> <field> <value>".
func opPair() int {
	key := "q" + strconv.Itoa(cmdID())
	a, uid := create(title(key))
	if a.err != nil || a.status/100 != 2 || uid == "" {
		fmt.Fprintln(os.Stderr, "ppc: pair: create:", a.err, a.text())
		return 0
	}
	fields := []string{"Caption", "Notes"}
	vals := []string{fmt.Sprintf("c%d", cmdID()), fmt.Sprintf("n%d", cmdID())}
	var wg sync.WaitGroup
	for c := 0; c < 2; c++ {
		wg.Add(1)
		go func(c int) {
			defer wg.Done()
			id := fmt.Sprintf("pair.%d.%d", cmdID(), c)
			hrec("q", cmdID()*2+c, "invoke", "edit", "q", id)
			a := call("PUT", "/api/v1/albums/"+uid, map[string]any{fields[c]: vals[c]}, 60*time.Second)
			oc, why := outcome(a)
			appendSynced(filepath.Join(keyDir, "pairs"), fmt.Sprintf("%s %s %s %s %s %s", id, oc, key, uid, fields[c], vals[c]))
			hrec("q", cmdID()*2+c, map[string]string{"ack": "ok", "failed": "fail", "unknown": "info"}[oc], "edit", "q", id)
			if oc == "ack" {
				event(eventPrefix + ".pair_acked")
			} else {
				fmt.Fprintf(os.Stderr, "ppc: %s: %s: %s\n", id, oc, why)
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

// consoleLine writes one line to the console, which the run's log keeps.
func consoleLine(line string) {
	if c, err := os.OpenFile("/dev/console", os.O_WRONLY, 0); err == nil {
		fmt.Fprintln(c, line)
		c.Close()
	}
}

// noReadBack says why the read-back read nothing, on its output and on the console (the run's
// log keeps the console; the final command's output stays in the guest).
func noReadBack(f string, a ...any) int {
	line := "no read-back: " + fmt.Sprintf(f, a...)
	fmt.Println(line)
	if c, err := os.OpenFile("/dev/console", os.O_WRONLY, 0); err == nil {
		fmt.Fprintln(c, "ppc: "+line)
		c.Close()
	}
	return 0
}

func waitServing(until time.Time) bool {
	for {
		if ready() == 0 {
			a := call("GET", "/api/v1/albums?count=1&type=album", nil, 20*time.Second)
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

// titles lists the albums by title: key -> how many hold the title.
func titles() (map[string]int, error) {
	out := map[string]int{}
	suffix := fmt.Sprintf("-%d", seed())
	for off := 0; off < 100000; off += 500 {
		a := call("GET", fmt.Sprintf("/api/v1/albums?count=500&offset=%d&type=album", off), nil, 60*time.Second)
		if a.err != nil || a.status != 200 {
			return nil, fmt.Errorf("GET /api/v1/albums: %v %s", a.err, a.text())
		}
		var r []struct {
			Title string `json:"Title"`
		}
		if err := json.Unmarshal(a.body, &r); err != nil {
			return nil, err
		}
		for _, x := range r {
			if strings.HasPrefix(x.Title, "hydo-d") && strings.HasSuffix(x.Title, suffix) {
				out[strings.TrimSuffix(strings.TrimPrefix(x.Title, "hydo-"), suffix)]++
			}
		}
		if len(r) < 500 {
			break
		}
	}
	return out, nil
}

func readBack() int {
	if !waitServing(time.Now().Add(300 * time.Second)) {
		return noReadBack("PhotoPrism did not answer within 300 s of the heal")
	}
	by, _ := opsByKey()
	ids := albumUIDs()
	listed, err := titles()
	if err != nil {
		return noReadBack("%v", err)
	}
	vals := map[string]string{}
	gone := 0
	for k := range by {
		uid, ok := ids[k]
		if !ok {
			if listed[k] > 0 {
				vals[k] = "v1"
			} else {
				vals[k] = "x"
			}
			continue
		}
		m, a := album(uid)
		if (a.err == nil && a.status == 404) || (m != nil && m["DeletedAt"] != nil) {
			gone++
			if gone <= 5 {
				// the console keeps why an album that the client did not delete reads as gone
				consoleLine(fmt.Sprintf("ppc: readback: %s (album %s) reads as gone: %s", k, uid, a.text()))
			}
		}
		switch {
		case a.err == nil && a.status == 404:
			vals[k] = "x"
		case a.err != nil || a.status != 200:
			return noReadBack("GET album %v: %v %v", uid, a.err, a.text())
		case m["DeletedAt"] != nil:
			vals[k] = "x"
		default:
			vals[k] = str(m, "Description")
			if vals[k] == "" {
				vals[k] = "v1"
			}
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

// checkPairs: each pair's album holds both edits that PhotoPrism acknowledged.
func checkPairs() int {
	if !waitServing(time.Now().Add(300 * time.Second)) {
		fmt.Println("ppc: check pairs: PhotoPrism did not answer within 300 s of the heal")
		return 1
	}
	last := map[string][]string{}
	for _, l := range readLines(filepath.Join(keyDir, "pairs")) {
		f := strings.Fields(l)
		if len(f) == 6 {
			last[f[0]] = f
		}
	}
	type edit struct{ id, field, val string }
	byAlbum := map[string][]edit{}
	label := map[string]string{}
	for _, f := range last {
		if f[1] == "ack" {
			byAlbum[f[3]] = append(byAlbum[f[3]], edit{f[0], f[4], f[5]})
			label[f[3]] = f[2]
		}
	}
	var uids []string
	for u := range byAlbum {
		uids = append(uids, u)
	}
	sort.Slice(uids, func(i, j int) bool { return label[uids[i]] < label[uids[j]] })
	bad, n, pairs := 0, 0, 0
	for _, u := range uids {
		m, a := album(u)
		if a.err != nil || a.status != 200 {
			fmt.Println("ppc: check pairs: GET album", u, a.err, a.text())
			return 1
		}
		if len(byAlbum[u]) == 2 {
			pairs++
		}
		for _, e := range byAlbum[u] {
			n++
			if got := str(m, e.field); got != e.val {
				bad++
				if bad <= 12 {
					fmt.Printf("ppc: check pairs: %s (album %s): the acknowledged edit %s set %s to %s, the album holds %q\n",
						label[u], u, e.id, e.field, e.val, got)
				}
			}
		}
	}
	if bad > 0 {
		fmt.Printf("ppc: check pairs: %d of %d acknowledged edits are lost (%d albums with both edits acknowledged)\n", bad, n, pairs)
		return 1
	}
	fmt.Printf("ppc: check pairs: %d acknowledged edits of %d albums are there\n", n, len(uids))
	return 0
}

func checkServes() int {
	a, uid := create(fmt.Sprintf("hydo-serves-%d", time.Now().UnixNano()%1000000))
	if a.err != nil || a.status/100 != 2 || uid == "" {
		fmt.Println("ppc: check serves: create:", a.err, a.text())
		return 1
	}
	if _, g := album(uid); g.err != nil || g.status != 200 {
		fmt.Println("ppc: check serves: read:", g.err, g.text())
		return 1
	}
	call("DELETE", "/api/v1/albums/"+uid, nil, 30*time.Second)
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
	case "op pair":
		rc = opPair()
	case "readback ":
		rc = readBack()
	case "check pairs":
		rc = checkPairs()
	case "check serves":
		rc = checkServes()
	default:
		fmt.Fprintln(os.Stderr, "usage: ppc ready|init|op save|op pair|readback|check pairs|check serves")
		rc = 2
	}
	os.Exit(rc)
}
