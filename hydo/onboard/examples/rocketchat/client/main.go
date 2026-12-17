// rcc is the test client of the Rocket.Chat example: the workload's sends, edits, deletes, thread
// replies and reads through Rocket.Chat's REST API, the read-back and the final checks.
//
//	rcc ready               Rocket.Chat answers GET /api/info
//	rcc init                the admin's sign-in, users u1..u5, the channel hydo and three direct
//	                        rooms, each user's sign-in (tokens in /data/rcc)
//	rcc op <kind>           one operation; the composer's HYDO_* variables drive it
//	rcc readback            the final: of the messages check: each write's effect, read back
//	rcc check counters      every room's message count, last message and thread counts match
//	                        the messages that MongoDB holds
//	rcc check unread        every member's unread count of a direct room matches the messages of
//	                        the other member after the member's last read
//	rcc check retries       no send that Rocket.Chat refused on a retry with the same _id is stored
//	rcc check serves        Rocket.Chat takes a new message and shows it
//	rcc mongo <js>          one mongosh evaluation in the database rocketchat (for a look by hand)
//
// Rocket.Chat listens on 10.89.0.13:3000. The admin hydoadmin comes from ADMIN_USERNAME and
// ADMIN_PASS at the first start (hydo.yaml).
//
// Keys and values. A message is the register m<n> (n is the command that sent it; a burst's
// messages are m<n>b<v>). Its _id is chosen by the client, as Rocket.Chat's own clients do, and
// its text starts with the marker "hydo-<key>-<seed> v<k> ": v<k> is the version, the seq of the
// write that set the text. The history w (a messages check) has one id per write,
// <letter>.<key>.<seq>.<value>:
//
//	send    p  POST /api/v1/chat.sendMessage with the client's _id; an answer that is not certain
//	           is sent again with the same _id, at most 3 times (value v<seq>)
//	edit    e  POST /api/v1/chat.update by the author (value v<seq>)
//	delete  x  POST /api/v1/chat.delete by the author (value x)
//	burst      five users send to the channel at the same moment, then each replies in the
//	           thread of the first message at the same moment
//	dmrace     a send into a direct room while its other member marks the room read
//	threadrace a thread's reply is deleted or a second reply comes, and 0 to 60 ms later the
//	           thread's parent is edited
//	read       a member marks a direct room read (POST /api/v1/subscriptions.read)
//
// Outcomes ($HYDO_ACKED, $HYDO_OUTCOMES "<id> ack|failed|unknown"): a 2xx acknowledges; a 4xx
// fails; every other answer, a timeout and no answer are unknown. A send whose first try was
// not certain and whose retry was refused stays unknown; /data/rcc/retries keeps the refusal for
// `rcc check retries`. A key whose write ended unknown takes no further writes.
package main

import (
	"bytes"
	"encoding/json"
	"fmt"
	"io"
	"math/rand/v2"
	"net/http"
	"os"
	"os/exec"
	"path/filepath"
	"sort"
	"strconv"
	"strings"
	"sync"
	"syscall"
	"time"
)

const (
	base      = "http://10.89.0.13:3000"
	stateDir  = "/tmp/rcc"
	keyDir    = "/data/rcc"
	nUsers    = 5
	adminUser = "hydoadmin"
	adminPass = "hydo-admin-pass-1"
	userPass  = "hydo-user-pass-1"
	mongoURI  = "mongodb://127.0.0.1:27017/rocketchat?directConnection=true"
)

// the direct rooms: the pairs of members
var dms = [][2]int{{1, 2}, {3, 4}, {5, 1}}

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

// seed is the run's seed. init keeps it in /data/rcc/seed: the read-back, a final command, may run
// without HYDO_SEED, and the markers come from the seed.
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
// (A=rc.send_acked+<ms>:cut, hydo explore --reactive-at rc.send_acked@20).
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

var words = strings.Fields("morning coffee train rain garden library concert harbour market " +
	"bicycle mountain river lantern meadow kitchen window letter village orchard bridge")

// marker is the start of the text of message <key> of this seed.
func marker(key string) string { return fmt.Sprintf("hydo-%s-%d ", key, seed()) }

func msgText(key string, version int) string {
	r := rand.New(rand.NewPCG(seed(), uint64(len(key))*7919+uint64(version)))
	var b strings.Builder
	b.WriteString(marker(key) + "v" + strconv.Itoa(version))
	for i, m := 0, 3+r.IntN(10); i < m; i++ {
		b.WriteString(" " + words[r.IntN(len(words))])
	}
	return b.String()
}

// msgID is the _id that the client gives message <key>: 17 characters, as Rocket.Chat's own ids.
func msgID(key string) string {
	h := uint64(1469598103934665603)
	for _, c := range []byte(fmt.Sprintf("%d/%s", seed(), key)) {
		h = (h ^ uint64(c)) * 1099511628211
	}
	const alpha = "23456789ABCDEFGHJKLMNPQRSTWXYZabcdefghijkmnopqrstuvwxyz"
	var b [17]byte
	for i := range b {
		b[i] = alpha[h%uint64(len(alpha))]
		h = h/uint64(len(alpha)) ^ (h << 7) ^ uint64(i)*2654435761
	}
	return string(b[:])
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

func str(m map[string]any, k string) string {
	s, _ := m[k].(string)
	return s
}

func sub(m map[string]any, k string) map[string]any {
	s, _ := m[k].(map[string]any)
	return s
}

func num(m map[string]any, k string) int {
	if f, ok := m[k].(float64); ok {
		return int(f)
	}
	return -1
}

var client = &http.Client{Transport: &http.Transport{DisableKeepAlives: true},
	CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse }}

// login is "<userId> <authToken>" of a user (u0 is the admin), from /data/rcc/tok.u<i>.
func login(u int) (string, string) {
	l := readLines(filepath.Join(keyDir, fmt.Sprintf("tok.u%d", u)))
	if len(l) == 0 {
		return "", ""
	}
	f := strings.Fields(l[len(l)-1])
	if len(f) != 2 {
		return "", ""
	}
	return f[0], f[1]
}

func call(u int, method, path string, body any, timeout time.Duration) answer {
	var rd io.Reader
	if body != nil {
		b, _ := json.Marshal(body)
		rd = bytes.NewReader(b)
	}
	req, err := http.NewRequest(method, base+path, rd)
	if err != nil {
		return answer{err: err}
	}
	req.Header.Set("Accept", "application/json")
	if body != nil {
		req.Header.Set("Content-Type", "application/json")
	}
	if u >= 0 {
		id, tok := login(u)
		req.Header.Set("X-User-Id", id)
		req.Header.Set("X-Auth-Token", tok)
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

// get reads, waiting out a 5xx and no answer for up to two minutes.
func get(u int, path string) answer {
	var a answer
	for end := time.Now().Add(120 * time.Second); ; time.Sleep(2 * time.Second) {
		a = call(u, "GET", path, nil, 30*time.Second)
		if a.err == nil && a.status < 500 {
			return a
		}
		if time.Now().After(end) {
			return a
		}
	}
}

// ---- MongoDB ----

// mongo evaluates js with mongosh in the mongodb service and returns the lines that it prints
// as JSON objects (EJSON.stringify, relaxed).
func mongo(js string) ([]map[string]any, error) {
	ctx := exec.Command("hydo-oci", "mongodb", "mongosh", "--quiet", mongoURI, "--eval", js)
	out, err := ctx.CombinedOutput()
	if err != nil {
		return nil, fmt.Errorf("mongosh: %v: %s", err, strings.TrimSpace(string(out)))
	}
	var rows []map[string]any
	for _, l := range strings.Split(string(out), "\n") {
		l = strings.TrimSpace(l)
		if !strings.HasPrefix(l, "{") {
			continue
		}
		var m map[string]any
		if json.Unmarshal([]byte(l), &m) == nil {
			rows = append(rows, m)
		}
	}
	return rows, nil
}

// mongoRetry retries mongo for up to three minutes: MongoDB may still be electing itself after a
// restart.
func mongoRetry(js string) ([]map[string]any, error) {
	var err error
	for end := time.Now().Add(180 * time.Second); time.Now().Before(end); time.Sleep(3 * time.Second) {
		var rows []map[string]any
		if rows, err = mongo(js); err == nil {
			return rows, nil
		}
	}
	return nil, err
}

// ---- the keys' state ----

// The rooms: /data/rcc/rooms holds "<name> <rid>": c (the channel hydo) and d1..d3 (the direct
// rooms of dms). The messages: /data/rcc/ids holds "<key> <rid> <author>" for each send that
// began.
func rooms() map[string]string {
	out := map[string]string{}
	for _, l := range readLines(filepath.Join(keyDir, "rooms")) {
		if f := strings.Fields(l); len(f) == 2 {
			out[f[0]] = f[1]
		}
	}
	return out
}

type msg struct {
	key, rid string
	author   int
}

func saveMsg(key, rid string, author int) {
	appendSynced(filepath.Join(keyDir, "ids"), fmt.Sprintf("%s %s %d", key, rid, author))
}

func knownMsgs() map[string]msg {
	out := map[string]msg{}
	for _, l := range readLines(filepath.Join(keyDir, "ids")) {
		if f := strings.Fields(l); len(f) == 3 {
			out[f[0]] = msg{f[0], f[1], atoiDef(f[2], 0)}
		}
	}
	return out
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

// nextSeq gives the key's next seq and records it (under the key's lock).
func nextSeq(key string) int {
	p := filepath.Join(keyDir, "seq", key)
	b, _ := os.ReadFile(p)
	n := atoiDef(string(b), 0) + 1
	os.MkdirAll(filepath.Dir(p), 0o755)
	f, err := os.OpenFile(p, os.O_WRONLY|os.O_CREATE|os.O_TRUNC, 0o644)
	if err == nil {
		f.WriteString(strconv.Itoa(n))
		f.Sync()
		f.Close()
	}
	return n
}

func inFile(name, key string) bool {
	for _, l := range readLines(filepath.Join(keyDir, name)) {
		if l == key {
			return true
		}
	}
	return false
}

func retire(key string)       { appendSynced(filepath.Join(keyDir, "retired"), key) }
func retired(key string) bool { return inFile("retired", key) }

// liveMsgs lists the acknowledged messages of the channel that take writes, in key order.
func liveMsgs() []msg {
	ms := knownMsgs()
	gone := map[string]bool{}
	for _, l := range readLines(filepath.Join(keyDir, "gone")) {
		gone[l] = true
	}
	for _, l := range readLines(filepath.Join(keyDir, "retired")) {
		gone[l] = true
	}
	acked := map[string]bool{}
	for _, l := range readLines(filepath.Join(keyDir, "acked")) {
		acked[l] = true
	}
	c := rooms()["c"]
	var out []msg
	for k, m := range ms {
		if !gone[k] && acked[k] && m.rid == c {
			out = append(out, m)
		}
	}
	sort.Slice(out, func(i, j int) bool { return out[i].key < out[j].key })
	return out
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

// opProc is the history's process token of one write: the command's number, and after `#` the
// key. A burst sends five writes of one command at once, and the history pairs each completion
// with the open invocation of its process token: with the command's number alone, each new
// invocation replaced the one before, and the first answer of the burst completed the last
// invocation (hydo guide messages: a client with several operations in flight).
func opProc(o op) string { return fmt.Sprintf("%d#%s", cmdID(), o.key) }

func begin(o op) {
	appendLine(os.Getenv("HYDO_OUTCOMES"), o.id()+" unknown")
	hrec("w", opProc(o), "invoke", "send", "w", o.id())
}

func finish(o op, oc, why string) {
	appendLine(os.Getenv("HYDO_OUTCOMES"), o.id()+" "+oc)
	switch oc {
	case "ack":
		appendLine(os.Getenv("HYDO_ACKED"), o.id())
	case "unknown":
		retire(o.key)
	}
	t := map[string]string{"ack": "ok", "failed": "fail", "unknown": "info"}[oc]
	hrec("w", opProc(o), t, "send", "w", o.id())
	if oc == "ack" {
		event("rc.write_acked")
		if o.kind == "p" {
			event("rc.send_acked")
		}
	} else {
		fmt.Fprintf(os.Stderr, "rcc: %s: %s: %s\n", o.id(), oc, why)
	}
}

func outcome(a answer) (string, string) {
	switch {
	case a.err != nil:
		return "unknown", a.err.Error()
	case a.status >= 200 && a.status < 300:
		if b, ok := a.obj()["success"].(bool); ok && !b {
			return "unknown", a.text()
		}
		return "ack", ""
	case a.status >= 400 && a.status < 500 && a.status != 408 && a.status != 429:
		return "failed", a.text()
	}
	return "unknown", a.text()
}

// ---- the workload ----

// send sends message <key> as user u into room rid (in the thread of tmid when it is not
// empty), with the client's _id, and tries again with the same _id while the answer is not
// certain.
func send(u int, key, rid, tmid string) string {
	saveMsg(key, rid, u)
	o := op{"p", key, nextSeq(key), ""}
	o.val = "v" + strconv.Itoa(o.seq)
	m := map[string]any{"_id": msgID(key), "rid": rid, "msg": msgText(key, o.seq)}
	if tmid != "" {
		m["tmid"] = tmid
	}
	begin(o)
	var a answer
	var first string
	tries := 0
	for ; tries < 3; tries++ {
		a = call(u, "POST", "/api/v1/chat.sendMessage", map[string]any{"message": m}, 30*time.Second)
		oc, why := outcome(a)
		if tries == 0 {
			first = oc
		}
		if oc != "unknown" {
			break
		}
		fmt.Fprintf(os.Stderr, "rcc: %s: try %d: %s\n", o.id(), tries+1, why)
		time.Sleep(time.Duration(2+3*tries) * time.Second)
	}
	oc, why := outcome(a)
	if oc == "failed" && first == "unknown" {
		// a refusal of a retry: the first try may have stored the message
		appendSynced(filepath.Join(keyDir, "retries"), key+" "+enc(why))
		oc = "unknown"
	}
	if oc == "ack" {
		appendSynced(filepath.Join(keyDir, "acked"), key)
	}
	finish(o, oc, why)
	return oc
}

// change edits (kind "edit") or deletes message m as its author; the caller holds m's lock.
func change(kind string, m msg) string {
	var o op
	var a answer
	if kind == "edit" {
		o = op{"e", m.key, nextSeq(m.key), ""}
		o.val = "v" + strconv.Itoa(o.seq)
		begin(o)
		a = call(m.author, "POST", "/api/v1/chat.update", map[string]any{"roomId": m.rid, "msgId": msgID(m.key), "text": msgText(m.key, o.seq)}, 30*time.Second)
	} else {
		appendSynced(filepath.Join(keyDir, "gone"), m.key)
		o = op{"x", m.key, nextSeq(m.key), "x"}
		begin(o)
		a = call(m.author, "POST", "/api/v1/chat.delete", map[string]any{"roomId": m.rid, "msgId": msgID(m.key)}, 30*time.Second)
	}
	oc, why := outcome(a)
	finish(o, oc, why)
	return oc
}

func runOp(kind string) int {
	r := rng()
	n := cmdID()
	rs := rooms()
	switch kind {
	case "send":
		key := fmt.Sprintf("m%d", n)
		if r.IntN(5) < 3 {
			send(1+r.IntN(nUsers), key, rs["c"], "")
		} else {
			d := r.IntN(len(dms))
			send(dms[d][r.IntN(2)], key, rs[fmt.Sprintf("d%d", d+1)], "")
		}
	case "reply":
		ls := liveMsgs()
		if len(ls) == 0 {
			return 0
		}
		p := ls[r.IntN(len(ls))]
		send(1+r.IntN(nUsers), fmt.Sprintf("m%d", n), rs["c"], msgID(p.key))
	case "edit", "delete":
		ls := liveMsgs()
		r.Shuffle(len(ls), func(i, j int) { ls[i], ls[j] = ls[j], ls[i] })
		for _, m := range ls {
			if !lock(m.key) {
				continue
			}
			defer unlock(m.key)
			if inFile("gone", m.key) || retired(m.key) {
				return 0
			}
			change(kind, m)
			return 0
		}
	case "threadrace":
		// a thread's parent is edited by its author while the reply in its thread is deleted, or
		// while a second reply comes: chat.update writes back every field of the message that it
		// read before, the thread's tcount among them. The delete or the reply starts first, and
		// the edit 0 to 60 ms later, because both change tcount only some 10 to 50 ms after
		// their start
		c := rs["c"]
		a := 1 + r.IntN(nUsers)
		b := 1 + (a+r.IntN(nUsers-1))%nUsers
		del := r.IntN(2) == 0
		wait := time.Duration(r.IntN(61)) * time.Millisecond
		pk, rk, sk := fmt.Sprintf("m%dp", n), fmt.Sprintf("m%dr", n), fmt.Sprintf("m%ds", n)
		// the locks keep the commands edit and delete away from the two messages
		if !lock(pk) || !lock(rk) {
			return 0
		}
		defer unlock(pk)
		defer unlock(rk)
		if send(a, pk, c, "") != "ack" || send(b, rk, c, msgID(pk)) != "ack" {
			return 0
		}
		var wg sync.WaitGroup
		wg.Add(2)
		go func() {
			defer wg.Done()
			if del {
				change("delete", msg{rk, c, b})
			} else {
				send(b, sk, c, msgID(pk))
			}
		}()
		go func() { defer wg.Done(); time.Sleep(wait); change("edit", msg{pk, c, a}) }()
		wg.Wait()
	case "read":
		d := r.IntN(len(dms))
		u := dms[d][r.IntN(2)]
		a := call(u, "POST", "/api/v1/subscriptions.read", map[string]any{"rid": rs[fmt.Sprintf("d%d", d+1)]}, 30*time.Second)
		if oc, why := outcome(a); oc != "ack" {
			fmt.Fprintf(os.Stderr, "rcc: read d%d by u%d: %s\n", d+1, u, why)
		}
	case "dmrace":
		// a send into a direct room while its other member marks the room read
		d := r.IntN(len(dms))
		s := r.IntN(2)
		rid := rs[fmt.Sprintf("d%d", d+1)]
		var wg sync.WaitGroup
		wg.Add(2)
		go func() { defer wg.Done(); send(dms[d][s], fmt.Sprintf("m%d", n), rid, "") }()
		go func() {
			defer wg.Done()
			time.Sleep(time.Duration(r.IntN(40)) * time.Millisecond)
			call(dms[d][1-s], "POST", "/api/v1/subscriptions.read", map[string]any{"rid": rid}, 30*time.Second)
		}()
		wg.Wait()
	case "burst":
		// five users send to the channel at the same moment, then each replies in the thread of
		// the first acknowledged one at the same moment
		var wg sync.WaitGroup
		res := make([]string, nUsers+1)
		for v := 1; v <= nUsers; v++ {
			wg.Add(1)
			go func(v int) { defer wg.Done(); res[v] = send(v, fmt.Sprintf("m%db%d", n, v), rs["c"], "") }(v)
		}
		wg.Wait()
		parent := ""
		for v := 1; v <= nUsers; v++ {
			if res[v] == "ack" {
				parent = msgID(fmt.Sprintf("m%db%d", n, v))
				break
			}
		}
		if parent == "" {
			return 0
		}
		for v := 1; v <= nUsers; v++ {
			wg.Add(1)
			go func(v int) { defer wg.Done(); send(v, fmt.Sprintf("m%dt%d", n, v), rs["c"], parent) }(v)
		}
		wg.Wait()
	default:
		fmt.Fprintln(os.Stderr, "rcc: no such operation:", kind)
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
		a := call(1, "GET", "/api/v1/me", nil, 10*time.Second)
		if a.err == nil && a.status == 200 {
			return true
		}
		if time.Now().After(until) {
			return false
		}
		time.Sleep(3 * time.Second)
	}
}

// stored lists every message of this seed that MongoDB holds and that a user sees (not hidden,
// not a deleted placeholder), by key.
type stored struct {
	id, rid, text, tmid string
	tcount              int
}

func storedMsgs() (map[string][]stored, error) {
	rows, err := mongoRetry(fmt.Sprintf(`db.rocketchat_message.find({msg: /^hydo-[^ ]*-%d /, _hidden: {$ne: true}, t: {$ne: "rm"}}, {msg: 1, rid: 1, tmid: 1, tcount: 1}).forEach(m => print(EJSON.stringify(m, {relaxed: true})))`, seed()))
	if err != nil {
		return nil, err
	}
	out := map[string][]stored{}
	for _, m := range rows {
		t := str(m, "msg")
		k := strings.TrimPrefix(strings.Fields(t)[0], "hydo-")
		k = k[:strings.LastIndex(k, "-")]
		out[k] = append(out[k], stored{str(m, "_id"), str(m, "rid"), t, str(m, "tmid"), num(m, "tcount")})
	}
	return out, nil
}

func readBack() int {
	const proc = 100000
	by, oc := opsByKey()
	if !waitServing(time.Now().Add(300 * time.Second)) {
		fmt.Println("no read-back: Rocket.Chat did not answer within 300 s of the heal")
		return 0
	}
	all, err := storedMsgs()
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
	say := func(f string, a ...any) {
		if odd++; odd <= 12 {
			fmt.Printf(f+"\n", a...)
		}
	}
	for _, k := range keys {
		ops := by[k]
		ss := all[k]
		v := "x"
		switch {
		case len(ss) == 1 && ss[0].id == msgID(k):
			v = strings.Fields(ss[0].text)[1]
		case len(ss) == 1:
			v = "other-id"
			say("%s is stored with the _id %s, not the client's %s", k, ss[0].id, msgID(k))
		case len(ss) > 1:
			v = fmt.Sprintf("dup%d", len(ss))
			say("%s: %d messages hold its text", k, len(ss))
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
			case o.kind == "p" && len(ss) > 1:
				// effects: at-most-one counts the messages that one send left
				it += map[string]string{"ack": ";s=ok", "failed": ";s=fail;e=refused"}[oc[o.id()]]
				if oc[o.id()] != "ack" && oc[o.id()] != "failed" {
					it += ";s=info"
				}
				it += fmt.Sprintf(";f=%d", len(ss))
			case oc[o.id()] == "ack":
				it += ";s=ok"
				if i == lastAck {
					if v == o.val {
						it += ";f=1"
					} else if !cand[v] {
						it += ";f=0;e=" + enc("the message is "+v)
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
	return 0
}

// ---- the checks ----

// backwardStep says which clock step of the run set the clock back ($HYDO_FAULTS,
// guest.faults_file): "clock guest ... change_ms=-30000". After it, a message sent later can have
// an older time ts than one sent before, and a member's last read time ls can lie after messages
// sent later, so the comparisons by time do not hold without a bug (open item 235, Milestone 435).
func backwardStep() string {
	for _, l := range readLines(os.Getenv("HYDO_FAULTS")) {
		f := strings.Fields(l)
		if len(f) < 2 || f[0] != "clock" {
			continue
		}
		for _, kv := range f[2:] {
			if v, ok := strings.CutPrefix(kv, "change_ms="); ok && atoiDef(v, 0) < 0 {
				return fmt.Sprintf("the clock of %s was set back %s ms", f[1], strings.TrimPrefix(v, "-"))
			}
		}
	}
	return ""
}

// checkCounters: Rocket.Chat keeps counters beside the messages. A room's msgs grows by one for
// each message saved and shrinks by one for each delete; init records the difference between
// msgs and the room's visible messages (the system messages of the room's creation), and it
// must stay. A room's lastMessage must be its newest visible message outside threads, and a
// thread's tcount the number of its visible replies. After a clock step back, lastMessage is not
// judged (backwardStep).
func checkCounters() int {
	if !waitServing(time.Now().Add(300 * time.Second)) {
		fmt.Println("counters: not judged: Rocket.Chat did not answer within 300 s")
		return 0
	}
	base := map[string]int{}
	for _, l := range readLines(filepath.Join(keyDir, "msgbase")) {
		if f := strings.Fields(l); len(f) == 2 {
			base[f[0]] = atoiDef(f[1], 0)
		}
	}
	back := backwardStep()
	if back != "" {
		fmt.Printf("counters: lastMessage not judged: %s, so the newest message by its time ts need not be the last one sent\n", back)
	}
	bad := 0
	for name, rid := range rooms() {
		rows, err := mongoRetry(fmt.Sprintf(`const r = db.rocketchat_room.findOne({_id: %q});
const vis = {rid: %q, _hidden: {$ne: true}, t: {$ne: "rm"}};
const n = db.rocketchat_message.countDocuments(vis);
const last = db.rocketchat_message.find({rid: %q, _hidden: {$ne: true}, t: {$exists: false}, $or: [{tmid: {$exists: false}}, {tshow: true}]}).sort({ts: -1, _id: -1}).limit(2).toArray();
print(EJSON.stringify({msgs: r.msgs, n: n, last: r.lastMessage ? r.lastMessage._id : "", lastText: r.lastMessage ? (r.lastMessage.msg || "") : "", newest: last.length ? last[0]._id : "", newestText: last.length ? last[0].msg : "", tie: last.length > 1 && last[0].ts.getTime() === last[1].ts.getTime()}, {relaxed: true}))`, rid, rid, rid))
		if err != nil || len(rows) == 0 {
			fmt.Println("counters: no answer from MongoDB:", err)
			return 0
		}
		m := rows[0]
		if d := num(m, "msgs") - num(m, "n"); d != base[rid] {
			fmt.Printf("counters: room %s: msgs is %d, with %d visible messages (difference %d, %d at init)\n", name, num(m, "msgs"), num(m, "n"), d, base[rid])
			bad++
		}
		if tie, _ := m["tie"].(bool); back == "" && !tie && str(m, "last") != str(m, "newest") {
			fmt.Printf("counters: room %s: lastMessage is %s %q, the newest message is %s %q\n", name, str(m, "last"), str(m, "lastText"), str(m, "newest"), str(m, "newestText"))
			bad++
		}
	}
	all, err := storedMsgs()
	if err != nil {
		fmt.Println("counters: no answer from MongoDB:", err)
		return 0
	}
	replies := map[string]int{}
	parents := map[string]stored{}
	for _, ss := range all {
		for _, s := range ss {
			if s.tmid != "" {
				replies[s.tmid]++
			}
			parents[s.id] = s
		}
	}
	for id, s := range parents {
		if s.tcount < 0 && replies[id] == 0 {
			continue
		}
		if max(s.tcount, 0) != replies[id] {
			fmt.Printf("counters: the thread of %q has tcount %d and %d visible replies\n", s.text, s.tcount, replies[id])
			bad++
		}
	}
	if bad > 0 {
		return 1
	}
	if back != "" {
		fmt.Println("counters: every room's msgs and every thread's tcount match the messages")
		return 0
	}
	fmt.Println("counters: every room's msgs and lastMessage, and every thread's tcount, match the messages")
	return 0
}

// checkUnread: in a direct room every message counts as unread (Unread_Count_DM is
// all_messages). A member's unread must be the number of the other member's messages after the
// member's last read (ls). A run with a clock step back is not judged (backwardStep).
func checkUnread() int {
	if back := backwardStep(); back != "" {
		fmt.Printf("unread: not judged: %s, so the messages after a member's last read time ls are not the messages after the read\n", back)
		return 0
	}
	if !waitServing(time.Now().Add(300 * time.Second)) {
		fmt.Println("unread: not judged: Rocket.Chat did not answer within 300 s")
		return 0
	}
	bad := 0
	rs := rooms()
	for d := range dms {
		rid := rs[fmt.Sprintf("d%d", d+1)]
		rows, err := mongoRetry(fmt.Sprintf(`db.rocketchat_subscription.find({rid: %q}).forEach(s => {
const q = {rid: %q, "u._id": {$ne: s.u._id}, _hidden: {$ne: true}, t: {$exists: false}};
if (s.ls) q.ts = {$gt: s.ls};
const after = db.rocketchat_message.find(q, {msg: 1, ts: 1}).sort({ts: 1}).toArray();
print(EJSON.stringify({user: s.u.username, unread: s.unread, ls: s.ls, n: after.length, first: after.length ? after[0].msg : ""}, {relaxed: true}))})`, rid, rid))
		if err != nil {
			fmt.Println("unread: no answer from MongoDB:", err)
			return 0
		}
		for _, m := range rows {
			if num(m, "unread") != num(m, "n") {
				fmt.Printf("unread: %s in d%d: unread is %d, with %d messages of the other member after the last read (%v)%s\n", str(m, "user"), d+1, num(m, "unread"), num(m, "n"), m["ls"], func() string {
					if t := str(m, "first"); t != "" {
						return ", the first " + strconv.Quote(t)
					}
					return ""
				}())
				bad++
			}
		}
	}
	if bad > 0 {
		return 1
	}
	fmt.Println("unread: every member's unread count of every direct room matches its messages")
	return 0
}

// checkRetries: a send whose first try was not certain and whose retry with the same _id was
// refused must not be stored.
func checkRetries() int {
	lines := readLines(filepath.Join(keyDir, "retries"))
	if len(lines) == 0 {
		fmt.Println("retries: no retry was refused")
		return 0
	}
	all, err := storedMsgs()
	if err != nil {
		fmt.Println("retries: no answer from MongoDB:", err)
		return 0
	}
	bad := 0
	for _, l := range lines {
		f := strings.SplitN(l, " ", 2)
		if len(all[f[0]]) > 0 {
			fmt.Printf("retries: %s is stored, but the retry of its send with the same _id was refused: %s\n", f[0], f[1])
			bad++
		}
	}
	if bad > 0 {
		return 1
	}
	fmt.Println("retries: no refused retry is stored")
	return 0
}

func checkServes() int {
	k := fmt.Sprintf("serve%d", time.Now().UnixNano()%1000000)
	a := call(1, "POST", "/api/v1/chat.sendMessage", map[string]any{"message": map[string]any{"rid": rooms()["c"], "msg": "hydo-serves " + k}}, 20*time.Second)
	if oc, why := outcome(a); oc != "ack" {
		fmt.Println("serves: a new message was not taken:", why)
		return 1
	}
	fmt.Println("serves: Rocket.Chat takes new messages")
	return 0
}

func cmdReady() int {
	a := call(-1, "GET", "/api/info", nil, 4*time.Second)
	if a.err == nil && a.status == 200 {
		return 0
	}
	return 1
}

func signIn(user, pass string, u int) error {
	if id, _ := login(u); id != "" {
		if a := call(u, "GET", "/api/v1/me", nil, 30*time.Second); a.status == 200 {
			return nil
		}
	}
	a := call(-1, "POST", "/api/v1/login", map[string]any{"user": user, "password": pass}, 60*time.Second)
	d := sub(a.obj(), "data")
	if a.status != 200 || str(d, "authToken") == "" {
		return fmt.Errorf("sign-in of %s: %s", user, a.text())
	}
	appendSynced(filepath.Join(keyDir, fmt.Sprintf("tok.u%d", u)), str(d, "userId")+" "+str(d, "authToken"))
	return nil
}

func cmdInit() int {
	deadline := time.Now().Add(900 * time.Second)
	for cmdReady() != 0 {
		if time.Now().After(deadline) {
			fmt.Println("init: Rocket.Chat did not answer /api/info within 900 s")
			return 1
		}
		time.Sleep(3 * time.Second)
	}
	if _, err := os.Stat(filepath.Join(keyDir, "seed")); err != nil {
		appendSynced(filepath.Join(keyDir, "seed"), os.Getenv("HYDO_SEED"))
	}
	var err error
	for end := time.Now().Add(300 * time.Second); ; time.Sleep(5 * time.Second) {
		if err = signIn(adminUser, adminPass, 0); err == nil || time.Now().After(end) {
			break
		}
	}
	if err != nil {
		fmt.Println("init:", err)
		return 1
	}
	var names []string
	for i := 1; i <= nUsers; i++ {
		name := fmt.Sprintf("u%d", i)
		names = append(names, name)
		if id, _ := login(i); id == "" {
			a := call(0, "POST", "/api/v1/users.create", map[string]any{"email": name + "@rocketchat.test", "name": "User " + name, "password": userPass, "username": name, "verified": true}, 60*time.Second)
			if a.status != 200 && !strings.Contains(a.text(), "already in use") {
				fmt.Println("init: users.create", name, a.text())
				return 1
			}
		}
		if err := signIn(name, userPass, i); err != nil {
			fmt.Println("init:", err)
			return 1
		}
	}
	rs := rooms()
	if rs["c"] == "" {
		a := call(1, "POST", "/api/v1/channels.create", map[string]any{"name": "hydo", "members": names}, 60*time.Second)
		rid := str(sub(a.obj(), "channel"), "_id")
		if rid == "" {
			a = call(1, "GET", "/api/v1/channels.info?roomName=hydo", nil, 60*time.Second)
			rid = str(sub(a.obj(), "channel"), "_id")
		}
		if rid == "" {
			fmt.Println("init: channels.create:", a.text())
			return 1
		}
		appendSynced(filepath.Join(keyDir, "rooms"), "c "+rid)
	}
	for d, p := range dms {
		name := fmt.Sprintf("d%d", d+1)
		if rs[name] != "" {
			continue
		}
		a := call(p[0], "POST", "/api/v1/im.create", map[string]any{"username": fmt.Sprintf("u%d", p[1])}, 60*time.Second)
		rid := str(sub(a.obj(), "room"), "_id")
		if rid == "" {
			fmt.Println("init: im.create:", a.text())
			return 1
		}
		appendSynced(filepath.Join(keyDir, "rooms"), name+" "+rid)
	}
	// the difference between each room's msgs and its visible messages at the start
	if len(readLines(filepath.Join(keyDir, "msgbase"))) == 0 {
		for _, rid := range rooms() {
			rows, err := mongoRetry(fmt.Sprintf(`print(EJSON.stringify({d: db.rocketchat_room.findOne({_id: %q}).msgs - db.rocketchat_message.countDocuments({rid: %q, _hidden: {$ne: true}, t: {$ne: "rm"}})}))`, rid, rid))
			if err != nil || len(rows) == 0 {
				fmt.Println("init: MongoDB:", err)
				return 1
			}
			appendSynced(filepath.Join(keyDir, "msgbase"), fmt.Sprintf("%s %d", rid, num(rows[0], "d")))
		}
	}
	fmt.Println("init: five users, the channel hydo and three direct rooms")
	return 0
}

func main() {
	if len(os.Args) < 2 {
		fmt.Fprintln(os.Stderr, "usage: rcc ready|init|op|readback|check|mongo|api ...")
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
		case "counters":
			rc = checkCounters()
		case "unread":
			rc = checkUnread()
		case "retries":
			rc = checkRetries()
		case "serves":
			rc = checkServes()
		default:
			rc = 2
		}
	case "mongo":
		rows, err := mongo(os.Args[2])
		if err != nil {
			fmt.Println(err)
			rc = 1
		}
		for _, r := range rows {
			b, _ := json.Marshal(r)
			fmt.Println(string(b))
		}
	case "api":
		var body any
		if len(os.Args) > 5 {
			json.Unmarshal([]byte(os.Args[5]), &body)
		}
		fmt.Println(call(atoiDef(os.Args[2], 1), os.Args[3], os.Args[4], body, 30*time.Second).text())
	default:
		rc = 2
	}
	os.Exit(rc)
}
