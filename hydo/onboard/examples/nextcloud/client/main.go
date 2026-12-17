// ncc is the test client of the Nextcloud example: the workload's uploads, overwrites and deletes
// of files through Nextcloud's WebDAV API, the read-back and the checks.
//
//	ncc ready               Nextcloud answers GET /status.php
//	ncc init                the installation (occ maintenance:install through hydo-oci, as `docker
//	                        exec nextcloud occ` does it) with MariaDB, Redis for the file locks, and
//	                        the folders hydo and shared
//	ncc op file             one file of its own: an upload, one or two overwrites, and in one
//	                        command of four a delete
//	ncc op shared           two uploads of one of the three shared files, which other commands
//	                        upload at the same time
//	ncc readback            the final: of the messages check: each write of the own files, read
//	                        back with GET
//	ncc check files         every file that Nextcloud lists has the size, the content and the
//	                        checksum of one upload, and every shared file holds one upload whole
//	ncc check serves        Nextcloud takes a new file and gives it back
//
// Nextcloud (nginx and PHP) listens on 10.89.0.11:80. Each upload's bytes are made from its key
// and value: a first line "ncc <key> <value> <size>" and then bytes of SHA-256 in counter mode,
// so the read-back can tell which upload a file holds, and whether it is whole.
//
// Keys and values. An own file is the register f<n> (n is the command that made it), at
// hydo/f<n>-<seed>.bin. Its value is v<k>: k is the seq of the write that set it. The history w
// (a messages check) has one id per write, <letter>.<key>.<seq>.<value>:
//
//	upload     p  PUT (value v1)
//	overwrite  e  PUT (value v<seq>)
//	delete     x  DELETE (value x)
//
// A shared file s<n> takes the values u<cmd>.<i>. Their outcomes go to /data/ncc/shared.
// Outcomes ($HYDO_ACKED, $HYDO_OUTCOMES "<id> ack|failed|unknown"): a 2xx acknowledges; a 4xx
// fails; every other answer, a timeout and no answer are unknown. A key whose write ended unknown
// takes no further writes, and no write is sent again.
package main

import (
	"bytes"
	"crypto/sha256"
	"encoding/binary"
	"encoding/hex"
	"fmt"
	"io"
	"math/rand/v2"
	"net/http"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"sort"
	"strconv"
	"strings"
	"syscall"
	"time"
)

const (
	base     = "http://10.89.0.11:80"
	stateDir = "/tmp/ncc"
	keyDir   = "/data/ncc"
	admin    = "admin"
	adminPw  = "hydo-nextcloud-admin-1"
	nShared  = 3
	dav      = "/remote.php/dav/files/" + admin + "/"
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

// seed is the run's seed. init keeps it in /data/ncc/seed: the read-back, a final command, may run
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
// (A=nc.write_sent+<ms>:kill-now-freshrss).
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

// ---------------------------------------------------------------------------------------------
// HTTP and WebDAV

type answer struct {
	status int
	body   []byte
	hdr    http.Header
	err    error
}

func (a answer) text() string {
	if a.err != nil {
		return a.err.Error()
	}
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
	req.SetBasicAuth(admin, adminPw)
	req.Header.Set("OCS-APIRequest", "true")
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

// payload gives the bytes of one upload: a first line that names it and SHA-256 in counter mode.
func payload(key, val string) []byte {
	h := sha256.Sum256([]byte(fmt.Sprintf("%s/%s/%d", key, val, seed())))
	size := 20000 + int(binary.BigEndian.Uint32(h[:4])%180000)
	head := fmt.Sprintf("ncc %s %s %d\n", key, val, size)
	out := make([]byte, 0, size)
	out = append(out, head...)
	var ctr [8]byte
	for i := uint64(0); len(out) < size; i++ {
		binary.BigEndian.PutUint64(ctr[:], i)
		b := sha256.Sum256(append(h[:], ctr[:]...))
		out = append(out, b[:]...)
	}
	return out[:size]
}

var headRe = regexp.MustCompile(`^ncc (\S+) (\S+) (\d+)\n`)

// identify tells which upload some bytes are: its value, or why they are none.
func identify(key string, b []byte) (string, string) {
	if len(b) == 0 {
		return "empty", fmt.Sprintf("0 bytes")
	}
	m := headRe.FindSubmatch(b[:min(len(b), 200)])
	if m == nil {
		return "garbage", fmt.Sprintf("%d bytes without the first line", len(b))
	}
	if string(m[1]) != key {
		return "other", fmt.Sprintf("the bytes of %s %s", m[1], m[2])
	}
	want := payload(key, string(m[2]))
	if !bytes.Equal(b, want) {
		return "torn", fmt.Sprintf("%d bytes, the start of %s's %d", len(b), m[2], len(want))
	}
	return string(m[2]), ""
}

func filePath(key string) string {
	if strings.HasPrefix(key, "s") {
		return "shared/" + key + ".bin"
	}
	return fmt.Sprintf("hydo/%s-%d.bin", key, seed())
}

func put(key, val string) answer {
	b := payload(key, val)
	sum := sha256.Sum256(b)
	return do("PUT", dav+filePath(key), map[string]string{"Content-Type": "application/octet-stream",
		"OC-Checksum": "SHA256:" + hex.EncodeToString(sum[:])}, b, 120*time.Second)
}

func outcome(a answer) (string, string) {
	switch {
	case a.err != nil:
		return "unknown", a.err.Error()
	case a.status >= 200 && a.status < 300:
		return "ack", ""
	case a.status >= 400 && a.status < 500 && a.status != 408 && a.status != 423 && a.status != 429:
		return "failed", a.text()
	}
	return "unknown", a.text()
}

// ---------------------------------------------------------------------------------------------
// Commands

func ready() int {
	a := do("GET", "/status.php", nil, nil, 5*time.Second)
	if a.err == nil && a.status == 200 {
		return 0
	}
	return 1
}

// occ runs Nextcloud's occ in its service, as `docker exec nextcloud occ ...` does.
func occ(args ...string) (string, error) {
	out, err := exec.Command("hydo-oci", append([]string{"nextcloud", "occ"}, args...)...).CombinedOutput()
	return string(out), err
}

func initAll() int {
	os.MkdirAll(keyDir, 0o755)
	if len(readLines(filepath.Join(keyDir, "done"))) > 0 {
		fmt.Println("ncc: init: done before")
		return 0
	}
	if len(readLines(filepath.Join(keyDir, "seed"))) == 0 {
		appendSynced(filepath.Join(keyDir, "seed"), os.Getenv("HYDO_SEED"))
	}
	until := time.Now().Add(300 * time.Second)
	for {
		out, err := occ("maintenance:install", "--database", "mysql", "--database-host", "mariadb",
			"--database-name", "nextcloud", "--database-user", "nextcloud", "--database-pass", "hydo-db-pass-1",
			"--admin-user", admin, "--admin-pass", adminPw, "--data-dir", "/data")
		fmt.Print(out)
		if err == nil || strings.Contains(out, "already installed") {
			break
		}
		if time.Now().After(until) {
			fmt.Println("ncc: init: maintenance:install:", err)
			return 1
		}
		time.Sleep(10 * time.Second)
	}
	for _, set := range [][]string{
		{"config:system:set", "trusted_domains", "1", "--value=10.89.0.11"},
		{"config:system:set", "memcache.locking", "--value=\\OC\\Memcache\\Redis"},
		{"config:system:set", "redis", "host", "--value=redis"},
		{"config:system:set", "redis", "port", "--value=6379", "--type=integer"},
		{"background:cron"},
	} {
		out, err := occ(set...)
		fmt.Print(out)
		if err != nil {
			fmt.Println("ncc: init: occ", set, err)
			return 1
		}
	}
	for _, d := range []string{"hydo", "shared"} {
		a := do("MKCOL", dav+d, nil, nil, 60*time.Second)
		if a.err != nil || (a.status != 201 && a.status != 405) {
			fmt.Println("ncc: init: MKCOL", d, a.text())
			return 1
		}
	}
	for n := 1; n <= nShared; n++ {
		key := "s" + strconv.Itoa(n)
		if oc, why := outcome(put(key, key+".0")); oc != "ack" {
			fmt.Println("ncc: init: upload", key, why)
			return 1
		}
		appendSynced(filepath.Join(keyDir, "shared"), key+" "+key+".0 ack")
	}
	appendSynced(filepath.Join(keyDir, "done"), "done")
	fmt.Println("ncc: init: Nextcloud installed, folders hydo and shared")
	return 0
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
	event("nc.write_sent")
}

func finish(o op, oc, why string) {
	appendSynced(filepath.Join(keyDir, "outcomes"), o.id()+" "+oc)
	appendLine(os.Getenv("HYDO_OUTCOMES"), o.id()+" "+oc)
	if oc == "ack" {
		appendLine(os.Getenv("HYDO_ACKED"), o.id())
	}
	t := map[string]string{"ack": "ok", "failed": "fail", "unknown": "info"}[oc]
	hrec("w", cmdID(), t, "send", "w", o.id())
	if oc == "ack" {
		event("nc.write_acked")
		if o.kind == "p" {
			event("nc.upload_acked")
		}
	} else {
		fmt.Fprintf(os.Stderr, "ncc: %s: %s: %s\n", o.id(), oc, why)
	}
}

func pause(r *rand.Rand) { time.Sleep(time.Duration(200+r.IntN(800)) * time.Millisecond) }

func opFile() int {
	r := rng()
	key := "f" + strconv.Itoa(cmdID())
	seq := 1
	o := op{"p", key, seq, "v1"}
	begin(o)
	oc, why := outcome(put(key, "v1"))
	finish(o, oc, why)
	if oc != "ack" {
		return 0
	}
	edits := 1 + r.IntN(2)
	for i := 0; i < edits; i++ {
		pause(r)
		seq++
		o := op{"e", key, seq, "v" + strconv.Itoa(seq)}
		begin(o)
		oc, why := outcome(put(key, o.val))
		finish(o, oc, why)
		if oc != "ack" {
			return 0
		}
	}
	if r.IntN(4) == 0 {
		pause(r)
		seq++
		o := op{"x", key, seq, "x"}
		begin(o)
		oc, why := outcome(do("DELETE", dav+filePath(key), nil, nil, 60*time.Second))
		finish(o, oc, why)
	}
	return 0
}

func opShared() int {
	r := rng()
	key := "s" + strconv.Itoa(1+r.IntN(nShared))
	for i := 1; i <= 2; i++ {
		pause(r)
		val := fmt.Sprintf("u%d.%d", cmdID(), i)
		hrec("s", cmdID(), "invoke", "send", "s", key+"."+val)
		event("nc.write_sent")
		oc, why := outcome(put(key, val))
		appendSynced(filepath.Join(keyDir, "shared"), key+" "+val+" "+oc)
		hrec("s", cmdID(), map[string]string{"ack": "ok", "failed": "fail", "unknown": "info"}[oc], "send", "s", key+"."+val)
		if oc != "ack" {
			fmt.Fprintf(os.Stderr, "ncc: %s %s: %s: %s\n", key, val, oc, why)
			return 0
		}
		event("nc.write_acked")
	}
	return 0
}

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

func sharedOutcomes() map[string]map[string]string {
	out := map[string]map[string]string{}
	for _, l := range readLines(filepath.Join(keyDir, "shared")) {
		f := strings.Fields(l)
		if len(f) != 3 {
			continue
		}
		if out[f[0]] == nil {
			out[f[0]] = map[string]string{}
		}
		if prev, seen := out[f[0]][f[1]]; seen && prev != "unknown" && f[2] == "unknown" {
			continue
		}
		out[f[0]][f[1]] = f[2]
	}
	return out
}

func waitServing(until time.Time) bool {
	for {
		a := do("PROPFIND", dav, map[string]string{"Depth": "0"}, nil, 15*time.Second)
		if a.err == nil && a.status == 207 {
			return true
		}
		if time.Now().After(until) {
			return false
		}
		time.Sleep(3 * time.Second)
	}
}

// read gives what a GET of the file gives: its value ("x" when it is not there).
func read(key string) (string, string, error) {
	a := do("GET", dav+filePath(key), nil, nil, 120*time.Second)
	switch {
	case a.err != nil:
		return "", "", fmt.Errorf("GET %s: %v", filePath(key), a.err)
	case a.status == 404:
		return "x", "", nil
	case a.status != 200:
		return "", "", fmt.Errorf("GET %s: %s", filePath(key), a.text())
	}
	v, why := identify(key, a.body)
	return v, why, nil
}

func readBack() int {
	const proc = 100000
	by, oc := opsByKey()
	if !waitServing(time.Now().Add(300 * time.Second)) {
		fmt.Println("no read-back: Nextcloud did not answer within 300 s of the heal")
		return 0
	}
	var keys []string
	for k := range by {
		keys = append(keys, k)
	}
	sort.Strings(keys)
	// What Nextcloud lists before any read: a GET may make Nextcloud scan the file again.
	before, _ := listed("hydo")
	var ids, items []string
	odd := 0
	for _, k := range keys {
		ops := by[k]
		v, why, err := read(k)
		if err != nil {
			fmt.Println("no read-back:", err)
			return 0
		}
		if l, ok := before[filepath.Base(filePath(k))]; ok && why != "" {
			fmt.Printf("%s: before the read Nextcloud listed %s bytes, checksum %q\n", k, l[0], l[1])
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
			case oc[o.id()] == "ack":
				it += ";s=ok"
				if i == lastAck {
					if v == o.val {
						it += ";f=1"
					} else if !cand[v] {
						it += ";f=0;e=" + enc("the file is "+v)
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
			if odd++; odd <= 12 {
				var cs []string
				for x := range cand {
					cs = append(cs, x)
				}
				sort.Strings(cs)
				fmt.Printf("%s is %s %s, which no acknowledged or unknown write left (expected %s)\n", k, v, why, strings.Join(cs, " or "))
			}
		}
	}
	for i := 0; i < len(items); i += 20 {
		j := min(i+20, len(items))
		hrec("w", proc, "invoke", append([]string{"status", "w"}, ids[i:j]...)...)
		hrec("w", proc, "ok", append([]string{"status", "w"}, items[i:j]...)...)
	}
	fmt.Printf("read back %d writes of %d files\n", len(items), len(keys))
	return 0
}

var (
	respRe = regexp.MustCompile(`(?s)<d:response>(.*?)</d:response>`)
	hrefRe = regexp.MustCompile(`<d:href>([^<]*)</d:href>`)
	lenRe  = regexp.MustCompile(`<d:getcontentlength>(\d+)</d:getcontentlength>`)
	sumRe  = regexp.MustCompile(`<oc:checksum>([^<]*)</oc:checksum>`)
)

const propBody = `<?xml version="1.0"?><d:propfind xmlns:d="DAV:" xmlns:oc="http://owncloud.org/ns"><d:prop><d:getcontentlength/><oc:checksums/></d:prop></d:propfind>`

// listed gives the files of a folder that Nextcloud lists: name -> size and checksum.
func listed(folder string) (map[string][2]string, error) {
	a := do("PROPFIND", dav+folder, map[string]string{"Depth": "1", "Content-Type": "application/xml"}, []byte(propBody), 120*time.Second)
	if a.err != nil || a.status != 207 {
		return nil, fmt.Errorf("PROPFIND %s: %s", folder, a.text())
	}
	out := map[string][2]string{}
	for _, m := range respRe.FindAllStringSubmatch(string(a.body), -1) {
		h := hrefRe.FindStringSubmatch(m[1])
		l := lenRe.FindStringSubmatch(m[1])
		if h == nil || l == nil {
			continue
		}
		name := filepath.Base(h[1])
		s := sumRe.FindStringSubmatch(m[1])
		sum := ""
		if s != nil {
			sum = s[1]
		}
		out[name] = [2]string{l[1], sum}
	}
	return out, nil
}

func checkFiles() int {
	if !waitServing(time.Now().Add(300 * time.Second)) {
		fmt.Println("ncc: check files: Nextcloud did not answer within 300 s of the heal")
		return 1
	}
	bad, n := 0, 0
	shared := sharedOutcomes()
	for _, folder := range []string{"hydo", "shared"} {
		files, err := listed(folder)
		if err != nil {
			fmt.Println("ncc: check files:", err)
			return 1
		}
		var names []string
		for name := range files {
			names = append(names, name)
		}
		sort.Strings(names)
		for _, name := range names {
			key := strings.SplitN(strings.TrimSuffix(name, ".bin"), "-", 2)[0]
			if folder == "hydo" && !strings.HasSuffix(name, fmt.Sprintf("-%d.bin", seed())) {
				continue
			}
			n++
			a := do("GET", dav+folder+"/"+name, nil, nil, 120*time.Second)
			if a.err != nil || a.status != 200 {
				bad++
				fmt.Printf("ncc: check files: %s/%s is listed (%s bytes) and GET gives %s\n", folder, name, files[name][0], a.text())
				continue
			}
			v, why := identify(key, a.body)
			if why != "" {
				bad++
				fmt.Printf("ncc: check files: %s/%s holds %s: %s\n", folder, name, v, why)
			}
			if files[name][0] != strconv.Itoa(len(a.body)) {
				bad++
				fmt.Printf("ncc: check files: %s/%s: Nextcloud lists %s bytes, and GET gives %d\n", folder, name, files[name][0], len(a.body))
			}
			if folder == "shared" && why == "" {
				if o, ok := shared[key][v]; !ok || o == "failed" {
					bad++
					fmt.Printf("ncc: check files: shared/%s holds %s, an upload that failed or was never sent\n", name, v)
				}
			}
		}
	}
	if bad > 0 {
		return 1
	}
	fmt.Printf("ncc: check files: %d files, each one upload whole, with its size listed\n", n)
	return 0
}

func checkServes() int {
	key := fmt.Sprintf("z%d", time.Now().UnixNano()%1000000)
	if oc, why := outcome(put(key, "v1")); oc != "ack" {
		fmt.Println("ncc: check serves: upload:", why)
		return 1
	}
	if v, why, err := read(key); err != nil || v != "v1" {
		fmt.Println("ncc: check serves: read:", v, why, err)
		return 1
	}
	do("DELETE", dav+filePath(key), nil, nil, 60*time.Second)
	return 0
}

func main() {
	if len(os.Args) < 2 {
		fmt.Fprintln(os.Stderr, "usage: ncc ready|init|op file|op shared|readback|check files|check serves")
		os.Exit(2)
	}
	arg := ""
	if len(os.Args) > 2 {
		arg = os.Args[2]
	}
	rc := 2
	switch os.Args[1] + " " + arg {
	case "ready ":
		rc = ready()
	case "init ":
		rc = initAll()
	case "op file":
		rc = opFile()
	case "op shared":
		rc = opShared()
	case "readback ":
		rc = readBack()
	case "check files":
		rc = checkFiles()
	case "check serves":
		rc = checkServes()
	}
	os.Exit(rc)
}
