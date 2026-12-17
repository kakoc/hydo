// acc is the test client of the Actual Budget example: the workload's changes to a budget through
// the sync server's API, as Actual's own clients send them, the read-back and the checks.
//
//	acc ready               the server answers GET /health
//	acc init                the server's password (bootstrap), a sign-in, and the shared budget
//	                        file hydo (an upload, then its first sync)
//	acc op change           one record of the shared budget: a transaction or a category's
//	                        budgeted amount; a create, one or two edits, and in one command of
//	                        four a delete (the composer's HYDO_* variables)
//	acc op file             one budget file of its own: an upload, a first change synced into
//	                        it, and a second upload
//	acc readback            the final: of the messages check: each write's effect, read back
//	acc check merkle        the trie that the server sends with each sync agrees with the
//	                        messages that it stores, for every budget of the run
//	acc check serves        the server takes a new change and sends it back
//
// The sync server listens on 10.89.0.11:5006. Actual's clients keep the budget in a local
// SQLite file and send every change to the server as a CRDT message: a dataset (the table), a
// row, a column, a value, and a hybrid logical clock's timestamp. The server stores the messages
// of each budget (POST /sync/sync, protobuf) and keeps a Merkle trie of their timestamps, which
// the clients compare with their own to find what they lack. A budget file (POST
// /sync/upload-user-file) is the snapshot that a new device downloads. The client sends
// unencrypted messages; the server does not read their content.
//
// Keys and values. A record is the key c<n> (n is the command that changed it); a budget file is
// f<n>, and the change synced into it f<n>m. The history w (a messages check) has one id per
// write, <letter>.<key>.<seq>.<value>:
//
//	create  p  a transaction (or a budgeted amount), value v<seq>; a file's first upload
//	edit    e  its amount set to v<seq>; a file's next upload
//	delete  x  the transaction's tombstone (value x)
//
// Outcomes ($HYDO_ACKED, $HYDO_OUTCOMES "<id> ack|failed|unknown"): a 2xx acknowledges; a 4xx
// fails; every other answer, a timeout and no answer are unknown. A key whose write ended unknown
// takes no further writes.
package main

import (
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"os"
	"path/filepath"
	"sort"
	"strconv"
	"strings"
	"syscall"
	"time"
)

const (
	base        = "http://10.89.0.11:5006"
	stateDir    = "/tmp/acc"
	keyDir      = "/data/acc"
	password    = "hydo-actual-password"
	opKinds     = "pex"
	eventPrefix = "ac"
	zeroTS      = "1970-01-01T00:00:00.000Z-0000-0000000000000000"
)

// ---- protobuf, by hand (packages/crdt/src/proto/sync.proto) ----

func pbVarint(b []byte, v uint64) []byte {
	for v >= 0x80 {
		b = append(b, byte(v)|0x80)
		v >>= 7
	}
	return append(b, byte(v))
}

func pbBytes(b []byte, field int, v []byte) []byte {
	b = pbVarint(b, uint64(field<<3|2))
	b = pbVarint(b, uint64(len(v)))
	return append(b, v...)
}

func pbString(b []byte, field int, v string) []byte {
	if v == "" {
		return b
	}
	return pbBytes(b, field, []byte(v))
}

// pbFields splits a message into its fields: field number -> values (bytes or varints).
func pbFields(b []byte) (map[int][][]byte, map[int][]uint64, error) {
	bs := map[int][][]byte{}
	vs := map[int][]uint64{}
	for len(b) > 0 {
		key, n := uvarint(b)
		if n <= 0 {
			return nil, nil, fmt.Errorf("bad key")
		}
		b = b[n:]
		f, wt := int(key>>3), key&7
		switch wt {
		case 0:
			v, n := uvarint(b)
			if n <= 0 {
				return nil, nil, fmt.Errorf("bad varint")
			}
			vs[f] = append(vs[f], v)
			b = b[n:]
		case 2:
			l, n := uvarint(b)
			if n <= 0 || int(l) > len(b)-n {
				return nil, nil, fmt.Errorf("bad length")
			}
			bs[f] = append(bs[f], b[n:n+int(l)])
			b = b[n+int(l):]
		default:
			return nil, nil, fmt.Errorf("wire type %d", wt)
		}
	}
	return bs, vs, nil
}

func uvarint(b []byte) (uint64, int) {
	var x uint64
	var s uint
	for i, c := range b {
		if i == 10 {
			return 0, -1
		}
		if c < 0x80 {
			return x | uint64(c)<<s, i + 1
		}
		x |= uint64(c&0x7f) << s
		s += 7
	}
	return 0, 0
}

type msg struct {
	ts, dataset, row, column, value string
}

func encodeMsg(m msg) []byte {
	var c []byte
	c = pbString(c, 1, m.dataset)
	c = pbString(c, 2, m.row)
	c = pbString(c, 3, m.column)
	c = pbString(c, 4, m.value)
	var e []byte
	e = pbString(e, 1, m.ts)
	e = pbBytes(e, 3, c)
	return e
}

func syncRequest(msgs []msg, fileID, groupID, since string) []byte {
	var b []byte
	for _, m := range msgs {
		b = pbBytes(b, 1, encodeMsg(m))
	}
	b = pbString(b, 2, fileID)
	b = pbString(b, 3, groupID)
	b = pbString(b, 6, since)
	return b
}

type syncAnswer struct {
	msgs   []msg
	merkle string
}

func decodeSync(b []byte) (syncAnswer, error) {
	bs, _, err := pbFields(b)
	if err != nil {
		return syncAnswer{}, err
	}
	var out syncAnswer
	if m := bs[2]; len(m) > 0 {
		out.merkle = string(m[0])
	}
	for _, e := range bs[1] {
		ef, _, err := pbFields(e)
		if err != nil {
			return syncAnswer{}, err
		}
		var m msg
		if v := ef[1]; len(v) > 0 {
			m.ts = string(v[0])
		}
		if v := ef[3]; len(v) > 0 {
			cf, _, err := pbFields(v[0])
			if err == nil {
				get := func(i int) string {
					if x := cf[i]; len(x) > 0 {
						return string(x[0])
					}
					return ""
				}
				m.dataset, m.row, m.column, m.value = get(1), get(2), get(3), get(4)
			}
		}
		out.msgs = append(out.msgs, m)
	}
	return out, nil
}

// ---- the hybrid logical clock (packages/crdt/src/crdt/timestamp.ts), shared by the commands ----

// nextTimestamps gives n timestamps of this command's node, later than every timestamp that any
// command of the run took: the clock's state is a synced file under a lock, as Actual's client
// keeps it in its budget.
func nextTimestamps(n int) []string {
	os.MkdirAll(keyDir, 0o755)
	lf, err := os.OpenFile(filepath.Join(keyDir, "clock.lock"), os.O_CREATE|os.O_RDWR, 0o644)
	if err == nil {
		syscall.Flock(int(lf.Fd()), syscall.LOCK_EX)
		defer lf.Close()
	}
	path := filepath.Join(keyDir, "clock")
	var lastMs int64
	var lastC int
	if f := strings.Fields(readFirst(path)); len(f) == 2 {
		lastMs, _ = strconv.ParseInt(f[0], 10, 64)
		lastC = atoiDef(f[1], 0)
	}
	node := fmt.Sprintf("%016x", uint64(seed())*100000+uint64(cmdID()))
	node = node[len(node)-16:]
	var out []string
	for i := 0; i < n; i++ {
		phys := time.Now().UnixMilli()
		ms, c := lastMs, lastC+1
		if phys > lastMs {
			ms, c = phys, 0
		}
		lastMs, lastC = ms, c
		out = append(out, fmt.Sprintf("%s-%04X-%s", time.UnixMilli(ms).UTC().Format("2006-01-02T15:04:05.000Z"), c, node))
	}
	writeSynced(path, fmt.Sprintf("%d %d\n", lastMs, lastC))
	return out
}

// ---- the session and the API ----

func tokenFile() string { return filepath.Join(stateDir, "token") }

func signIn() error {
	a := do("POST", "/account/login", map[string]string{"Content-Type": "application/json"}, jsonBody(map[string]string{"loginMethod": "password", "password": password}), 30*time.Second)
	if a.err != nil || a.status != 200 {
		return fmt.Errorf("login: %v %s", a.err, a.text())
	}
	d, _ := a.obj()["data"].(map[string]any)
	t := str(d, "token")
	if t == "" {
		return fmt.Errorf("login: no token: %s", a.text())
	}
	os.MkdirAll(stateDir, 0o755)
	return os.WriteFile(tokenFile(), []byte(t+"\n"), 0o644)
}

// call sends one request with the session's token; a 401 signs in again and sends it once more,
// because a 401 had no effect.
func call(method, path string, hdr map[string]string, body []byte, timeout time.Duration) answer {
	for try := 0; try < 2; try++ {
		if readFirst(tokenFile()) == "" {
			if err := signIn(); err != nil {
				return answer{err: err}
			}
		}
		h := map[string]string{"X-Actual-Token": readFirst(tokenFile())}
		for k, v := range hdr {
			h[k] = v
		}
		a := do(method, path, h, body, timeout)
		if a.status != 401 {
			return a
		}
		os.Remove(tokenFile())
	}
	return answer{status: 401, err: fmt.Errorf("401 after a new sign-in")}
}

func syncCall(msgs []msg, fileID, groupID, since string, timeout time.Duration) (answer, syncAnswer, error) {
	a := call("POST", "/sync/sync", map[string]string{"Content-Type": "application/actual-sync"}, syncRequest(msgs, fileID, groupID, since), timeout)
	if a.err != nil || a.status != 200 {
		return a, syncAnswer{}, nil
	}
	s, err := decodeSync(a.body)
	return a, s, err
}

// fileContent is the body of a budget file's upload: its key and version, then filler, as a
// budget's zip is a few dozen KiB.
func fileContent(key, ver string) []byte {
	head := fmt.Sprintf("hydo-budget %s %d %s\n", key, seed(), ver)
	b := []byte(head)
	h := sha256.Sum256(b)
	for len(b) < 48*1024 {
		h = sha256.Sum256(h[:])
		b = append(b, hex.EncodeToString(h[:])...)
	}
	return b
}

func upload(fileID, groupID, key, ver string) answer {
	h := map[string]string{
		"Content-Type":     "application/encrypted-file",
		"X-Actual-Name":    "hydo-" + key,
		"X-Actual-File-Id": fileID,
		"X-Actual-Format":  "2",
	}
	if groupID != "" {
		h["X-Actual-Group-Id"] = groupID
	}
	return call("POST", "/sync/upload-user-file", h, fileContent(key, ver), 60*time.Second)
}

func fileIDFor(key string) string { return fmt.Sprintf("hydo-%d-%s", seed(), key) }

// ---- the commands ----

func ready() int {
	a := do("GET", "/health", nil, nil, 5*time.Second)
	if a.err == nil && a.status == 200 {
		return 0
	}
	return 1
}

func initAll() int {
	os.MkdirAll(keyDir, 0o755)
	appendSynced(filepath.Join(keyDir, "seed"), os.Getenv("HYDO_SEED"))
	nb := do("GET", "/account/needs-bootstrap", nil, nil, 30*time.Second)
	d, _ := nb.obj()["data"].(map[string]any)
	if b, _ := d["bootstrapped"].(bool); !b {
		a := do("POST", "/account/bootstrap", map[string]string{"Content-Type": "application/json"}, jsonBody(map[string]string{"password": password}), 60*time.Second)
		if a.err != nil || a.status != 200 {
			fmt.Println("acc: init: bootstrap:", a.err, a.text())
			return 1
		}
	}
	if err := signIn(); err != nil {
		fmt.Println("acc: init:", err)
		return 1
	}
	fid := fileIDFor("hydo")
	a := upload(fid, "", "hydo", "v1")
	gid := str(a.obj(), "groupId")
	if a.err != nil || a.status != 200 || gid == "" {
		fmt.Println("acc: init: upload:", a.err, a.text())
		return 1
	}
	writeSynced(filepath.Join(keyDir, "budget"), fid+" "+gid+"\n")
	ts := nextTimestamps(1)
	m := msg{ts[0], "accounts", "hydo-account", "name", "S:Checking"}
	s, _, err := syncCall([]msg{m}, fid, gid, ts[0], 60*time.Second)
	if err != nil || s.status != 200 {
		fmt.Println("acc: init: first sync:", err, s.err, s.text())
		return 1
	}
	fmt.Println("acc: init: budget", fid, "group", gid)
	return 0
}

func budget() (string, string) {
	f := strings.Fields(readFirst(filepath.Join(keyDir, "budget")))
	if len(f) != 2 {
		return "", ""
	}
	return f[0], f[1]
}

// change sends one write's messages in one sync; the outcome is the sync's answer.
func change(fid, gid string, msgs []msg) (string, string) {
	a, _, err := syncCall(msgs, fid, gid, msgs[0].ts, 30*time.Second)
	oc, why := outcome(a)
	if oc == "ack" && err != nil {
		oc, why = "unknown", "the answer does not decode: "+err.Error()
	}
	return oc, why
}

func pause(r interface{ IntN(int) int }) {
	time.Sleep(time.Duration(200+r.IntN(800)) * time.Millisecond)
}

// opChange: one record of the shared budget. Two commands of three change a transaction (its
// amount holds the version), one a category's budgeted amount for a month.
func opChange() int {
	r := rng()
	fid, gid := budget()
	if fid == "" {
		fmt.Println("acc: op change: no budget (init did not finish)")
		return 0
	}
	key := "c" + strconv.Itoa(cmdID())
	row := fmt.Sprintf("hydo-%d-%s", seed(), key)
	isTx := r.IntN(3) != 0
	set := func(seq int) []msg {
		ts := nextTimestamps(4)
		if !isTx {
			return []msg{{ts[0], "zero_budgets", row, "amount", "N:" + strconv.Itoa(seq)}}
		}
		if seq == 1 {
			return []msg{
				{ts[0], "transactions", row, "acct", "S:hydo-account"},
				{ts[1], "transactions", row, "date", "N:20261217"},
				{ts[2], "transactions", row, "notes", "S:" + key},
				{ts[3], "transactions", row, "amount", "N:1"},
			}
		}
		return []msg{{ts[0], "transactions", row, "amount", "N:" + strconv.Itoa(seq)}}
	}
	seq := 1
	o := op{"p", key, seq, "v1"}
	begin(o)
	oc, why := change(fid, gid, set(seq))
	finish(o, oc, row, why)
	if oc != "ack" {
		return 0
	}
	for i, n := 0, 1+r.IntN(2); i < n; i++ {
		pause(r)
		seq++
		o := op{"e", key, seq, "v" + strconv.Itoa(seq)}
		begin(o)
		oc, why := change(fid, gid, set(seq))
		finish(o, oc, row, why)
		if oc != "ack" {
			return 0
		}
	}
	if isTx && r.IntN(4) == 0 {
		pause(r)
		seq++
		o := op{"x", key, seq, "x"}
		begin(o)
		ts := nextTimestamps(1)
		oc, why := change(fid, gid, []msg{{ts[0], "transactions", row, "tombstone", "N:1"}})
		finish(o, oc, row, why)
	}
	return 0
}

// opFile: a budget file of its own, as a new device or a reset uploads one. The upload, a change
// synced into its group (the server makes the group's message store then), and a second upload.
func opFile() int {
	r := rng()
	key := "f" + strconv.Itoa(cmdID())
	fid := fileIDFor(key)
	o := op{"p", key, 1, "v1"}
	begin(o)
	a := upload(fid, "", key, "v1")
	oc, why := outcome(a)
	gid := str(a.obj(), "groupId")
	if oc == "ack" && gid == "" {
		oc, why = "unknown", "no groupId: "+a.text()
	}
	if oc == "ack" {
		appendSynced(filepath.Join(keyDir, "files"), key+" "+fid+" "+gid)
	}
	finish(o, oc, fid, why)
	if oc != "ack" {
		return 0
	}
	event("ac.upload_acked")
	pause(r)
	mk := key + "m"
	o = op{"p", mk, 1, "v1"}
	begin(o)
	ts := nextTimestamps(1)
	// the server makes the group's message store at this first sync (sync-simple.js, getGroupDb)
	event("ac.first_sync_sent")
	oc, why = change(fid, gid, []msg{{ts[0], "accounts", "hydo-" + mk, "name", "S:v1"}})
	finish(o, oc, fid, why)
	if oc != "ack" {
		return 0
	}
	pause(r)
	o = op{"e", key, 2, "v2"}
	begin(o)
	a = upload(fid, gid, key, "v2")
	oc, why = outcome(a)
	finish(o, oc, fid, why)
	if oc == "ack" {
		event("ac.upload_acked")
	}
	return 0
}

// ---- the read-back ----

func waitServing(until time.Time) bool {
	for {
		a := call("GET", "/sync/list-user-files", nil, nil, 10*time.Second)
		if a.err == nil && a.status == 200 {
			return true
		}
		if time.Now().After(until) {
			return false
		}
		time.Sleep(3 * time.Second)
	}
}

// allMessages reads every message of a budget: a sync that sends nothing, since the beginning.
func allMessages(fid, gid string) (syncAnswer, error) {
	a, s, err := syncCall(nil, fid, gid, zeroTS, 120*time.Second)
	if err != nil {
		return s, err
	}
	if a.err != nil || a.status != 200 {
		return s, fmt.Errorf("sync since 0: %v %s", a.err, a.text())
	}
	return s, nil
}

// lww gives each (dataset, row, column) its value of the latest timestamp, as every client
// applies the messages.
func lww(ms []msg) map[string]string {
	type tv struct{ ts, v string }
	best := map[string]tv{}
	for _, m := range ms {
		k := m.dataset + "|" + m.row + "|" + m.column
		if b, ok := best[k]; !ok || m.ts > b.ts {
			best[k] = tv{m.ts, m.value}
		}
	}
	out := map[string]string{}
	for k, v := range best {
		out[k] = v.v
	}
	return out
}

type fileRec struct{ key, fid, gid string }

func knownFiles() []fileRec {
	var out []fileRec
	for _, l := range readLines(filepath.Join(keyDir, "files")) {
		f := strings.Fields(l)
		if len(f) == 3 {
			out = append(out, fileRec{f[0], f[1], f[2]})
		}
	}
	return out
}

// download gives the version that a budget file's content holds, "x" when there is none.
func download(fid string) (string, error) {
	a := call("GET", "/sync/download-user-file", map[string]string{"X-Actual-File-Id": fid}, nil, 60*time.Second)
	if a.err != nil {
		return "", a.err
	}
	if a.status != 200 {
		if a.status == 400 || a.status == 404 {
			return "x", nil
		}
		return "", fmt.Errorf("download: %s", a.text())
	}
	line := strings.SplitN(string(a.body), "\n", 2)[0]
	f := strings.Fields(line)
	if len(f) != 4 || f[0] != "hydo-budget" {
		return "corrupt", nil
	}
	return f[3], nil
}

func readBack() int {
	by, oc := opsByKey()
	if !waitServing(time.Now().Add(300 * time.Second)) {
		fmt.Println("no read-back: the sync server did not answer within 300 s of the heal")
		return 0
	}
	got := map[string]string{}
	fid, gid := budget()
	if fid != "" {
		s, err := allMessages(fid, gid)
		if err != nil {
			fmt.Println("no read-back:", err)
			return 0
		}
		vals := lww(s.msgs)
		for k := range by {
			if !strings.HasPrefix(k, "c") {
				continue
			}
			row := fmt.Sprintf("hydo-%d-%s", seed(), k)
			v := "x"
			if a, ok := vals["transactions|"+row+"|amount"]; ok {
				v = "v" + strings.TrimPrefix(a, "N:")
				if vals["transactions|"+row+"|tombstone"] == "N:1" {
					v = "x"
				}
			} else if a, ok := vals["zero_budgets|"+row+"|amount"]; ok {
				v = "v" + strings.TrimPrefix(a, "N:")
			}
			got[k] = v
		}
	}
	files := map[string]fileRec{}
	for _, f := range knownFiles() {
		files[f.key] = f
	}
	for k := range by {
		if strings.HasPrefix(k, "f") && !strings.HasSuffix(k, "m") {
			v, err := download(fileIDFor(k))
			if err != nil {
				fmt.Println("no read-back:", err)
				return 0
			}
			got[k] = v
		}
	}
	for k := range by {
		if !strings.HasPrefix(k, "f") || !strings.HasSuffix(k, "m") {
			continue
		}
		f, ok := files[strings.TrimSuffix(k, "m")]
		if !ok {
			got[k] = "x"
			continue
		}
		s, err := allMessages(f.fid, f.gid)
		if err != nil {
			fmt.Printf("acc: readback: %s: %v\n", k, err)
			got[k] = "unreadable"
			continue
		}
		got[k] = "x"
		if v := lww(s.msgs)["accounts|hydo-"+k+"|name"]; v != "" {
			got[k] = strings.TrimPrefix(v, "S:")
		}
	}
	var keys []string
	for k := range by {
		keys = append(keys, k)
	}
	sort.Strings(keys)
	var ids, items []string
	odd := 0
	for _, k := range keys {
		i, it, bad := judgeKey(k, by[k], oc, got[k], 1)
		ids, items = append(ids, i...), append(items, it...)
		if bad != "" {
			if odd++; odd <= 12 {
				fmt.Println(bad)
			}
		}
	}
	emitReadback(ids, items)
	fmt.Printf("read back %d writes of %d keys\n", len(items), len(keys))
	return 0
}

// ---- the checks ----

// murmur3 is murmurhash.v3 of the npm package murmurhash (seed 0) on an ASCII string: the hash
// of a timestamp in Actual's Merkle trie.
func murmur3(s string) uint32 {
	const c1, c2 = 0xcc9e2d51, 0x1b873593
	b := []byte(s)
	var h uint32
	n := len(b) / 4
	for i := 0; i < n; i++ {
		k := uint32(b[i*4]) | uint32(b[i*4+1])<<8 | uint32(b[i*4+2])<<16 | uint32(b[i*4+3])<<24
		k *= c1
		k = k<<15 | k>>17
		k *= c2
		h ^= k
		h = h<<13 | h>>19
		h = h*5 + 0xe6546b64
	}
	var k uint32
	t := b[n*4:]
	switch len(t) {
	case 3:
		k ^= uint32(t[2]) << 16
		fallthrough
	case 2:
		k ^= uint32(t[1]) << 8
		fallthrough
	case 1:
		k ^= uint32(t[0])
		k *= c1
		k = k<<15 | k>>17
		k *= c2
		h ^= k
	}
	h ^= uint32(len(b))
	h ^= h >> 16
	h *= 0x85ebca6b
	h ^= h >> 13
	h *= 0xc2b2ae35
	h ^= h >> 16
	return h
}

// checkMerkle: the root of the trie that the server sends is the XOR of its messages' timestamp
// hashes. A trie that disagrees with the messages makes every client sync again and again, and
// a message that the trie counts but the store lacks never reaches a client.
func checkMerkle() int {
	if !waitServing(time.Now().Add(300 * time.Second)) {
		fmt.Println("acc: check merkle: the sync server did not answer within 300 s of the heal")
		return 1
	}
	type b struct{ name, fid, gid string }
	var all []b
	if fid, gid := budget(); fid != "" {
		all = append(all, b{"hydo", fid, gid})
	}
	for _, f := range knownFiles() {
		all = append(all, b{f.key, f.fid, f.gid})
	}
	bad := 0
	for _, x := range all {
		s, err := allMessages(x.fid, x.gid)
		if err != nil {
			bad++
			fmt.Printf("acc: check merkle: %s: %v\n", x.name, err)
			continue
		}
		var want uint32
		seen := map[string]bool{}
		for _, m := range s.msgs {
			if seen[m.ts] {
				bad++
				fmt.Printf("acc: check merkle: %s: timestamp %s twice\n", x.name, m.ts)
			}
			seen[m.ts] = true
			want ^= murmur3(m.ts)
		}
		var tr struct {
			Hash *float64 `json:"hash"`
		}
		if err := json.Unmarshal([]byte(s.merkle), &tr); err != nil {
			bad++
			fmt.Printf("acc: check merkle: %s: the trie does not parse: %.200s\n", x.name, s.merkle)
			continue
		}
		var got uint32
		if tr.Hash != nil {
			got = uint32(int64(*tr.Hash))
		}
		if got != want {
			bad++
			fmt.Printf("acc: check merkle: %s: the trie's hash is %d, its %d messages give %d\n", x.name, got, len(s.msgs), want)
		}
	}
	if bad > 0 {
		return 1
	}
	fmt.Printf("acc: check merkle: %d budgets agree with their tries\n", len(all))
	return 0
}

func checkServes() int {
	fid, gid := budget()
	if fid == "" {
		fmt.Println("acc: check serves: no budget")
		return 1
	}
	// a new device whose clock is the server's: not the run's shared clock, which a backward
	// step leaves ahead of the server's, so that the server refuses its changes as clock drift
	// (sync-simple.js, MAX_FUTURE_DRIFT_MS)
	ts := fmt.Sprintf("%s-0000-%016x", time.Now().UTC().Format("2006-01-02T15:04:05.000Z"), 0xfeed0000+uint64(time.Now().UnixNano()%65536))
	row := fmt.Sprintf("hydo-serves-%d", time.Now().UnixNano()%1000000)
	a, _, err := syncCall([]msg{{ts, "payees", row, "name", "S:serves"}}, fid, gid, ts, 20*time.Second)
	if err != nil || a.err != nil || a.status != 200 {
		fmt.Println("acc: check serves: sync:", err, a.err, a.text())
		return 1
	}
	return 0
}

func main() {
	if len(os.Args) < 2 {
		fmt.Fprintln(os.Stderr, "usage: acc ready|init|op change|op file|readback|check merkle|check serves")
		os.Exit(2)
	}
	arg := func(i int) string {
		if len(os.Args) > i {
			return os.Args[i]
		}
		return ""
	}
	rc := 2
	switch os.Args[1] {
	case "ready":
		rc = ready()
	case "init":
		rc = initAll()
	case "op":
		switch arg(2) {
		case "change":
			rc = opChange()
		case "file":
			rc = opFile()
		}
	case "readback":
		rc = readBack()
	case "check":
		switch arg(2) {
		case "merkle":
			rc = checkMerkle()
		case "serves":
			rc = checkServes()
		}
	}
	os.Exit(rc)
}
