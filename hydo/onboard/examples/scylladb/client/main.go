// scy is the test client of the ScyllaDB example: the cluster's setup, the workload's writes,
// the lightweight transactions, the reads during the run, the read-back and the final checks.
// It speaks CQL with gocql and sends each statement once, to one node, without retries.
//
//	scy ready <addr>      the node at <addr> answers CQL and has finished its bootstrap
//	scy init              wait until each node sees three normal nodes, create the keyspace ks
//	scy op <kind>         one write of the history w; the composer's HYDO_* variables drive it
//	scy read              a read at SERIAL of one of the counters of the table cas
//	scy repair            a repair of the keyspace through a node's REST API (serial_driver_repair)
//	scy compact           a flush and a major compaction of the keyspace on one node (serial_driver_compact)
//	scy readback          the final: of the messages check: each write's effect, read back at ALL
//	scy check <rule>      one check: lwt, batch, serves
//	scy cql <addr> <statement>   one statement at QUORUM (for a look by hand)
//
// The nodes are n1, n2 and n3 (10.89.0.11 to .13), CQL on port 9042 and the REST API on port
// 10000. A statement goes to a node that the seed picks, which coordinates it.
//
// The keyspace ks has replication factor 3. The table kv(k text, v text) holds registers: a
// key's value is the tag w<cmd> of the write that last set it, or "-" when the row does not
// exist. Each write of a key carries a client timestamp (USING TIMESTAMP) that is larger than
// every earlier write of that key, so that the order of the writes is the client's order,
// whatever the clocks do (SCY_TS=server leaves the timestamp to the coordinator). The table
// cas(k text, v int, log list<text>) holds three counters c0, c1, c2 that only lightweight
// transactions change: each moves v from n to n+1 and appends its own id to log.
//
// The history w (a messages check): writes, one id each: <letter>.<key>.<seq>.<value>.
//
//	insert   i  INSERT of a new key
//	update   u  UPDATE of a live key
//	delete   d  DELETE of a live key
//	reinsert r  INSERT of a deleted key
//	batch    b  a logged batch of 2 or 3 INSERTs of new keys: one send per row
//	cas      c  UPDATE cas SET v = n+1, log = log + [id] WHERE k = ? IF v = n, after a read at SERIAL
//
// Each write asks for consistency level QUORUM, one in four for ALL (SCY_LEVEL overrides it).
// Outcomes ($HYDO_ACKED, $HYDO_OUTCOMES "<id> ack|failed|unknown"): an answer without an error
// acknowledges (a lightweight transaction only with [applied] true); an Unavailable answer, a
// refused connection and [applied] false fail; a timeout, a write failure and no answer are
// unknown, because the write can be on a replica. A key whose write ended unknown takes no
// further writes. The lightweight transactions also leave their times: t.<cmd>.<boot>.<start>.<end>,
// and the reads at SERIAL s.<key>.<v>.<boot>.<start>.<end>, both as "ack" lines of $HYDO_OUTCOMES.
package main

import (
	"bytes"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"math/rand/v2"
	"net/http"
	"os"
	"path/filepath"
	"sort"
	"strconv"
	"strings"
	"time"

	"github.com/gocql/gocql"
)

const (
	stateDir = "/tmp/scy"
	ks       = "ks"
)

var nodes = []string{"n1", "n2", "n3"}

var addrs = map[string]string{"n1": "10.89.0.11", "n2": "10.89.0.12", "n3": "10.89.0.13"}

// serialRead is the read consistency SERIAL (a read of a lightweight transaction's table)
var serialRead = gocql.Consistency(gocql.Serial)

var casKeys = []string{"c0", "c1", "c2"}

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

func rng() *rand.Rand {
	s := uint64(atoiDef(os.Getenv("HYDO_SEED"), 0))
	return rand.New(rand.NewPCG(s, uint64(cmdID())))
}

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

// mono is the time since the guest's boot in microseconds, from CLOCK_MONOTONIC (Go's
// monotonic reading is relative to the process start, so /proc/uptime gives the base).
var monoBase = func() int64 {
	b, _ := os.ReadFile("/proc/uptime")
	f := strings.Fields(string(b))
	if len(f) == 0 {
		return 0
	}
	s, _ := strconv.ParseFloat(f[0], 64)
	return int64(s * 1e6)
}()

var monoStart = time.Now()

func mono() int64 { return monoBase + time.Since(monoStart).Microseconds() }

func bootID() string {
	b, _ := os.ReadFile("/proc/sys/kernel/random/boot_id")
	s := strings.TrimSpace(string(b))
	if len(s) > 8 {
		s = s[:8]
	}
	if s == "" {
		s = "0"
	}
	return s
}

// hrec writes one history record: HYDO-HIST <history> <process> <type> <time> <args>.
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
// (A=scy.write_acked+<ms>:powerloss-n2, hydo explore --reactive-at scy.write_acked@20).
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

// ---- CQL ----

// session connects to one node only: that node coordinates every statement.
func session(node string, timeout time.Duration) (*gocql.Session, error) {
	a := node
	if x, ok := addrs[node]; ok {
		a = x
	}
	c := gocql.NewCluster(a)
	c.Port = 9042
	c.Keyspace = ""
	c.Timeout = timeout
	c.ConnectTimeout = 5 * time.Second
	c.WriteTimeout = timeout
	c.NumConns = 1
	c.DisableInitialHostLookup = true
	c.HostFilter = gocql.WhiteListHostFilter(a)
	c.ReconnectionPolicy = &gocql.ConstantReconnectionPolicy{MaxRetries: 1, Interval: time.Second} // one try: the pool makes MaxRetries tries
	c.RetryPolicy = nil
	c.Events.DisableNodeStatusEvents = true
	c.Events.DisableTopologyEvents = true
	c.Events.DisableSchemaEvents = true
	c.DefaultTimestamp = envDef("SCY_TS", "client") != "server"
	c.SerialConsistency = gocql.Serial
	return c.CreateSession()
}

func cl(s string) gocql.Consistency {
	switch s {
	case "ALL":
		return gocql.All
	case "ONE":
		return gocql.One
	case "SERIAL":
		return serialRead
	}
	return gocql.Quorum
}

// outcome turns a statement's error into ack, failed or unknown, with a reason.
func outcome(err error) (string, string) {
	if err == nil {
		return "ack", ""
	}
	var un *gocql.RequestErrUnavailable
	if errors.As(err, &un) {
		return "failed", "unavailable"
	}
	if errors.Is(err, gocql.ErrNoConnections) {
		return "failed", "noconn" // no connection: nothing was sent
	}
	var re gocql.RequestError
	if errors.As(err, &re) {
		switch re.Code() {
		case gocql.ErrCodeOverloaded, gocql.ErrCodeBootstrapping, gocql.ErrCodeSyntax, gocql.ErrCodeInvalid,
			gocql.ErrCodeUnauthorized, gocql.ErrCodeConfig, gocql.ErrCodeAlreadyExists, gocql.ErrCodeUnprepared:
			return "failed", re.Message()
		}
	}
	return "unknown", err.Error()
}

// ---- the keys' state ----

type keyState struct {
	seq int
	val string
	ts  int64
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
	if len(f) != 3 {
		return keyState{}, false
	}
	ts, _ := strconv.ParseInt(f[2], 10, 64)
	return keyState{atoiDef(f[0], 0), f[1], ts}, true
}

func saveState(key string, s keyState) {
	os.MkdirAll(filepath.Join(stateDir, "keys"), 0o755)
	os.WriteFile(filepath.Join(stateDir, "keys", key), []byte(fmt.Sprintf("%d %s %d", s.seq, s.val, s.ts)), 0o644)
}

func retire(key string) { os.Remove(filepath.Join(stateDir, "keys", key)) }

// pickKey locks a known key: want "live" for a key whose row exists, "dead" for a deleted one.
func pickKey(r *rand.Rand, want string) (string, keyState) {
	ents, _ := os.ReadDir(filepath.Join(stateDir, "keys"))
	var ks []string
	for _, e := range ents {
		ks = append(ks, e.Name())
	}
	sort.Strings(ks)
	r.Shuffle(len(ks), func(i, j int) { ks[i], ks[j] = ks[j], ks[i] })
	ok := func(s keyState) bool { return (want == "dead") == (s.val == "-") }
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

// nextTS is a client timestamp larger than the key's last one.
func nextTS(last int64) int64 {
	t := time.Now().UnixMicro()
	if t <= last {
		t = last + 1
	}
	return t
}

type op struct {
	kind, key string
	seq       int
	val       string
}

func (o op) id() string { return fmt.Sprintf("%s.%s.%d.%s", o.kind, o.key, o.seq, o.val) }

func parseID(id string) (op, bool) {
	p := strings.Split(id, ".")
	if len(p) != 4 || len(p[0]) != 1 || !strings.Contains("iudrbc", p[0]) {
		return op{}, false
	}
	return op{p[0], p[1], atoiDef(p[2], 0), p[3]}, true
}

func proc(o op) string {
	if o.kind == "b" {
		if i := strings.LastIndex(o.key, "x"); i >= 0 {
			return fmt.Sprintf("%d#%s", cmdID(), o.key[i+1:])
		}
	}
	return strconv.Itoa(cmdID())
}

func begin(ops []op) {
	for _, o := range ops {
		appendLine(os.Getenv("HYDO_OUTCOMES"), o.id()+" unknown")
		hrec("w", proc(o), "invoke", "send", "w", o.id())
	}
}

func finish(o op, oc, why string, before keyState, hadBefore bool, ts int64) {
	appendLine(os.Getenv("HYDO_OUTCOMES"), o.id()+" "+oc)
	if o.kind != "c" {
		switch oc {
		case "ack":
			appendLine(os.Getenv("HYDO_ACKED"), o.id())
			saveState(o.key, keyState{o.seq, o.val, ts})
		case "failed":
			if hadBefore {
				saveState(o.key, before)
			}
		default:
			retire(o.key)
		}
	} else if oc == "ack" {
		appendLine(os.Getenv("HYDO_ACKED"), o.id())
	}
	t := map[string]string{"ack": "ok", "failed": "fail", "unknown": "info"}[oc]
	hrec("w", proc(o), t, "send", "w", o.id())
	if oc == "ack" {
		event("scy.write_acked")
	} else {
		fmt.Fprintf(os.Stderr, "scy: %s: %s: %s\n", o.id(), oc, why)
	}
}

func level(r *rand.Rand) string {
	if l := os.Getenv("SCY_LEVEL"); l != "" {
		return l
	}
	if r.IntN(4) == 0 {
		return "ALL"
	}
	return "QUORUM"
}

func using(ts int64) string {
	if envDef("SCY_TS", "client") == "server" {
		return ""
	}
	return fmt.Sprintf(" USING TIMESTAMP %d", ts)
}

func runOp(kind string) int {
	r := rng()
	c := cmdID()
	node := nodes[r.IntN(len(nodes))]
	lv := level(r)
	if kind == "cas" {
		return casOp(r, node)
	}
	s, err := session(node, 12*time.Second)
	if err != nil {
		// nothing was sent: no history record
		fmt.Fprintf(os.Stderr, "scy: %s: no session: %v\n", node, err)
		return 0
	}
	defer s.Close()
	val := fmt.Sprintf("w%d", c)
	switch kind {
	case "insert":
		o := op{"i", fmt.Sprintf("k%d", c), 1, val}
		lock(o.key)
		defer unlock(o.key)
		ts := nextTS(0)
		begin([]op{o})
		err := s.Query(fmt.Sprintf("INSERT INTO %s.kv (k, v) VALUES (?, ?)%s", ks, using(ts)), o.key, o.val).Consistency(cl(lv)).Exec()
		oc, why := outcome(err)
		finish(o, oc, why, keyState{}, false, ts)
	case "update", "delete":
		k, st := pickKey(r, "live")
		if k == "" {
			return 0
		}
		defer unlock(k)
		ts := nextTS(st.ts)
		o := op{"u", k, st.seq + 1, val}
		q := fmt.Sprintf("UPDATE %s.kv%s SET v = ? WHERE k = ?", ks, using(ts))
		args := []any{o.val, k}
		if kind == "delete" {
			o = op{"d", k, st.seq + 1, "-"}
			q = fmt.Sprintf("DELETE FROM %s.kv%s WHERE k = ?", ks, using(ts))
			args = []any{k}
		}
		begin([]op{o})
		err := s.Query(q, args...).Consistency(cl(lv)).Exec()
		oc, why := outcome(err)
		finish(o, oc, why, st, true, ts)
	case "reinsert":
		k, st := pickKey(r, "dead")
		if k == "" {
			return 0
		}
		defer unlock(k)
		o := op{"r", k, st.seq + 1, val}
		ts := nextTS(st.ts)
		begin([]op{o})
		err := s.Query(fmt.Sprintf("INSERT INTO %s.kv (k, v) VALUES (?, ?)%s", ks, using(ts)), k, o.val).Consistency(cl(lv)).Exec()
		oc, why := outcome(err)
		finish(o, oc, why, st, true, ts)
	case "batch":
		n := 2 + r.IntN(2)
		var ops []op
		b := s.NewBatch(gocql.LoggedBatch)
		b.SetConsistency(cl(lv))
		ts := nextTS(0)
		for i := 0; i < n; i++ {
			o := op{"b", fmt.Sprintf("k%dx%d", c, i), 1, val}
			lock(o.key)
			ops = append(ops, o)
			b.Query(fmt.Sprintf("INSERT INTO %s.kv (k, v) VALUES (?, ?)%s", ks, using(ts)), o.key, o.val)
		}
		defer func() {
			for _, o := range ops {
				unlock(o.key)
			}
		}()
		begin(ops)
		err := s.ExecuteBatch(b)
		oc, why := outcome(err)
		for _, o := range ops {
			finish(o, oc, why, keyState{}, false, ts)
		}
		if oc == "unknown" {
			appendLine(filepath.Join(stateDir, "batches"), strings.Join(keysOf(ops), " "))
		}
	default:
		return 2
	}
	return 0
}

func keysOf(ops []op) []string {
	var out []string
	for _, o := range ops {
		out = append(out, o.key)
	}
	return out
}

// casOp moves one counter of the table cas from n to n+1 with a lightweight transaction.
func casOp(r *rand.Rand, node string) int {
	c := cmdID()
	key := casKeys[r.IntN(len(casKeys))]
	s, err := session(node, 15*time.Second)
	if err != nil {
		fmt.Fprintf(os.Stderr, "scy: %s: no session: %v\n", node, err)
		return 0
	}
	defer s.Close()
	var v int
	var log []string
	if err := s.Query(fmt.Sprintf("SELECT v, log FROM %s.cas WHERE k = ?", ks), key).Consistency(serialRead).Scan(&v, &log); err != nil {
		fmt.Fprintf(os.Stderr, "scy: cas read %s: %v\n", key, err)
		return 0
	}
	o := op{"c", key, v, fmt.Sprintf("x%d", c)}
	begin([]op{o})
	t0 := mono()
	m := map[string]any{}
	applied, err := s.Query(fmt.Sprintf("UPDATE %s.cas SET v = ?, log = log + ? WHERE k = ? IF v = ?", ks),
		v+1, []string{o.val}, key, v).Consistency(gocql.Quorum).SerialConsistency(gocql.Serial).MapScanCAS(m)
	t1 := mono()
	oc, why := outcome(err)
	if err == nil && !applied {
		oc, why = "failed", "notapplied"
	}
	finish(o, oc, why, keyState{}, false, 0)
	if oc == "ack" {
		appendLine(os.Getenv("HYDO_OUTCOMES"), fmt.Sprintf("t.%d.%s.%d.%d ack", c, bootID(), t0, t1))
	}
	return 0
}

// read reads one counter at SERIAL and leaves its value and times for the check lwt.
func read() int {
	r := rng()
	node := nodes[r.IntN(len(nodes))]
	key := casKeys[r.IntN(len(casKeys))]
	s, err := session(node, 10*time.Second)
	if err != nil {
		return 0
	}
	defer s.Close()
	t0 := mono()
	var v int
	var log []string
	err = s.Query(fmt.Sprintf("SELECT v, log FROM %s.cas WHERE k = ?", ks), key).Consistency(serialRead).Scan(&v, &log)
	t1 := mono()
	if err != nil {
		fmt.Printf("read %s through %s: %v\n", key, node, err)
		return 0
	}
	appendLine(os.Getenv("HYDO_OUTCOMES"), fmt.Sprintf("s.%s.%d.%s.%d.%d ack", key, v, bootID(), t0, t1))
	fmt.Printf("read %s through %s: v=%d log=%d\n", key, node, v, len(log))
	return 0
}

// ---- the REST API ----

func rest(node, method, path string, timeout time.Duration) (int, string, error) {
	a := node
	if x, ok := addrs[node]; ok {
		a = x
	}
	c := &http.Client{Timeout: timeout, Transport: &http.Transport{DisableKeepAlives: true}}
	req, err := http.NewRequest(method, "http://"+a+":10000"+path, nil)
	if err != nil {
		return 0, "", err
	}
	res, err := c.Do(req)
	if err != nil {
		return 0, "", err
	}
	defer res.Body.Close()
	b, _ := io.ReadAll(res.Body)
	return res.StatusCode, strings.TrimSpace(string(b)), nil
}

func repair() int {
	r := rng()
	node := nodes[r.IntN(len(nodes))]
	for _, t := range []string{"kv", "cas"} {
		st, body, err := rest(node, "POST", "/storage_service/tablets/repair?ks="+ks+"&table="+t+"&tokens=all", 120*time.Second)
		fmt.Printf("tablet repair of %s through %s: %d %s %v\n", t, node, st, trunc(body), err)
		if err == nil && st == 200 {
			continue
		}
		st, body, err = rest(node, "POST", "/storage_service/repair_async/"+ks+"?columnFamilies="+t, 20*time.Second)
		fmt.Printf("repair of %s through %s: %d %s %v\n", t, node, st, trunc(body), err)
		if err != nil || st != 200 {
			continue
		}
		id := strings.Trim(body, "\" ")
		for i := 0; i < 60; i++ {
			st, body, err = rest(node, "GET", "/storage_service/repair_async/"+ks+"?id="+id, 10*time.Second)
			if err != nil || !strings.Contains(body, "RUNNING") {
				break
			}
			time.Sleep(2 * time.Second)
		}
		fmt.Printf("repair %s: %d %s %v\n", id, st, trunc(body), err)
	}
	return 0
}

func compact() int {
	r := rng()
	node := nodes[r.IntN(len(nodes))]
	st, body, err := rest(node, "POST", "/storage_service/keyspace_flush/"+ks, 60*time.Second)
	fmt.Printf("flush through %s: %d %s %v\n", node, st, trunc(body), err)
	st, body, err = rest(node, "POST", "/storage_service/keyspace_compaction/"+ks, 120*time.Second)
	fmt.Printf("compaction through %s: %d %s %v\n", node, st, trunc(body), err)
	return 0
}

func trunc(s string) string {
	if len(s) > 200 {
		return s[:200] + "..."
	}
	return s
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
		if strings.HasPrefix(k, "c") {
			continue
		}
		sort.SliceStable(by[k], func(i, j int) bool { return by[k][i].seq < by[k][j].seq })
	}
	return by, oc
}

// up is true when each node answers CQL and sees the two others as up.
func up() (bool, string) {
	for _, n := range nodes {
		if ok, why := nodeReady(n, 8*time.Second); !ok {
			return false, n + ": " + why
		}
		st, body, err := rest(n, "GET", "/gossiper/endpoint/live/", 8*time.Second)
		if err != nil || st != 200 || strings.Count(body, "10.89.0.") < 3 {
			return false, fmt.Sprintf("%s: live endpoints %d %s %v", n, st, trunc(body), err)
		}
	}
	return true, ""
}

func waitUp(until time.Time) (bool, string) {
	for {
		ok, why := up()
		if ok || time.Now().After(until) {
			return ok, why
		}
		time.Sleep(3 * time.Second)
	}
}

func getKV(s *gocql.Session, key, lv string) (string, error) {
	var v string
	err := s.Query(fmt.Sprintf("SELECT v FROM %s.kv WHERE k = ?", ks), key).Consistency(cl(lv)).Scan(&v)
	if errors.Is(err, gocql.ErrNotFound) {
		return "-", nil
	}
	return v, err
}

func readBack() int {
	const proc = 100000
	by, oc := opsByKey()
	os.MkdirAll(stateDir, 0o755)
	if ok, why := waitUp(time.Now().Add(240 * time.Second)); !ok {
		fmt.Println("no read-back: the three nodes were not all up within 240 s:", why)
		os.WriteFile(filepath.Join(stateDir, "down"), []byte(why+"\n"), 0o644)
		return 0
	}
	// a batch whose answer was lost is replayed from the batch log: give the replay time
	if len(readLines(filepath.Join(stateDir, "batches"))) > 0 {
		time.Sleep(time.Duration(atoiDef(envDef("SCY_BATCH_WAIT", "90"), 90)) * time.Second)
	}
	var keys []string
	for k := range by {
		keys = append(keys, k)
	}
	for _, k := range casKeys {
		if _, ok := by[k]; !ok {
			keys = append(keys, k) // a counter without a transaction in this run is read too
		}
	}
	sort.Strings(keys)
	sess := map[string]*gocql.Session{}
	get := func(n string) *gocql.Session {
		if s, ok := sess[n]; ok {
			return s
		}
		s, err := session(n, 15*time.Second)
		if err != nil {
			return nil
		}
		sess[n] = s
		return s
	}
	have := map[string]string{}
	lastErr := map[string]string{}
	logs := map[string][]string{}
	vals := map[string]int{}
	for _, k := range keys {
		for t := 0; t < 12; t++ {
			s := get(nodes[t%3])
			if s == nil {
				lastErr[k] = "no session with " + nodes[t%3]
				time.Sleep(2 * time.Second)
				continue
			}
			if strings.HasPrefix(k, "c") {
				var v int
				var log []string
				if err := s.Query(fmt.Sprintf("SELECT v, log FROM %s.cas WHERE k = ?", ks), k).Consistency(serialRead).Scan(&v, &log); err == nil {
					have[k], logs[k], vals[k] = "read", log, v
					break
				} else {
					fmt.Printf("read %s at SERIAL: %v\n", k, err)
					lastErr[k] = err.Error()
				}
			} else if v, err := getKV(s, k, "ALL"); err == nil {
				have[k] = v
				break
			} else {
				fmt.Printf("read %s at ALL: %v\n", k, err)
			}
			time.Sleep(2 * time.Second)
		}
	}
	for _, s := range sess {
		s.Close()
	}
	var ids, items []string
	odd := 0
	for _, k := range keys {
		ops := by[k]
		v, read := have[k]
		if strings.HasPrefix(k, "c") {
			pos := map[string]int{}
			for i, x := range logs[k] {
				pos[x] = i
			}
			for _, o := range ops {
				it := o.id()
				_, in := pos[o.val]
				f := ";f=0"
				if in {
					f = ";f=1"
				}
				if !read {
					f = ""
				}
				switch oc[o.id()] {
				case "ack":
					it += ";s=ok" + f
				case "failed":
					it += ";s=fail;e=notapplied" + f
				default:
					it += ";s=info"
				}
				ids, items = append(ids, o.id()), append(items, it)
			}
			continue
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
			cand["-"] = true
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
				if i == lastAck && read {
					if v == o.val {
						it += ";f=1"
					} else if !cand[v] {
						it += ";f=0;e=" + enc("the row holds "+v)
					}
				}
			case "failed":
				it += ";s=fail;e=unavailable"
				if read && v == o.val && o.val != "-" && !cand[v] {
					it += ";f=1"
				}
			default:
				it += ";s=info"
			}
			ids, items = append(ids, o.id()), append(items, it)
		}
		if !read {
			if odd++; odd <= 10 {
				fmt.Printf("%s: no read at ALL answered\n", k)
			}
		} else if !cand[v] {
			var cs []string
			for x := range cand {
				cs = append(cs, x)
			}
			sort.Strings(cs)
			if odd++; odd <= 10 {
				fmt.Printf("%s holds %s, which no acknowledged or unknown write left there (expected %s)\n", k, v, strings.Join(cs, " or "))
			}
		}
	}
	for i := 0; i < len(items); i += 20 {
		j := min(i+20, len(items))
		hrec("w", proc, "invoke", append([]string{"status", "w"}, ids[i:j]...)...)
		hrec("w", proc, "ok", append([]string{"status", "w"}, items[i:j]...)...)
	}
	// the facts of the checks lwt and batch
	var lw []string
	for _, k := range casKeys {
		if _, ok := have[k]; !ok {
			lw = append(lw, k+": not read at SERIAL in 12 tries through the three nodes (the last error: "+lastErr[k]+")")
			continue
		}
		lw = append(lw, lwtFacts(k, vals[k], logs[k], by[k], oc)...)
	}
	os.WriteFile(filepath.Join(stateDir, "lwt"), []byte(strings.Join(lw, "\n")), 0o644)
	var bw []string
	for _, l := range readLines(filepath.Join(stateDir, "batches")) {
		ks := strings.Fields(l)
		var got []string
		n := 0
		for _, k := range ks {
			v, ok := have[k]
			if !ok {
				v = "?"
			}
			if v != "-" && v != "?" {
				n++
			}
			got = append(got, k+"="+v)
		}
		if n != 0 && n != len(ks) {
			bw = append(bw, "a batch with no answer took effect in part: "+strings.Join(got, " "))
		}
	}
	os.WriteFile(filepath.Join(stateDir, "batch"), []byte(strings.Join(bw, "\n")), 0o644)
	fmt.Printf("read back %d writes of %d keys\n", len(items), len(have))
	return 0
}

// lwtFacts are the violations of one counter's lightweight transactions: v must equal the
// length of log, log must hold no id twice and no id of a transaction that was not applied,
// each acknowledged transaction's id must be at the place of the value it read (it moved v
// from n to n+1, so it is log[n]), and a read at SERIAL that started after an acknowledged
// transaction ended must see its value or a later one.
func lwtFacts(k string, v int, log []string, ops []op, oc map[string]string) []string {
	var out []string
	if v != len(log) {
		out = append(out, fmt.Sprintf("%s: v=%d but log holds %d ids", k, v, len(log)))
	}
	seen := map[string]int{}
	for i, x := range log {
		if j, dup := seen[x]; dup {
			out = append(out, fmt.Sprintf("%s: %s is in log twice, at %d and %d", k, x, j, i))
		}
		seen[x] = i
	}
	for _, o := range ops {
		i, in := seen[o.val]
		switch oc[o.id()] {
		case "ack":
			if !in {
				out = append(out, fmt.Sprintf("%s: the acknowledged %s is not in log", k, o.id()))
			} else if i != o.seq {
				out = append(out, fmt.Sprintf("%s: the acknowledged %s moved v from %d, but it is log[%d]", k, o.id(), o.seq, i))
			}
		case "failed":
			if in {
				out = append(out, fmt.Sprintf("%s: %s was answered [applied]=false, but it is log[%d]", k, o.id(), i))
			}
		}
	}
	// the times of the acknowledged transactions and the reads
	type span struct {
		boot       string
		start, end int64
	}
	casT := map[string]span{}
	type rd struct {
		v int
		span
	}
	var reads []rd
	for _, l := range readLines(os.Getenv("HYDO_OUTCOMES")) {
		f := strings.Fields(l)
		if len(f) != 2 {
			continue
		}
		p := strings.Split(f[0], ".")
		if p[0] == "t" && len(p) == 5 {
			a, _ := strconv.ParseInt(p[3], 10, 64)
			b, _ := strconv.ParseInt(p[4], 10, 64)
			casT["x"+p[1]] = span{p[2], a, b}
		}
		if p[0] == "s" && len(p) == 6 && p[1] == k {
			a, _ := strconv.ParseInt(p[4], 10, 64)
			b, _ := strconv.ParseInt(p[5], 10, 64)
			reads = append(reads, rd{atoiDef(p[2], -1), span{p[3], a, b}})
		}
	}
	stale := 0
	for _, o := range ops {
		if oc[o.id()] != "ack" {
			continue
		}
		t, ok := casT[o.val]
		if !ok {
			continue
		}
		for _, r := range reads {
			if r.boot == t.boot && r.start > t.end && r.v < o.seq+1 {
				if stale++; stale <= 5 {
					out = append(out, fmt.Sprintf("%s: a read at SERIAL from %d us saw v=%d, after %s set v=%d by %d us", k, r.start, r.v, o.id(), o.seq+1, t.end))
				}
			}
		}
	}
	for _, r := range reads {
		if r.v > v {
			out = append(out, fmt.Sprintf("%s: a read at SERIAL saw v=%d, more than the final v=%d", k, r.v, v))
		}
	}
	return out
}

// ---- the checks ----

func checkFile(name, what string) int {
	if b, err := os.ReadFile(filepath.Join(stateDir, "down")); err == nil {
		fmt.Printf("the read-back found the cluster down: %s", b)
		return 1
	}
	b, err := os.ReadFile(filepath.Join(stateDir, name))
	if err != nil {
		fmt.Println("no read-back ran")
		return 1
	}
	ls := readLines(filepath.Join(stateDir, name))
	if len(ls) == 0 {
		fmt.Println(what + ": none")
		return 0
	}
	fmt.Print(string(b) + "\n")
	return 1
}

func checkServes() int {
	var bad []string
	for i, n := range nodes {
		s, err := session(n, 10*time.Second)
		if err != nil {
			bad = append(bad, n+": "+err.Error())
			continue
		}
		k := fmt.Sprintf("serves-%s", n)
		err = s.Query(fmt.Sprintf("INSERT INTO %s.kv (k, v) VALUES (?, ?)", ks), k, strconv.Itoa(i)).Consistency(gocql.All).Exec()
		s.Close()
		if err != nil {
			bad = append(bad, n+": "+err.Error())
		}
	}
	if len(bad) > 0 {
		fmt.Println(strings.Join(bad, "; "))
		return 1
	}
	return 0
}

// ---- readiness and setup ----

// cmdReady asks the node's REST API, not CQL: gocql panics when a node accepts the connection
// and is not ready yet (a nil connection in its pool).
func cmdReady(addr string) int {
	if ok, _ := nodeReady(addr, 4*time.Second); ok {
		return 0
	}
	return 1
}

// nodeReady: the node's operation mode is NORMAL and it serves CQL.
func nodeReady(node string, timeout time.Duration) (bool, string) {
	st, body, err := rest(node, "GET", "/storage_service/operation_mode", timeout)
	if err != nil || st != 200 || !strings.Contains(body, "NORMAL") {
		return false, fmt.Sprintf("operation mode %d %s %v", st, trunc(body), err)
	}
	st, body, err = rest(node, "GET", "/storage_service/native_transport", timeout)
	if err != nil || st != 200 || !strings.Contains(body, "true") {
		return false, fmt.Sprintf("native transport %d %s %v", st, trunc(body), err)
	}
	return true, ""
}

func execAll(s *gocql.Session, stmts []string) error {
	for _, q := range stmts {
		if err := s.Query(q).Consistency(gocql.All).Exec(); err != nil {
			return fmt.Errorf("%s: %w", q, err)
		}
	}
	return nil
}

func cmdInit() int {
	if ok, why := waitUp(time.Now().Add(300 * time.Second)); !ok {
		fmt.Println("the three nodes are not all up:", why)
		return 1
	}
	s, err := session("n1", 60*time.Second)
	if err != nil {
		fmt.Println("n1:", err)
		return 1
	}
	defer s.Close()
	tab := ""
	if t := os.Getenv("SCY_TABLETS"); t == "on" || t == "off" {
		tab = fmt.Sprintf(" AND tablets = {'enabled': %v}", t == "on")
	}
	stmts := []string{
		fmt.Sprintf("CREATE KEYSPACE IF NOT EXISTS %s WITH replication = {'class': 'NetworkTopologyStrategy', 'replication_factor': 3}%s", ks, tab),
		fmt.Sprintf("CREATE TABLE IF NOT EXISTS %s.kv (k text PRIMARY KEY, v text)", ks),
		fmt.Sprintf("CREATE TABLE IF NOT EXISTS %s.cas (k text PRIMARY KEY, v int, log list<text>)", ks),
	}
	if err := execAll(s, stmts); err != nil {
		fmt.Println(err)
		return 1
	}
	for _, k := range casKeys {
		if _, err := s.Query(fmt.Sprintf("INSERT INTO %s.cas (k, v, log) VALUES (?, 0, []) IF NOT EXISTS", ks), k).Consistency(gocql.Quorum).MapScanCAS(map[string]any{}); err != nil {
			fmt.Println("cas", k, err)
			return 1
		}
	}
	var desc string
	if err := s.Query("SELECT JSON * FROM system_schema.keyspaces WHERE keyspace_name = ?", ks).Consistency(gocql.One).Scan(&desc); err == nil {
		fmt.Println(desc)
	}
	var ext map[string][]byte
	var gc string
	if err := s.Query("SELECT extensions FROM system_schema.tables WHERE keyspace_name = ? AND table_name = 'kv'", ks).Consistency(gocql.One).Scan(&ext); err == nil {
		gc = string(bytes.ToValidUTF8(ext["tombstone_gc"], []byte("?")))
	}
	fmt.Println("kv tombstone_gc:", gc)
	var tab2 string
	if err := s.Query("SELECT JSON * FROM system_schema.scylla_keyspaces WHERE keyspace_name = ?", ks).Consistency(gocql.One).Scan(&tab2); err == nil {
		fmt.Println(tab2)
	}
	return 0
}

func cmdCQL(node, q string) int {
	s, err := session(node, 30*time.Second)
	if err != nil {
		fmt.Println(err)
		return 1
	}
	defer s.Close()
	it := s.Query(q).Consistency(gocql.Quorum).Iter()
	for {
		m := map[string]any{}
		if !it.MapScan(m) {
			break
		}
		b, _ := json.Marshal(m)
		fmt.Println(string(b))
	}
	if err := it.Close(); err != nil {
		fmt.Println(err)
		return 1
	}
	return 0
}

func main() {
	if len(os.Args) < 2 {
		fmt.Fprintln(os.Stderr, "usage: scy ready|init|op|read|repair|compact|readback|check|cql ...")
		os.Exit(2)
	}
	var rc int
	switch os.Args[1] {
	case "ready":
		rc = cmdReady(os.Args[2])
	case "init":
		rc = cmdInit()
	case "op":
		rc = runOp(os.Args[2])
	case "read":
		rc = read()
	case "repair":
		rc = repair()
	case "compact":
		rc = compact()
	case "readback":
		rc = readBack()
	case "check":
		switch os.Args[2] {
		case "lwt":
			rc = checkFile("lwt", "lightweight transaction faults")
		case "batch":
			rc = checkFile("batch", "batches applied in part")
		case "serves":
			rc = checkServes()
		default:
			rc = 2
		}
	case "cql":
		rc = cmdCQL(os.Args[2], os.Args[3])
	default:
		rc = 2
	}
	os.Exit(rc)
}
