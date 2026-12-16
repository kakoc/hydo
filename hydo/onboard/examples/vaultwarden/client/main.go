// vwc is the test client of the Vaultwarden example: the workload's saves, edits and deletes of
// vault items through the Bitwarden API that Vaultwarden serves, the read-back and the checks.
//
//	vwc ready               Vaultwarden answers GET /alive
//	vwc init                the account hydo@example.test (the registration without e-mail, as
//	                        Bitwarden's clients do it), its sign-in, and the folder hydo
//	vwc op save             one item: a save, then one or two edits of its password, and a
//	                        delete in one command of four (the composer's HYDO_* variables)
//	vwc readback            the final: of the messages check: each write's effect, read back
//	vwc check sync          every item that the server holds is in the account's sync, and the
//	                        account's revision date is not older than any item's
//	vwc check serves        Vaultwarden takes a new item and shows it
//
// Vaultwarden listens on 10.89.0.11:80. A Bitwarden client encrypts every field before it sends
// it; the server stores the encrypted strings as they come and never reads them. So vwc sends
// strings in the client's format ("2.<iv>|<data>|<mac>", base64), and the data part holds the
// item's key and version in plain text, which the read-back decodes.
//
// Keys and values. An item is the register c<n> (n is the command that saved it). Its name holds
// "hydo-<key>-<seed>" and its password the version v<k>: k is the seq of the write that set it.
// The history w (a messages check) has one id per write, <letter>.<key>.<seq>.<value>:
//
//	save    p  POST /api/ciphers (value v<seq>)
//	edit    e  PUT /api/ciphers/<id> (value v<seq>)
//	delete  x  DELETE /api/ciphers/<id> (value x)
//
// Outcomes ($HYDO_ACKED, $HYDO_OUTCOMES "<id> ack|failed|unknown"): a 2xx acknowledges; a 4xx
// fails; every other answer, a timeout and no answer are unknown. A key whose write ended unknown
// takes no further writes. A save is never sent again: the server chooses the item's id, so a
// second try would make a second item.
package main

import (
	"bytes"
	"crypto/sha256"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"io"
	"math/rand/v2"
	"net/http"
	"net/url"
	"os"
	"path/filepath"
	"sort"
	"strconv"
	"strings"
	"syscall"
	"time"
)

const (
	base     = "http://10.89.0.11:80"
	stateDir = "/tmp/vwc"
	keyDir   = "/data/vwc"
	email    = "hydo@example.test"
	// the master password hash that a client derives; the server hashes it again and compares
	mpHash = "aHlkby1tYXN0ZXItcGFzc3dvcmQtaGFzaC0xLTIzNDU2Nzg5MDEyMzQ1Ng=="
	device = "6f0a5b5e-2a1c-4c2f-9a55-0d6e3b7c1a11"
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

// seed is the run's seed. init keeps it in /data/vwc/seed: the read-back, a final command, may run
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
// (A=vw.save_acked+<ms>:cut, hydo explore --reactive-at vw.save_acked@20).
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

// encString is a string in the format of a Bitwarden client's encrypted field (type 2,
// AES-CBC-256 with HMAC-SHA256): the server checks the shape, not the content. The data part
// holds the plain text, so the read-back can decode it.
func encString(plain string) string {
	iv := sha256.Sum256([]byte("iv" + plain))
	mac := sha256.Sum256([]byte("mac" + plain))
	b := base64.StdEncoding.EncodeToString
	return "2." + b(iv[:16]) + "|" + b([]byte(plain)) + "|" + b(mac[:])
}

func decString(s string) string {
	p := strings.Split(strings.TrimPrefix(s, "2."), "|")
	if len(p) != 3 {
		return ""
	}
	d, err := base64.StdEncoding.DecodeString(p[1])
	if err != nil {
		return ""
	}
	return string(d)
}

func itemName(key string) string { return fmt.Sprintf("hydo-%s-%d", key, seed()) }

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
	// the header of a Bitwarden client; Vaultwarden logs an ERROR for a request without it
	req.Header.Set("Bitwarden-Client-Version", "2026.11.0")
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
		return answer{status: resp.StatusCode, err: err}
	}
	return answer{status: resp.StatusCode, body: b}
}

func jsonBody(v any) []byte {
	b, _ := json.Marshal(v)
	return b
}

// field reads a JSON field by its name in either case (Vaultwarden answers in camelCase; older
// versions in PascalCase).
func field(m map[string]any, name string) any {
	if v, ok := m[name]; ok {
		return v
	}
	for k, v := range m {
		if strings.EqualFold(k, name) {
			return v
		}
	}
	return nil
}

func str(m map[string]any, name string) string {
	if s, ok := field(m, name).(string); ok {
		return s
	}
	return ""
}

// session: the access token and the refresh token in /tmp/vwc (lost with a power cut: a new
// sign-in then), the account's id in /data/vwc/user.
func tokenFile() string { return filepath.Join(stateDir, "token") }

func signIn() error {
	f := url.Values{}
	f.Set("grant_type", "password")
	f.Set("username", email)
	f.Set("password", mpHash)
	f.Set("scope", "api offline_access")
	f.Set("client_id", "web")
	f.Set("device_type", "9")
	f.Set("device_identifier", device)
	f.Set("device_name", "hydo")
	a := do("POST", "/identity/connect/token", map[string]string{"Content-Type": "application/x-www-form-urlencoded"}, []byte(f.Encode()), 30*time.Second)
	if a.err != nil || a.status != 200 {
		return fmt.Errorf("sign-in: %v %s", a.err, a.text())
	}
	return saveTokens(a)
}

func saveTokens(a answer) error {
	o := a.obj()
	at, rt := str(o, "access_token"), str(o, "refresh_token")
	if at == "" {
		return fmt.Errorf("sign-in: no access_token: %s", a.text())
	}
	os.MkdirAll(stateDir, 0o755)
	return os.WriteFile(tokenFile(), []byte(at+"\n"+rt+"\n"), 0o644)
}

func refresh() error {
	l := readLines(tokenFile())
	if len(l) < 2 {
		return signIn()
	}
	f := url.Values{}
	f.Set("grant_type", "refresh_token")
	f.Set("refresh_token", l[1])
	f.Set("client_id", "web")
	a := do("POST", "/identity/connect/token", map[string]string{"Content-Type": "application/x-www-form-urlencoded"}, []byte(f.Encode()), 30*time.Second)
	if a.err != nil || a.status != 200 {
		return signIn()
	}
	return saveTokens(a)
}

// call sends one API request with the session; a 401 signs in again and sends it once more,
// because a 401 had no effect.
func call(method, path string, body any, timeout time.Duration) answer {
	if len(readLines(tokenFile())) == 0 {
		if err := signIn(); err != nil {
			return answer{err: err}
		}
	}
	var b []byte
	if body != nil {
		b = jsonBody(body)
	}
	for try := 0; ; try++ {
		h := map[string]string{"Authorization": "Bearer " + readLines(tokenFile())[0]}
		if body != nil {
			h["Content-Type"] = "application/json"
		}
		a := do(method, path, h, b, timeout)
		if a.status != 401 || try > 0 {
			return a
		}
		if err := refresh(); err != nil {
			return answer{err: err}
		}
	}
}

func userID() string {
	l := readLines(filepath.Join(keyDir, "user"))
	if len(l) == 0 {
		return ""
	}
	return l[0]
}

func folderID() string {
	l := readLines(filepath.Join(keyDir, "folder"))
	if len(l) == 0 {
		return ""
	}
	return l[0]
}

// ---- init ----

func ready() int {
	a := do("GET", "/alive", nil, nil, 5*time.Second)
	if a.err == nil && a.status == 200 {
		return 0
	}
	return 1
}

func initAll() int {
	os.MkdirAll(keyDir, 0o755)
	if userID() != "" {
		fmt.Println("vwc: init: done before")
		return 0
	}
	appendSynced(filepath.Join(keyDir, "seed"), os.Getenv("HYDO_SEED"))
	// the registration without e-mail: the server answers the verification token itself
	a := do("POST", "/identity/accounts/register/send-verification-email",
		map[string]string{"Content-Type": "application/json", "Accept": "application/json"},
		jsonBody(map[string]any{"email": email, "name": "hydo"}), 30*time.Second)
	var tok string
	if a.err != nil || a.status != 200 || json.Unmarshal(a.body, &tok) != nil {
		fmt.Println("vwc: init: send-verification-email:", a.err, a.text())
		return 1
	}
	reg := map[string]any{
		"email": email, "emailVerificationToken": tok, "name": "hydo",
		"kdf": 0, "kdfIterations": 600000,
		"key":                encString("hydo user key"),
		"masterPasswordHash": mpHash,
		"masterPasswordHint": "",
		"keys": map[string]any{
			"publicKey":           base64.StdEncoding.EncodeToString([]byte("hydo public key")),
			"encryptedPrivateKey": encString("hydo private key"),
		},
	}
	a = do("POST", "/identity/accounts/register/finish", map[string]string{"Content-Type": "application/json"}, jsonBody(reg), 60*time.Second)
	if a.err != nil || a.status/100 != 2 {
		fmt.Println("vwc: init: register/finish:", a.err, a.text())
		return 1
	}
	if err := signIn(); err != nil {
		fmt.Println("vwc: init:", err)
		return 1
	}
	a = call("GET", "/api/accounts/profile", nil, 30*time.Second)
	uid := str(a.obj(), "id")
	if uid == "" {
		fmt.Println("vwc: init: profile:", a.err, a.text())
		return 1
	}
	a = call("POST", "/api/folders", map[string]any{"name": encString("hydo folder")}, 30*time.Second)
	fid := str(a.obj(), "id")
	if fid == "" {
		fmt.Println("vwc: init: folder:", a.err, a.text())
		return 1
	}
	appendSynced(filepath.Join(keyDir, "folder"), fid)
	appendSynced(filepath.Join(keyDir, "user"), uid)
	fmt.Println("vwc: init: account", uid, "folder", fid)
	return 0
}

// ---- the workload ----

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
		event("vw.write_acked")
		if o.kind == "p" {
			event("vw.save_acked")
		}
	} else {
		fmt.Fprintf(os.Stderr, "vwc: %s: %s: %s\n", o.id(), oc, why)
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

func cipherBody(key string, version int) map[string]any {
	return map[string]any{
		"type":         1,
		"name":         encString(itemName(key)),
		"notes":        nil,
		"folderId":     folderID(),
		"encryptedFor": userID(),
		"favorite":     false,
		"reprompt":     0,
		"login": map[string]any{
			"username": encString("user-" + key),
			"password": encString("v" + strconv.Itoa(version)),
			"uris":     []any{map[string]any{"uri": encString("https://" + key + ".example.test"), "match": nil}},
		},
	}
}

// opSave: one item. The save, then one or two edits of its password, and in one command of four
// a delete. The writes of one command run in order; a write whose outcome is not certain ends the
// command, so a key's later writes never race an earlier unknown one.
func opSave() int {
	r := rng()
	key := "c" + strconv.Itoa(cmdID())
	seq := 1
	o := op{"p", key, seq, "v1"}
	begin(o)
	a := call("POST", "/api/ciphers", cipherBody(key, seq), 30*time.Second)
	oc, why := outcome(a)
	cid := str(a.obj(), "id")
	if oc == "ack" && cid == "" {
		oc, why = "unknown", "no id in the answer: "+a.text()
	}
	if oc == "ack" {
		appendSynced(filepath.Join(keyDir, "ids"), key+" "+cid)
	}
	finish(o, oc, cid, why)
	if oc != "ack" {
		return 0
	}
	edits := 1 + r.IntN(2)
	for i := 0; i < edits; i++ {
		time.Sleep(time.Duration(200+r.IntN(800)) * time.Millisecond)
		seq++
		o := op{"e", key, seq, "v" + strconv.Itoa(seq)}
		begin(o)
		a := call("PUT", "/api/ciphers/"+cid, cipherBody(key, seq), 30*time.Second)
		oc, why := outcome(a)
		finish(o, oc, cid, why)
		if oc != "ack" {
			return 0
		}
	}
	if r.IntN(4) == 0 {
		time.Sleep(time.Duration(200+r.IntN(800)) * time.Millisecond)
		seq++
		o := op{"x", key, seq, "x"}
		begin(o)
		a := call("DELETE", "/api/ciphers/"+cid, nil, 30*time.Second)
		oc, why := outcome(a)
		finish(o, oc, cid, why)
	}
	return 0
}

// ---- the read-back ----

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

func waitServing(until time.Time) bool {
	for {
		a := call("GET", "/api/accounts/revision-date", nil, 10*time.Second)
		if a.err == nil && a.status == 200 {
			return true
		}
		if time.Now().After(until) {
			return false
		}
		time.Sleep(3 * time.Second)
	}
}

type stored struct {
	id, version, folder, rev string
}

// storedItems lists every item of this seed that the account holds (GET /api/ciphers), by key.
func storedItems() (map[string][]stored, error) {
	a := call("GET", "/api/ciphers", nil, 60*time.Second)
	if a.err != nil || a.status != 200 {
		return nil, fmt.Errorf("GET /api/ciphers: %v %s", a.err, a.text())
	}
	data, _ := field(a.obj(), "data").([]any)
	out := map[string][]stored{}
	suffix := fmt.Sprintf("-%d", seed())
	for _, x := range data {
		m, _ := x.(map[string]any)
		name := decString(str(m, "name"))
		if !strings.HasPrefix(name, "hydo-") || !strings.HasSuffix(name, suffix) {
			continue
		}
		key := strings.TrimSuffix(strings.TrimPrefix(name, "hydo-"), suffix)
		login, _ := field(m, "login").(map[string]any)
		out[key] = append(out[key], stored{str(m, "id"), decString(str(login, "password")), str(m, "folderId"), str(m, "revisionDate")})
	}
	return out, nil
}

func readBack() int {
	const proc = 100000
	by, oc := opsByKey()
	if !waitServing(time.Now().Add(300 * time.Second)) {
		fmt.Println("no read-back: Vaultwarden did not answer within 300 s of the heal")
		return 0
	}
	all, err := storedItems()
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
		case len(ss) == 1:
			v = ss[0].version
		case len(ss) > 1:
			v = fmt.Sprintf("dup%d", len(ss))
			say("%s: %d items hold its name", k, len(ss))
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
						it += ";f=0;e=" + enc("the item is "+v)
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

// checkSync: a Bitwarden client asks /api/accounts/revision-date and runs a full sync only when
// the date moved since its last sync. So every item must be in /api/sync, and the account's
// revision date must not be older than any item's revision date: an item changed after the
// account's date reaches no client that synced before. A run whose clock stepped back is not
// judged on the dates ($HYDO_FAULTS).
func checkSync() int {
	if !waitServing(time.Now().Add(300 * time.Second)) {
		fmt.Println("vwc: check sync: Vaultwarden did not answer within 300 s of the heal")
		return 1
	}
	a := call("GET", "/api/accounts/revision-date", nil, 30*time.Second)
	acct, err := strconv.ParseInt(strings.TrimSpace(string(a.body)), 10, 64)
	if err != nil {
		fmt.Println("vwc: check sync: revision-date:", a.text())
		return 1
	}
	s := call("GET", "/api/sync?excludeDomains=true", nil, 60*time.Second)
	if s.err != nil || s.status != 200 {
		fmt.Println("vwc: check sync: /api/sync:", s.err, s.text())
		return 1
	}
	inSync := map[string]bool{}
	cs, _ := field(s.obj(), "ciphers").([]any)
	for _, x := range cs {
		m, _ := x.(map[string]any)
		inSync[str(m, "id")] = true
	}
	all, err := storedItems()
	if err != nil {
		fmt.Println("vwc: check sync:", err)
		return 1
	}
	// a backward clock step gives later changes older dates (Vaultwarden dates its changes with
	// the wall clock); the order of the dates is judged only in a run without one
	stepBack := false
	for _, l := range readLines(os.Getenv("HYDO_FAULTS")) {
		if strings.HasPrefix(l, "clock ") && strings.Contains(l, "change_ms=-") {
			stepBack = true
		}
	}
	if stepBack {
		fmt.Println("vwc: check sync: the clock stepped back: the revision dates are not judged")
	}
	bad := 0
	for k, ss := range all {
		for _, st := range ss {
			if !inSync[st.id] {
				bad++
				fmt.Printf("vwc: check sync: %s (%s) is not in /api/sync\n", k, st.id)
			}
			t, err := time.Parse(time.RFC3339Nano, st.rev)
			if err == nil && !stepBack && t.UnixMilli() > acct+1000 {
				bad++
				fmt.Printf("vwc: check sync: %s changed at %s, after the account's revision date %s\n", k, st.rev, time.UnixMilli(acct).UTC().Format(time.RFC3339Nano))
			}
		}
	}
	if bad > 0 {
		return 1
	}
	fmt.Printf("vwc: check sync: %d items, all in the sync, account revision %d\n", len(all), acct)
	return 0
}

func checkServes() int {
	key := fmt.Sprintf("s%d", time.Now().UnixNano()%1000000)
	a := call("POST", "/api/ciphers", cipherBody(key, 1), 20*time.Second)
	cid := str(a.obj(), "id")
	if a.err != nil || a.status != 200 || cid == "" {
		fmt.Println("vwc: check serves: save:", a.err, a.text())
		return 1
	}
	g := call("GET", "/api/ciphers/"+cid, nil, 20*time.Second)
	if g.err != nil || g.status != 200 {
		fmt.Println("vwc: check serves: read:", g.err, g.text())
		return 1
	}
	call("DELETE", "/api/ciphers/"+cid, nil, 20*time.Second)
	return 0
}

func main() {
	if len(os.Args) < 2 {
		fmt.Fprintln(os.Stderr, "usage: vwc ready|init|op save|readback|check sync|check serves")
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
		case len(os.Args) > 2 && os.Args[2] == "sync":
			rc = checkSync()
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
