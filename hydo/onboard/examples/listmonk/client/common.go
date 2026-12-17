// The helpers that every command of lmc shares: the composer's variables, the history records,
// the outcome files and the item ids.
package main

import (
	"fmt"
	"math/rand/v2"
	"os"
	"path/filepath"
	"sort"
	"strconv"
	"strings"
	"syscall"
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

// seed is the run's seed. init keeps it in /data/lmc/seed: the read-back, a final command, may run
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
// (A=lm.write_acked+<ms>:kill-now-app, hydo explore --reactive-at lm.write_acked).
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
		event("lm.write_acked")
		if o.kind == "p" {
			event("lm.add_acked")
		}
	} else {
		fmt.Fprintf(os.Stderr, "lmc: %s: %s: %s\n", o.id(), oc, why)
	}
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

// statusItems judges each key's writes against the value v that the system holds ("x": none),
// as the messages check's status records: the last acknowledged write's value must be there,
// unless a later write of unknown outcome replaced it. It returns the ids, the items and a line
// for each key whose value no write explains.
func statusItems(k string, ops []op, oc map[string]string, v string, copies int) (ids, items []string, odd string) {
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
		case o.kind == "p" && copies > 1:
			it += map[string]string{"ack": ";s=ok", "failed": ";s=fail;e=refused"}[oc[o.id()]]
			if oc[o.id()] != "ack" && oc[o.id()] != "failed" {
				it += ";s=info"
			}
			it += fmt.Sprintf(";f=%d", copies)
		case oc[o.id()] == "ack":
			it += ";s=ok"
			if i == lastAck {
				if v == o.val {
					it += ";f=1"
				} else if !cand[v] {
					it += ";f=0;e=" + enc("the item is "+v)
				}
			}
		case oc[o.id()] == "failed":
			it += ";s=fail;e=refused"
			if lastAck < 0 && i == len(ops)-1 && (o.kind == "p" || o.kind == "b") {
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
		odd = fmt.Sprintf("%s is %s, which no acknowledged or unknown write left (expected %s)", k, v, strings.Join(cs, " or "))
	}
	return
}

func writeStatus(ids, items []string) {
	const proc = 100000
	for i := 0; i < len(items); i += 20 {
		j := min(i+20, len(items))
		hrec("w", proc, "invoke", append([]string{"status", "w"}, ids[i:j]...)...)
		hrec("w", proc, "ok", append([]string{"status", "w"}, items[i:j]...)...)
	}
}

var _ = rand.New
var _ = filepath.Join
var _ = syscall.Fsync
var _ = strconv.Itoa
