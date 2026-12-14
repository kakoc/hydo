// ncc is the test client of the NocoDB example: the setup, the workload's writes through NocoDB's
// REST API (/api/v2/), the read-back and the final checks.
//
//	ncc ready             NocoDB answers /api/v1/health
//	ncc init              the first user (sign-up), an API token, the base and the table
//	ncc op <kind>         one write of the history w; the composer's HYDO_* variables drive it
//	ncc readback          the final: of the messages check: each write's effect, read back
//	ncc check serves      NocoDB takes a new row
//	ncc api <METHOD> <path> [<json>]   one request (for a look by hand)
//
// NocoDB listens on 10.89.0.13:8080; the client signs in with the header xc-token.
//
// The table items has the columns key (text), val (number) and files (attachment). A row is a
// register: its key is r<n>, where n is the command that inserted it, and its value is "v" and
// its val while it exists, "x" when it does not. A bulk insert of command n inserts the rows
// b<n>.<j> in one request; its key b<n> has the value "all" when all its rows exist, "none" when
// none does, "part<m>" when m of them do. A row's attachment is the register f<n> whose value is
// the first 12 hex digits of the file's sha256 ("-" without one). The history w (a messages check)
// has one id per write, <letter>.<key>.<seq>.<value>:
//
//	insert   i  POST /api/v2/tables/<t>/records with one row
//	bulk     b  POST /api/v2/tables/<t>/records with 2 to 8 rows
//	update   u  PATCH /api/v2/tables/<t>/records {Id, val}
//	delete   x  DELETE /api/v2/tables/<t>/records {Id}
//	attach   a  POST /api/v2/storage/upload of a small file, then PATCH {Id, files: [it]}
//
// Outcomes ($HYDO_ACKED, $HYDO_OUTCOMES "<id> ack|failed|unknown"): a 2xx acknowledges; a 4xx
// fails; every other answer, a timeout and no answer are unknown. A key whose write ended unknown
// takes no further writes. NocoDB's API has no idempotency key, so no request is sent again.
package main

import (
	"bytes"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"io"
	"math/rand/v2"
	"mime/multipart"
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
	base     = "http://10.89.0.13:8080"
	stateDir = "/tmp/ncc"
	keyDir   = "/data/ncc"
	email    = "hydo@example.com"
	password = "Hydo-pass-1234"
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

func seed() uint64 { return uint64(atoiDef(os.Getenv("HYDO_SEED"), 0)) }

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

func syncDir(dir string) {
	if d, err := os.Open(dir); err == nil {
		syscall.Fsync(int(d.Fd()))
		d.Close()
	}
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
	syncDir(filepath.Dir(path))
}

func writeSynced(path string, b []byte) error {
	os.MkdirAll(filepath.Dir(path), 0o755)
	f, err := os.OpenFile(path, os.O_WRONLY|os.O_CREATE|os.O_TRUNC, 0o644)
	if err != nil {
		return err
	}
	f.Write(b)
	f.Sync()
	f.Close()
	syncDir(filepath.Dir(path))
	return nil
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
// (A=nc.insert_acked+<ms>:cut, hydo explore --reactive-at nc.insert_acked@20).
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

func (a answer) text() string {
	if a.err != nil {
		return a.err.Error()
	}
	s := strings.TrimSpace(string(a.body))
	if len(s) > 240 {
		s = s[:240] + "..."
	}
	return fmt.Sprintf("HTTP %d %s", a.status, s)
}

func (a answer) obj() map[string]any {
	var m map[string]any
	json.Unmarshal(a.body, &m)
	return m
}

// list gives the records of an answer that is a list or a page {results: [...]}.
func (a answer) list() []map[string]any {
	var xs []map[string]any
	if json.Unmarshal(a.body, &xs) == nil {
		return xs
	}
	m := a.obj()
	if rs, ok := m["results"].([]any); ok {
		for _, r := range rs {
			if o, ok := r.(map[string]any); ok {
				xs = append(xs, o)
			}
		}
	}
	return xs
}

func str(m map[string]any, k string) string {
	s, _ := m[k].(string)
	return s
}

func num(m map[string]any, k string) string {
	if f, ok := m[k].(float64); ok {
		return strconv.Itoa(int(f))
	}
	return ""
}

var client = &http.Client{Transport: &http.Transport{DisableKeepAlives: true}}

// conf gives what ncc init saved: the API token, the base's id and the table's id.
func conf() (string, string, string) {
	ls := readLines(filepath.Join(keyDir, "conf"))
	if len(ls) < 3 {
		return "", "", ""
	}
	return ls[0], ls[1], ls[2]
}

func send(method, url string, body io.Reader, ctype string, hdr map[string]string, timeout time.Duration) answer {
	req, err := http.NewRequest(method, url, body)
	if err != nil {
		return answer{err: err}
	}
	if ctype != "" {
		req.Header.Set("Content-Type", ctype)
	}
	req.Header.Set("Accept", "application/json")
	for k, v := range hdr {
		req.Header.Set(k, v)
	}
	c := *client
	c.Timeout = timeout
	res, err := c.Do(req)
	if err != nil {
		return answer{err: err}
	}
	defer res.Body.Close()
	b, err := io.ReadAll(res.Body)
	if err != nil {
		return answer{status: res.StatusCode, err: err}
	}
	return answer{status: res.StatusCode, body: b}
}

// api sends one request to /api/<path> with the saved API token.
func api(method, path string, body any, timeout time.Duration) answer {
	tok, _, _ := conf()
	return apiAs(map[string]string{"xc-token": tok}, method, path, body, timeout)
}

func apiAs(hdr map[string]string, method, path string, body any, timeout time.Duration) answer {
	var rd io.Reader
	ctype := ""
	if body != nil {
		b, _ := json.Marshal(body)
		rd = bytes.NewReader(b)
		ctype = "application/json"
	}
	return send(method, base+"/api/"+path, rd, ctype, hdr, timeout)
}

func records() string {
	_, _, t := conf()
	return "v2/tables/" + t + "/records"
}

// ---- the files' bytes ----

// fileText is the attached file of command n: its words come from the run's seed and n.
func fileText(n int) []byte {
	r := rand.New(rand.NewPCG(seed()^0x6e6f636f, uint64(n)))
	words := []string{"alpha", "beta", "gamma", "delta", "kappa", "sigma", "omega", "theta"}
	var b strings.Builder
	fmt.Fprintf(&b, "file of command %d\n", n)
	for i := 0; i < 200+r.IntN(400); i++ {
		b.WriteString(words[r.IntN(len(words))])
		b.WriteByte(" \n"[r.IntN(2)])
	}
	return []byte(b.String())
}

func sha12(b []byte) string {
	s := sha256.Sum256(b)
	return hex.EncodeToString(s[:])[:12]
}

// ---- the keys' state ----

// keyState is the client's view of a row: the last write's seq and value, its Id, and its
// attachment's seq and value.
type keyState struct {
	seq  int
	val  string
	id   string
	fseq int
	fval string
}

func lock(key string) bool {
	os.MkdirAll(filepath.Join(stateDir, "lock"), 0o755)
	f, err := os.OpenFile(filepath.Join(stateDir, "lock", key), os.O_CREATE|os.O_EXCL|os.O_WRONLY, 0o644)
	if err != nil {
		return false
	}
	f.Close()
	return true
}

func unlock(key string) { os.Remove(filepath.Join(stateDir, "lock", key)) }

func loadState(key string) (keyState, bool) {
	b, err := os.ReadFile(filepath.Join(stateDir, "keys", key))
	if err != nil {
		return keyState{}, false
	}
	f := strings.Fields(string(b))
	if len(f) != 5 {
		return keyState{}, false
	}
	return keyState{atoiDef(f[0], 0), f[1], f[2], atoiDef(f[3], 0), f[4]}, true
}

func saveState(key string, s keyState) {
	os.MkdirAll(filepath.Join(stateDir, "keys"), 0o755)
	os.WriteFile(filepath.Join(stateDir, "keys", key),
		[]byte(fmt.Sprintf("%d %s %s %d %s", s.seq, s.val, s.id, s.fseq, s.fval)), 0o644)
}

func retire(key string) { os.Remove(filepath.Join(stateDir, "keys", key)) }

func pickKey(r *rand.Rand, ok func(keyState) bool) (string, keyState) {
	ents, _ := os.ReadDir(filepath.Join(stateDir, "keys"))
	var ks []string
	for _, e := range ents {
		ks = append(ks, e.Name())
	}
	sort.Strings(ks)
	r.Shuffle(len(ks), func(i, j int) { ks[i], ks[j] = ks[j], ks[i] })
	for _, k := range ks {
		s, found := loadState(k)
		if !found || !ok(s) {
			continue
		}
		if lock(k) {
			if s2, found := loadState(k); found && ok(s2) {
				return k, s2
			}
			unlock(k)
		}
	}
	return "", keyState{}
}

func live(s keyState) bool { return s.val != "x" }

type op struct {
	kind, key string
	seq       int
	val       string
}

func (o op) id() string { return fmt.Sprintf("%s.%s.%d.%s", o.kind, o.key, o.seq, o.val) }

func parseID(id string) (op, bool) {
	p := strings.Split(id, ".")
	if len(p) != 4 || len(p[0]) != 1 || !strings.Contains("ibuxa", p[0]) {
		return op{}, false
	}
	return op{p[0], p[1], atoiDef(p[2], 0), p[3]}, true
}

func begin(o op) {
	appendLine(os.Getenv("HYDO_OUTCOMES"), o.id()+" unknown")
	hrec("w", cmdID(), "invoke", "send", "w", o.id())
}

// finish records the outcome; on an acknowledgement it saves the key's new state, on a failure
// the state before, and an unknown outcome retires the key.
func finish(o op, oc, why, dkey string, after, before keyState) {
	appendLine(os.Getenv("HYDO_OUTCOMES"), o.id()+" "+oc)
	switch oc {
	case "ack":
		appendLine(os.Getenv("HYDO_ACKED"), o.id())
		if dkey != "" {
			saveState(dkey, after)
		}
	case "failed":
		if dkey != "" && before.id != "" {
			saveState(dkey, before)
		}
	default:
		if dkey != "" {
			retire(dkey)
		}
	}
	t := map[string]string{"ack": "ok", "failed": "fail", "unknown": "info"}[oc]
	hrec("w", cmdID(), t, "send", "w", o.id())
	if oc == "ack" {
		event("nc.write_acked")
		if o.kind == "a" {
			event("nc.attach_acked")
		}
	} else {
		fmt.Fprintf(os.Stderr, "ncc: %s: %s: %s\n", o.id(), oc, why)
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

func runOp(kind string) int {
	r := rng()
	c := cmdID()
	if tok, _, t := conf(); tok == "" || t == "" {
		fmt.Println("ncc: no table (ncc init did not finish)")
		return 1
	}
	switch kind {
	case "insert":
		k := fmt.Sprintf("r%d", c)
		lock(k)
		defer unlock(k)
		v := 1 + r.IntN(999)
		o := op{"i", k, 1, fmt.Sprintf("v%d", v)}
		begin(o)
		a := api("POST", records(), map[string]any{"key": k, "val": v}, 15*time.Second)
		oc, why := outcome(a)
		after := keyState{1, o.val, num(a.obj(), "Id"), 0, "-"}
		if oc == "ack" && after.id == "" {
			finish(o, oc, why, "", after, keyState{})
			return 0
		}
		finish(o, oc, why, k, after, keyState{})
	case "bulk":
		k := fmt.Sprintf("b%d", c)
		n := 2 + r.IntN(7)
		var rows []map[string]any
		var vals []string
		for j := 0; j < n; j++ {
			v := 1 + r.IntN(999)
			rows = append(rows, map[string]any{"key": fmt.Sprintf("%s.%d", k, j), "val": v})
			vals = append(vals, strconv.Itoa(v))
		}
		// the rows and their values, for the read-back
		appendSynced(filepath.Join(keyDir, "bulks"), k+" "+strings.Join(vals, ","))
		o := op{"b", k, 1, "all"}
		begin(o)
		a := api("POST", records(), rows, 20*time.Second)
		oc, why := outcome(a)
		finish(o, oc, why, "", keyState{}, keyState{})
	case "update":
		k, st := pickKey(r, live)
		if k == "" {
			return 0
		}
		defer unlock(k)
		v := fmt.Sprintf("v%d", 1+r.IntN(999))
		after := st
		after.seq++
		after.val = v
		o := op{"u", k, after.seq, v}
		begin(o)
		a := api("PATCH", records(), map[string]any{"Id": atoiDef(st.id, 0), "val": atoiDef(v[1:], 0)}, 15*time.Second)
		oc, why := outcome(a)
		finish(o, oc, why, k, after, st)
	case "delete":
		k, st := pickKey(r, live)
		if k == "" {
			return 0
		}
		defer unlock(k)
		after := st
		after.seq++
		after.val = "x"
		o := op{"x", k, after.seq, "x"}
		begin(o)
		a := api("DELETE", records(), map[string]any{"Id": atoiDef(st.id, 0)}, 15*time.Second)
		oc, why := outcome(a)
		finish(o, oc, why, k, after, st)
	case "attach":
		k, st := pickKey(r, live)
		if k == "" {
			return 0
		}
		defer unlock(k)
		b := fileText(c)
		h := sha12(b)
		appendSynced(filepath.Join(keyDir, "sums"), fmt.Sprintf("a%d %s", c, h))
		after := st
		after.fseq++
		after.fval = h
		o := op{"a", "f" + strings.TrimPrefix(k, "r"), after.fseq, h}
		begin(o)
		var body bytes.Buffer
		mw := multipart.NewWriter(&body)
		fw, _ := mw.CreateFormFile("files", fmt.Sprintf("a%d.txt", c))
		fw.Write(b)
		mw.Close()
		tok, _, _ := conf()
		up := send("POST", base+"/api/v2/storage/upload?path=noco/hydo", &body, mw.FormDataContentType(),
			map[string]string{"xc-token": tok}, 20*time.Second)
		oc, why := outcome(up)
		if oc != "ack" {
			// the upload alone changes no row
			if oc == "unknown" {
				oc = "failed"
				why = "upload: " + why
			}
			finish(o, oc, why, k, st, st)
			return 0
		}
		var atts []any
		json.Unmarshal(up.body, &atts)
		if len(atts) == 0 {
			finish(o, "failed", "upload: no attachment in "+up.text(), k, st, st)
			return 0
		}
		a := api("PATCH", records(), map[string]any{"Id": atoiDef(st.id, 0), "files": atts[:1]}, 15*time.Second)
		oc, why = outcome(a)
		finish(o, oc, why, k, after, st)
	default:
		return 2
	}
	return 0
}

// ---- the read-back ----

func opsByKey() (map[string][]op, map[string]string) {
	by := map[string][]op{}
	oc := map[string]string{}
	for _, l := range readLines(os.Getenv("HYDO_OUTCOMES")) {
		f := strings.Fields(l)
		if len(f) != 2 {
			continue
		}
		o, ok := parseID(f[0])
		if !ok {
			continue
		}
		if _, seen := oc[f[0]]; !seen {
			by[o.key] = append(by[o.key], o)
		}
		oc[f[0]] = f[1]
	}
	for k := range by {
		sort.SliceStable(by[k], func(i, j int) bool { return by[k][i].seq < by[k][j].seq })
	}
	return by, oc
}

func waitServing(until time.Time) bool {
	for {
		a := api("GET", records()+"?limit=1", nil, 10*time.Second)
		if a.err == nil && a.status == 200 {
			return true
		}
		if time.Now().After(until) {
			return false
		}
		time.Sleep(3 * time.Second)
	}
}

type row struct {
	id, key, val string
	files        []any
}

// listRows lists every row of the table (pages of 1000).
func listRows() ([]row, bool) {
	var out []row
	for off := 0; off < 100000; off += 1000 {
		a := api("GET", fmt.Sprintf("%s?limit=1000&offset=%d", records(), off), nil, 60*time.Second)
		if a.err != nil || a.status != 200 {
			fmt.Println("list:", a.text())
			return nil, false
		}
		m := a.obj()
		ls, _ := m["list"].([]any)
		for _, x := range ls {
			o, _ := x.(map[string]any)
			files, _ := o["files"].([]any)
			out = append(out, row{num(o, "Id"), str(o, "key"), num(o, "val"), files})
		}
		pi, _ := m["pageInfo"].(map[string]any)
		if last, _ := pi["isLastPage"].(bool); last || len(ls) == 0 {
			return out, true
		}
	}
	return out, true
}

// download gives the first 12 hex digits of an attachment's sha256, "nofile" when NocoDB does
// not give its bytes, "?" when NocoDB did not answer.
func download(att any) string {
	m, _ := att.(map[string]any)
	tok, _, _ := conf()
	for _, k := range []string{"signedPath", "path"} {
		p := str(m, k)
		if p == "" {
			continue
		}
		a := send("GET", base+"/"+strings.TrimPrefix(p, "/"), nil, "", map[string]string{"xc-token": tok}, 30*time.Second)
		if a.err != nil {
			return "?"
		}
		if a.status == 200 {
			if len(a.body) == 0 {
				return "empty"
			}
			return sha12(a.body)
		}
		if a.status >= 500 {
			return "?"
		}
	}
	return "nofile"
}

func readBack() int {
	proc := 900
	by, oc := opsByKey()
	if !waitServing(time.Now().Add(300 * time.Second)) {
		fmt.Println("no read-back: NocoDB did not answer the table's list within 300 s of the heal")
		return 0
	}
	rows, ok := listRows()
	if !ok {
		fmt.Println("no read-back: the table's list did not answer")
		return 0
	}
	byKey := map[string][]row{}
	for _, rw := range rows {
		byKey[rw.key] = append(byKey[rw.key], rw)
	}
	bulks := map[string][]string{}
	for _, l := range readLines(filepath.Join(keyDir, "bulks")) {
		if f := strings.Fields(l); len(f) == 2 {
			bulks[f[0]] = strings.Split(f[1], ",")
		}
	}
	var keys []string
	for k := range by {
		keys = append(keys, k)
	}
	sort.Strings(keys)
	odd := 0
	say := func(f string, a ...any) {
		if odd++; odd <= 15 {
			fmt.Printf(f+"\n", a...)
		}
	}
	var ids, items []string
	judge := func(k string, ops []op, v, none string) {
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
			cand[none] = true
		}
		for i, o := range ops {
			if i > lastAck && oc[o.id()] == "unknown" {
				cand[o.val] = true
			}
		}
		for i, o := range ops {
			it := o.id()
			switch oc[o.id()] {
			case "ack":
				it += ";s=ok"
				if i == lastAck && v != "" {
					if v == o.val {
						it += ";f=1"
					} else if !cand[v] {
						it += ";f=0;e=" + enc("the row is "+v)
					}
				}
			case "failed":
				it += ";s=fail;e=refused"
			default:
				it += ";s=info"
			}
			ids, items = append(ids, o.id()), append(items, it)
		}
		if v != "" && !cand[v] {
			var cs []string
			for x := range cand {
				cs = append(cs, x)
			}
			sort.Strings(cs)
			say("%s is %s, which no acknowledged or unknown write left (expected %s)", k, v, strings.Join(cs, " or "))
		}
	}
	cur := map[string]row{}
	for _, k := range keys {
		switch {
		case strings.HasPrefix(k, "r"):
			rs := byKey[k]
			v := ""
			switch {
			case len(rs) == 0:
				v = "x"
			case len(rs) > 1:
				v = fmt.Sprintf("dup%d", len(rs))
				say("%s: %d rows hold it", k, len(rs))
			default:
				cur[k] = rs[0]
				v = "v" + rs[0].val
			}
			judge(k, by[k], v, "x")
		case strings.HasPrefix(k, "b"):
			want := bulks[k]
			n, wrong := 0, 0
			for j, w := range want {
				rs := byKey[fmt.Sprintf("%s.%d", k, j)]
				if len(rs) > 0 {
					n++
				}
				if len(rs) > 1 || (len(rs) == 1 && rs[0].val != w) {
					wrong++
				}
			}
			v := "all"
			switch {
			case len(want) == 0:
				v = ""
				say("%s: no rows recorded", k)
			case wrong > 0:
				v = fmt.Sprintf("wrong%d", wrong)
				say("%s: %d of its rows appear twice or with another value", k, wrong)
			case n == 0:
				v = "none"
			case n < len(want):
				v = fmt.Sprintf("part%d", n)
				say("%s: %d of its %d rows exist", k, n, len(want))
			}
			judge(k, by[k], v, "none")
		}
	}
	for _, k := range keys {
		if !strings.HasPrefix(k, "f") {
			continue
		}
		rk := "r" + strings.TrimPrefix(k, "f")
		v := ""
		if rw, ok := cur[rk]; ok {
			if len(rw.files) == 0 {
				v = "-"
			} else {
				v = download(rw.files[0])
				if v == "?" {
					v = ""
				}
			}
		}
		judge(k, by[k], v, "-")
	}
	for i := 0; i < len(items); i += 20 {
		j := min(i+20, len(items))
		hrec("w", proc, "invoke", append([]string{"status", "w"}, ids[i:j]...)...)
		hrec("w", proc, "ok", append([]string{"status", "w"}, items[i:j]...)...)
	}
	fmt.Printf("read back %d writes of %d keys (%d rows listed)\n", len(items), len(keys), len(rows))
	return 0
}

// ---- the checks, the setup ----

// checkServes: a row with the key "serves" exists or is inserted now.
func checkServes() int {
	a := api("GET", records()+"?where=(key,eq,serves)&limit=1", nil, 20*time.Second)
	if a.status == 200 {
		if ls, _ := a.obj()["list"].([]any); len(ls) > 0 {
			return 0
		}
	}
	b := api("POST", records(), map[string]any{"key": "serves", "val": 1}, 20*time.Second)
	if b.status == 200 {
		return 0
	}
	fmt.Println("serves:", a.text(), b.text())
	return 1
}

func cmdReady() int {
	a := send("GET", base+"/api/v1/health", nil, "", nil, 4*time.Second)
	if a.err == nil && a.status == 200 {
		return 0
	}
	return 1
}

func cmdInit() int {
	deadline := time.Now().Add(600 * time.Second)
	for cmdReady() != 0 {
		if time.Now().After(deadline) {
			fmt.Println("NocoDB did not answer /api/v1/health within 600 s")
			return 1
		}
		time.Sleep(2 * time.Second)
	}
	cred := map[string]any{"email": email, "password": password}
	a := apiAs(nil, "POST", "v1/auth/user/signup", cred, 60*time.Second)
	jwt := str(a.obj(), "token")
	if jwt == "" {
		a = apiAs(nil, "POST", "v1/auth/user/signin", cred, 60*time.Second)
		jwt = str(a.obj(), "token")
	}
	if jwt == "" {
		fmt.Println("sign-up:", a.text())
		return 1
	}
	auth := map[string]string{"xc-auth": jwt}
	t := apiAs(auth, "POST", "v1/tokens", map[string]any{"description": "hydo"}, 60*time.Second)
	tok := str(t.obj(), "token")
	if tok == "" {
		fmt.Println("token:", t.text())
		return 1
	}
	hdr := map[string]string{"xc-token": tok}
	b := apiAs(hdr, "POST", "v2/meta/bases", map[string]any{"title": "hydo"}, 120*time.Second)
	bid := str(b.obj(), "id")
	if bid == "" {
		fmt.Println("base:", b.text())
		return 1
	}
	cols := []map[string]any{
		{"column_name": "id", "title": "Id", "uidt": "ID"},
		{"column_name": "key", "title": "key", "uidt": "SingleLineText"},
		{"column_name": "val", "title": "val", "uidt": "Number"},
		{"column_name": "files", "title": "files", "uidt": "Attachment"},
	}
	tb := apiAs(hdr, "POST", "v2/meta/bases/"+bid+"/tables", map[string]any{"table_name": "items", "title": "items", "columns": cols}, 120*time.Second)
	tid := str(tb.obj(), "id")
	if tid == "" {
		fmt.Println("table:", tb.text())
		return 1
	}
	if err := writeSynced(filepath.Join(keyDir, "conf"), []byte(tok+"\n"+bid+"\n"+tid+"\n")); err != nil {
		fmt.Println(err)
		return 1
	}
	fmt.Println("base:", bid, "table:", tid)
	return 0
}

func main() {
	if len(os.Args) < 2 {
		fmt.Fprintln(os.Stderr, "usage: ncc ready|init|op|readback|check|api ...")
		os.Exit(2)
	}
	var rc int
	switch os.Args[1] {
	case "ready":
		rc = cmdReady()
	case "init":
		rc = cmdInit()
	case "op":
		rc = runOp(os.Args[2])
	case "readback":
		rc = readBack()
	case "check":
		switch os.Args[2] {
		case "serves":
			rc = checkServes()
		default:
			rc = 2
		}
	case "api":
		var body any
		if len(os.Args) > 4 {
			json.Unmarshal([]byte(os.Args[4]), &body)
		}
		fmt.Println(api(os.Args[2], os.Args[3], body, 30*time.Second).text())
	default:
		rc = 2
	}
	os.Exit(rc)
}
