package main

// The helpers that every command of the client shares: the run's seed, the outcome files of the
// test composer, the history records of the messages check, the SDK events, and HTTP.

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

// seed is the run's seed. init keeps it in keyDir/seed: the read-back, a final command, may run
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
	syncDir(filepath.Dir(path))
}

func syncDir(dir string) {
	if d, err := os.Open(dir); err == nil {
		syscall.Fsync(int(d.Fd()))
		d.Close()
	}
}

// writeSynced replaces a file's content and syncs it and its directory.
func writeSynced(path, content string) {
	os.MkdirAll(filepath.Dir(path), 0o755)
	tmp := path + ".tmp"
	f, err := os.Create(tmp)
	if err != nil {
		return
	}
	f.WriteString(content)
	f.Sync()
	f.Close()
	os.Rename(tmp, path)
	syncDir(filepath.Dir(path))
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

func readFirst(path string) string {
	l := readLines(path)
	if len(l) == 0 {
		return ""
	}
	return l[0]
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

// event writes an SDK assertion record to the console: the event of a reaction
// (A=<event>+<ms>:cut, hydo explore --reactive-at <event>).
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
	hdr    http.Header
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
	c := &http.Client{Timeout: timeout}
	resp, err := c.Do(req)
	if err != nil {
		return answer{err: err}
	}
	defer resp.Body.Close()
	b, err := io.ReadAll(resp.Body)
	if err != nil {
		return answer{status: resp.StatusCode, hdr: resp.Header, err: err}
	}
	return answer{status: resp.StatusCode, body: b, hdr: resp.Header}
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

// outcome: a 2xx acknowledges; a 4xx (not 408 or 429) refuses; every other answer, a timeout
// and no answer leave the write unknown.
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

// ---- the writes and their outcomes ----

// op is one write: <kind>.<key>.<seq>.<value>, the id in the history w.
type op struct {
	kind, key string
	seq       int
	val       string
}

func (o op) id() string { return fmt.Sprintf("%s.%s.%d.%s", o.kind, o.key, o.seq, o.val) }

func parseID(id string) (op, bool) {
	p := strings.Split(id, ".")
	if len(p) != 4 || len(p[0]) != 1 || !strings.Contains(opKinds, p[0]) {
		return op{}, false
	}
	return op{p[0], p[1], atoiDef(p[2], 0), p[3]}, true
}

func begin(o op) {
	appendLine(os.Getenv("HYDO_OUTCOMES"), o.id()+" unknown")
	hrec("w", cmdID(), "invoke", "send", "w", o.id())
}

// finish records a write's outcome: first in the client's own journal, synced before the history
// record, so a write answered just before a power cut is judged even when the carried
// $HYDO_OUTCOMES lacks its last line.
func finish(o op, oc, sysID, why string) {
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
		event(eventPrefix + "." + o.kind + "_acked")
	} else {
		fmt.Fprintf(os.Stderr, "%s: %s: %s: %s\n", eventPrefix, o.id(), oc, why)
	}
}

// opsByKey reads every write and its outcome: the carried $HYDO_OUTCOMES, then the client's
// synced journal. The last line of an id wins, and a certain outcome is never replaced by
// unknown.
func opsByKey() (map[string][]op, map[string]string) {
	by := map[string][]op{}
	oc := map[string]string{}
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

// judgeKey writes the read-back items of one key's writes. got is the value that the system
// holds now ("x" for none, "dupN" for N copies). The last acknowledged write must hold, or a
// later write whose outcome is unknown. It returns a line that says what is wrong, or "".
func judgeKey(k string, ops []op, oc map[string]string, got string, copies int) ([]string, []string, string) {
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
	var ids, items []string
	for i, o := range ops {
		it := o.id()
		first := i == 0
		switch {
		case first && copies > 1:
			switch oc[o.id()] {
			case "ack":
				it += ";s=ok"
			case "failed":
				it += ";s=fail;e=refused"
			default:
				it += ";s=info"
			}
			it += fmt.Sprintf(";f=%d", copies)
		case oc[o.id()] == "ack":
			it += ";s=ok"
			if i == lastAck {
				if got == o.val {
					it += ";f=1"
				} else if !cand[got] {
					it += ";f=0;e=" + enc("the value is "+got)
				}
			}
		case oc[o.id()] == "failed":
			it += ";s=fail;e=refused"
			if lastAck < 0 && i == len(ops)-1 && first {
				if got == "x" {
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
	bad := ""
	if !cand[got] {
		var cs []string
		for x := range cand {
			cs = append(cs, x)
		}
		sort.Strings(cs)
		bad = fmt.Sprintf("%s is %s, which no acknowledged or unknown write left (expected %s)", k, got, strings.Join(cs, " or "))
	}
	return ids, items, bad
}

// emitReadback writes the read-back's history records, 20 items to a record.
func emitReadback(ids, items []string) {
	const proc = 100000
	for i := 0; i < len(items); i += 20 {
		j := min(i+20, len(items))
		hrec("w", proc, "invoke", append([]string{"status", "w"}, ids[i:j]...)...)
		hrec("w", proc, "ok", append([]string{"status", "w"}, items[i:j]...)...)
	}
}

// stepBack says whether the run's clock stepped back ($HYDO_FAULTS).
func stepBack() bool {
	for _, l := range readLines(os.Getenv("HYDO_FAULTS")) {
		if strings.HasPrefix(l, "clock ") && strings.Contains(l, "change_ms=-") {
			return true
		}
	}
	return false
}
