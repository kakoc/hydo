// brc is the test client of the Baserow example: the workload's rows through Baserow's REST API,
// the read-back and the checks.
//
//	brc ready               the backend answers GET /api/_health/ with 200
//	brc init                the first user, the workspace hydo, its database, the tables notes,
//	                        projects (p0 to p9 and the count field tasks) and tasks (the link
//	                        field project)
//	brc op save             one row of the command in notes: its create, one or two edits, and in
//	                        one command of four a delete
//	brc op link             two clients at once each add a task linked to one project
//	brc readback            the final: of the messages check: each row write's effect
//	brc check links         each project's count field counts its linked tasks, and every
//	                        acknowledged task is linked
//	brc check serves        Baserow saves a new row and shows it
//
// Baserow is reached through its Caddy at 10.89.0.11:80, with the Host header localhost, as
// BASEROW_PUBLIC_URL names it. The client signs in as the first user, whom init makes, and keeps
// the JSON web token in /data/brc/token.
//
// Keys and values. A row of notes is the register r<n> (n is the command that made it), named
// hydo-r<n>-<seed>. Its value is its field Notes, v<k>: k is the seq of the write that set it. The
// history w (a messages check) has one id per write, <letter>.<key>.<seq>.<value>:
//
//	create  p  POST /api/database/rows/table/<notes>/ (value v1)
//	edit    e  PATCH /api/database/rows/table/<notes>/<row>/ with Notes only (value v<seq>)
//	delete  x  DELETE /api/database/rows/table/<notes>/<row>/ (value x)
//
// Outcomes ($HYDO_ACKED, $HYDO_OUTCOMES "<id> ack|failed|unknown"): a 2xx acknowledges; a 4xx
// fails; every other answer, a timeout and no answer are unknown. A key whose write ended unknown
// takes no further writes. The linked tasks have their own journal (links).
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
	base     = "http://10.89.0.11:80"
	host     = "localhost"
	keyDir   = "/data/brc"
	email    = "hydo@example.com"
	pass     = "hydo-Baserow-1" // the first user's password, set by init
	prog     = "brc"
	projects = 10 // the projects p0 to p9
	// the prefix of the events of a reaction (A=br.save_acked+<ms>:cut)
	eventPrefix = "br"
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

// seed is the run's seed. init keeps it in /data/brc/seed: the read-back, a final command, may run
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
// (A=br.save_acked+<ms>:cut, hydo explore --reactive-at br.save_acked@20).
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
	req.Host = host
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




func token() string {
	b, _ := os.ReadFile(filepath.Join(keyDir, "token"))
	return strings.TrimSpace(string(b))
}

func keepToken(t string) {
	appendSynced(filepath.Join(keyDir, "token.new"), t)
	os.Rename(filepath.Join(keyDir, "token.new"), filepath.Join(keyDir, "token"))
}

func login() bool {
	a := do("POST", "/api/user/token-auth/", map[string]string{"Content-Type": "application/json"},
		jsonBody(map[string]any{"email": email, "password": pass}), 60*time.Second)
	t := str(a.obj(), "access_token")
	if a.err != nil || a.status != 200 || t == "" {
		fmt.Fprintln(os.Stderr, "brc: login:", a.err, a.text())
		return false
	}
	keepToken(t)
	return true
}

// call sends one request with the token; on 401 it signs in once and sends it again (a request
// that got 401 did nothing). The access token lives 10 minutes.
func call(method, path string, body any, timeout time.Duration) answer {
	var b []byte
	if body != nil {
		b = jsonBody(body)
	}
	send := func() answer {
		h := map[string]string{"Authorization": "JWT " + token()}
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

func num(m map[string]any, k string) int {
	if f, ok := m[k].(float64); ok {
		return int(f)
	}
	return 0
}

// conf: the ids that init stored, "<name> <id>" per line (workspace, database, notes, projects,
// tasks, the fields, p0 to p9).
func conf() map[string]int {
	out := map[string]int{}
	for _, l := range readLines(filepath.Join(keyDir, "conf")) {
		f := strings.Fields(l)
		if len(f) == 2 {
			out[f[0]] = atoiDef(f[1], 0)
		}
	}
	return out
}

func keep(k string, id int) { appendSynced(filepath.Join(keyDir, "conf"), fmt.Sprintf("%s %d", k, id)) }

func rowsPath(table int) string {
	return fmt.Sprintf("/api/database/rows/table/%d/", table)
}

func rowPath(table, row int) string {
	return fmt.Sprintf("/api/database/rows/table/%d/%d/?user_field_names=true", table, row)
}

// rowIDs: key -> the row id that the create's answer named, from the client's journal.
func rowIDs() map[string]int {
	out := map[string]int{}
	for _, l := range readLines(filepath.Join(keyDir, "ids")) {
		f := strings.Fields(l)
		if len(f) == 2 {
			out[f[0]] = atoiDef(f[1], 0)
		}
	}
	return out
}

// ---- init ----

func ready() int {
	a := do("GET", "/api/_health/", nil, nil, 5*time.Second)
	if a.err == nil && a.status == 200 {
		return 0
	}
	return 1
}

// step runs one create of init once: its id is kept in conf under k.
func step(k, method, path string, body any) bool {
	if conf()[k] != 0 {
		return true
	}
	a := call(method, path, body, 120*time.Second)
	id := num(a.obj(), "id")
	if a.err != nil || a.status != 200 || id == 0 {
		fmt.Println("brc: init:", k, a.err, a.text())
		return false
	}
	keep(k, id)
	return true
}

func fieldID(table int, fname string) int {
	a := call("GET", fmt.Sprintf("/api/database/fields/table/%d/", table), nil, 60*time.Second)
	var fs []struct {
		ID   int    `json:"id"`
		Name string `json:"name"`
	}
	json.Unmarshal(a.body, &fs)
	for _, f := range fs {
		if f.Name == fname {
			return f.ID
		}
	}
	return 0
}

func initAll() int {
	os.MkdirAll(keyDir, 0o755)
	if len(readLines(filepath.Join(keyDir, "done"))) > 0 {
		fmt.Println("brc: init: done before")
		return 0
	}
	if len(readLines(filepath.Join(keyDir, "seed"))) == 0 {
		appendSynced(filepath.Join(keyDir, "seed"), os.Getenv("HYDO_SEED"))
	}
	if token() == "" || !login() {
		a := do("POST", "/api/user/", map[string]string{"Content-Type": "application/json"}, jsonBody(map[string]any{
			"name": "hydo", "email": email, "password": pass, "authenticate": true,
		}), 120*time.Second)
		if a.err != nil || a.status != 200 {
			fmt.Println("brc: init: the first user:", a.err, a.text())
			return 1
		}
		if t := str(a.obj(), "access_token"); t != "" {
			keepToken(t)
		} else if !login() {
			fmt.Println("brc: init: no token after the sign-up")
			return 1
		}
	}
	if !step("workspace", "POST", "/api/workspaces/", map[string]any{"name": "hydo"}) {
		return 1
	}
	c := conf()
	if !step("database", "POST", fmt.Sprintf("/api/applications/workspace/%d/", c["workspace"]), map[string]any{"type": "database", "name": "hydo"}) {
		return 1
	}
	c = conf()
	tables := fmt.Sprintf("/api/database/tables/database/%d/", c["database"])
	if !step("notes", "POST", tables, map[string]any{"name": "notes", "data": [][]string{{"Name", "Notes"}}, "first_row_header": true}) ||
		!step("projects", "POST", tables, map[string]any{"name": "projects", "data": [][]string{{"Name"}}, "first_row_header": true}) ||
		!step("tasks", "POST", tables, map[string]any{"name": "tasks", "data": [][]string{{"Name"}}, "first_row_header": true}) {
		return 1
	}
	c = conf()
	if !step("f_project", "POST", fmt.Sprintf("/api/database/fields/table/%d/", c["tasks"]),
		map[string]any{"name": "project", "type": "link_row", "link_row_table_id": c["projects"], "has_related_field": true}) {
		return 1
	}
	if conf()["f_tasks"] == 0 {
		id := fieldID(c["projects"], "tasks")
		if id == 0 {
			fmt.Println("brc: init: the projects table has no field tasks (the link's related field)")
			return 1
		}
		keep("f_tasks", id)
	}
	c = conf()
	if !step("f_count", "POST", fmt.Sprintf("/api/database/fields/table/%d/", c["projects"]),
		map[string]any{"name": "count", "type": "count", "through_field_id": c["f_tasks"]}) {
		return 1
	}
	for i := 0; i < projects; i++ {
		k := "p" + strconv.Itoa(i)
		if !step(k, "POST", rowsPath(c["projects"])+"?user_field_names=true", map[string]any{"Name": name(k)}) {
			return 1
		}
	}
	appendSynced(filepath.Join(keyDir, "done"), "init")
	fmt.Println("brc: init: the first user, the workspace, the tables notes, projects and tasks, and", projects, "projects")
	return 0
}

// ---- the workload ----

// serial: with the file /etc/brc-serial (the contrast's root), the two clients of a link command
// run one after the other instead of at once.
func serial() bool {
	_, err := os.Stat("/etc/brc-serial")
	return err == nil
}

// opSave: the command's row of notes. The create, then one or two edits of its field Notes, and
// in one command of four a delete. A write whose outcome is not certain ends the command.
func opSave() int {
	r := rng()
	notes := conf()["notes"]
	key := "r" + strconv.Itoa(cmdID())
	seq := 1
	o := op{"p", key, seq, "v1"}
	begin(o)
	a := call("POST", rowsPath(notes)+"?user_field_names=true", map[string]any{"Name": name(key), "Notes": "v1"}, 60*time.Second)
	oc, why := outcome(a)
	id := num(a.obj(), "id")
	if oc == "ack" {
		appendSynced(filepath.Join(keyDir, "ids"), fmt.Sprintf("%s %d", key, id))
	}
	finish(o, oc, strconv.Itoa(id), why)
	if oc != "ack" || id == 0 {
		return 0
	}
	edits := 1 + r.IntN(2)
	for i := 0; i < edits; i++ {
		time.Sleep(time.Duration(200+r.IntN(800)) * time.Millisecond)
		seq++
		o := op{"e", key, seq, "v" + strconv.Itoa(seq)}
		begin(o)
		a := call("PATCH", rowPath(notes, id), map[string]any{"Notes": o.val}, 60*time.Second)
		oc, why := outcome(a)
		finish(o, oc, strconv.Itoa(id), why)
		if oc != "ack" {
			return 0
		}
	}
	if r.IntN(4) == 0 {
		time.Sleep(time.Duration(200+r.IntN(800)) * time.Millisecond)
		seq++
		o := op{"x", key, seq, "x"}
		begin(o)
		a := call("DELETE", rowPath(notes, id), nil, 60*time.Second)
		oc, why := outcome(a)
		finish(o, oc, strconv.Itoa(id), why)
	}
	return 0
}

// opLink: two clients at once each create a task linked to the project p<k>, k = (the command's
// id / 2) mod 10, so that two commands in a row also meet on one project. The project's count
// field counts its linked tasks. Each answer goes to the journal links:
// "<id> <outcome> p<k> <task row id>".
func opLink() int {
	c := conf()
	k := (cmdID() / 2) % projects
	p := c["p"+strconv.Itoa(k)]
	var wg sync.WaitGroup
	for j := 0; j < 2; j++ {
		wg.Add(1)
		go func(j int) {
			defer wg.Done()
			id := fmt.Sprintf("link.%d.%d", cmdID(), j)
			hrec("l", cmdID()*2+j, "invoke", "link", "l", id)
			a := call("POST", rowsPath(c["tasks"])+"?user_field_names=true", map[string]any{"Name": id, "project": []int{p}}, 60*time.Second)
			oc, why := outcome(a)
			row := num(a.obj(), "id")
			appendSynced(filepath.Join(keyDir, "links"), fmt.Sprintf("%s %s p%d %d", id, oc, k, row))
			hrec("l", cmdID()*2+j, map[string]string{"ack": "ok", "failed": "fail", "unknown": "info"}[oc], "link", "l", id)
			if oc == "ack" {
				event(eventPrefix + ".link_acked")
			} else {
				fmt.Fprintf(os.Stderr, "brc: %s: %s: %s\n", id, oc, why)
			}
		}(j)
		if serial() {
			wg.Wait()
		}
	}
	wg.Wait()
	return 0
}

// ---- the read-back ----

func waitServing(until time.Time) bool {
	for {
		if ready() == 0 {
			a := call("GET", rowsPath(conf()["notes"])+"?size=1", nil, 20*time.Second)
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

type row map[string]any

// allRows lists every row of a table, 200 a page.
func allRows(table int) ([]row, error) {
	var out []row
	for page := 1; page < 100; page++ {
		a := call("GET", fmt.Sprintf("%s?user_field_names=true&size=200&page=%d", rowsPath(table), page), nil, 60*time.Second)
		if a.err != nil || a.status != 200 {
			return nil, fmt.Errorf("GET the rows of table %d: %v %s", table, a.err, a.text())
		}
		var r struct {
			Next    *string `json:"next"`
			Results []row   `json:"results"`
		}
		if err := json.Unmarshal(a.body, &r); err != nil {
			return nil, err
		}
		out = append(out, r.Results...)
		if r.Next == nil {
			break
		}
	}
	return out, nil
}

func readBack() int {
	if !waitServing(time.Now().Add(300 * time.Second)) {
		fmt.Println("no read-back: Baserow did not answer within 300 s of the heal")
		return 0
	}
	rows, err := allRows(conf()["notes"])
	if err != nil {
		fmt.Println("no read-back:", err)
		return 0
	}
	count := map[string]int{}
	val := map[string]string{}
	suffix := fmt.Sprintf("-%d", seed())
	for _, r := range rows {
		n := str(r, "Name")
		if !strings.HasPrefix(n, "hydo-r") || !strings.HasSuffix(n, suffix) {
			continue
		}
		k := strings.TrimSuffix(strings.TrimPrefix(n, "hydo-"), suffix)
		count[k]++
		val[k] = str(r, "Notes")
	}
	judge(func(k string) (string, int) {
		if count[k] == 0 {
			return "x", 0
		}
		return val[k], count[k]
	})
	return 0
}

// ---- the checks ----

// checkLinks: each project's count field equals the number of tasks that its field tasks links,
// and every acknowledged task row exists and is linked to its project.
func checkLinks() int {
	if !waitServing(time.Now().Add(300 * time.Second)) {
		fmt.Println("brc: check links: Baserow did not answer within 300 s of the heal")
		return 1
	}
	c := conf()
	ps, err := allRows(c["projects"])
	if err != nil {
		fmt.Println("brc: check links:", err)
		return 1
	}
	acked := map[string][]string{}
	n := 0
	for _, l := range readLines(filepath.Join(keyDir, "links")) {
		f := strings.Fields(l)
		if len(f) == 4 && f[1] == "ack" {
			acked[f[2]] = append(acked[f[2]], f[3]+"="+f[0])
			n++
		}
	}
	bad := 0
	for _, p := range ps {
		pid := num(p, "id")
		k := ""
		for i := 0; i < projects; i++ {
			if c["p"+strconv.Itoa(i)] == pid {
				k = "p" + strconv.Itoa(i)
			}
		}
		if k == "" {
			continue
		}
		linked := map[string]bool{}
		if ts, ok := p["tasks"].([]any); ok {
			for _, t := range ts {
				if m, ok := t.(map[string]any); ok {
					linked[strconv.Itoa(num(m, "id"))] = true
				}
			}
		}
		cnt := -1
		switch v := p["count"].(type) {
		case float64:
			cnt = int(v)
		case string:
			cnt = atoiDef(v, -1)
		}
		if cnt != len(linked) {
			bad++
			fmt.Printf("brc: check links: %s's count field is %d, but %d tasks link to it\n", k, cnt, len(linked))
		}
		for _, x := range acked[k] {
			rid := strings.SplitN(x, "=", 2)[0]
			if !linked[rid] {
				bad++
				fmt.Printf("brc: check links: the task %s (%s), acknowledged, is not linked to %s\n", rid, strings.SplitN(x, "=", 2)[1], k)
			}
		}
	}
	if bad > 0 {
		return 1
	}
	fmt.Printf("brc: check links: %d acknowledged tasks, every count right\n", n)
	return 0
}

func checkServes() int {
	notes := conf()["notes"]
	a := call("POST", rowsPath(notes)+"?user_field_names=true", map[string]any{"Name": fmt.Sprintf("hydo-serves-%d", time.Now().UnixNano()%1000000)}, 60*time.Second)
	id := num(a.obj(), "id")
	if a.err != nil || a.status != 200 || id == 0 {
		fmt.Println("brc: check serves: create:", a.err, a.text())
		return 1
	}
	if g := call("GET", rowPath(notes, id), nil, 60*time.Second); g.err != nil || g.status != 200 {
		fmt.Println("brc: check serves: read:", g.err, g.text())
		return 1
	}
	call("DELETE", rowPath(notes, id), nil, 30*time.Second)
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
	case "op link":
		rc = opLink()
	case "readback ":
		rc = readBack()
	case "check links":
		rc = checkLinks()
	case "check serves":
		rc = checkServes()
	default:
		fmt.Fprintln(os.Stderr, "usage: brc ready|init|op save|op link|readback|check links|check serves")
		rc = 2
	}
	os.Exit(rc)
}
