// cwc is the test client of the Chatwoot example: the workload's conversations through the
// client API of an API inbox (as a website's chat widget talks to Chatwoot) and the agent API,
// the read-back and the checks.
//
//	cwc ready               Chatwoot answers GET /api
//	cwc init                the account hydo, its administrator, an API inbox, kept in /data/cwc
//	                        (one `rails runner` in the rails container)
//	cwc op conversation     one contact's conversation: messages from the contact, an agent's
//	                        reply, maybe the agent's resolve and a new message from the contact
//	cwc readback            the final: of the messages check: each write's effect, read back
//	cwc check reopen        a conversation that the agent resolved and whose contact then wrote a
//	                        message that Chatwoot holds is open again
//	cwc check serves        Chatwoot takes a new message from a contact and shows it
//	cwc sql <query>         one psql query in the database (for a look by hand)
//
// Rails listens on 10.89.0.12:3000, PostgreSQL on 10.89.0.14:5432.
//
// Keys and values. A conversation is the register k<n> (n is the command that made it); its
// value is its status, open or resolved. A message is the register k<n>m<i>; its content starts
// with "hydo-<key>-<seed> " and its value is v1 while it is stored. The history w (a messages
// check) has one id per write, <letter>.<key>.<seq>.<value>:
//
//	contact message  p  POST /public/api/v1/inboxes/<inbox>/contacts/<contact>/conversations/<id>/messages
//	agent reply      o  POST /api/v1/accounts/<account>/conversations/<id>/messages (outgoing)
//	status           s  the conversation's create (open), the agent's toggle_status (resolved),
//	                    and a contact's message after a resolve (open: Chatwoot reopens a resolved
//	                    conversation when its contact writes)
//
// Outcomes ($HYDO_ACKED, $HYDO_OUTCOMES "<id> ack|failed|unknown"): a 2xx acknowledges; a 4xx
// fails; every other answer, a timeout and no answer are unknown. A command ends at its first
// write whose outcome is not certain, so a conversation's writes never race an unknown one.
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
	"time"
)

const (
	base   = "http://10.89.0.12:3000"
	keyDir = "/data/cwc"
	dbName = "chatwoot_production"
)

var words = strings.Fields("morning coffee train rain garden library concert harbour market " +
	"bicycle mountain river lantern meadow kitchen window letter village orchard bridge")

func marker(key string) string { return fmt.Sprintf("hydo-%s-%d ", key, seed()) }

func content(key string) string {
	r := rand.New(rand.NewPCG(seed(), uint64(len(key))*7919+uint64(cmdID())))
	var b strings.Builder
	b.WriteString(marker(key))
	for i := 0; i < 4+r.IntN(8); i++ {
		b.WriteString(words[r.IntN(len(words))] + " ")
	}
	return strings.TrimSpace(b.String())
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

func do(method, path string, body any, agent bool, timeout time.Duration) answer {
	var b []byte
	if body != nil {
		b, _ = json.Marshal(body)
	}
	req, err := http.NewRequest(method, base+path, bytes.NewReader(b))
	if err != nil {
		return answer{err: err}
	}
	req.Header.Set("Content-Type", "application/json")
	if agent {
		req.Header.Set("api_access_token", conf("token"))
	}
	resp, err := (&http.Client{Timeout: timeout}).Do(req)
	if err != nil {
		return answer{err: err}
	}
	defer resp.Body.Close()
	rb, err := io.ReadAll(resp.Body)
	if err != nil {
		return answer{status: resp.StatusCode, err: err}
	}
	return answer{status: resp.StatusCode, body: rb}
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

func num(m map[string]any, k string) string {
	switch v := m[k].(type) {
	case float64:
		return strconv.FormatInt(int64(v), 10)
	case string:
		return v
	}
	return ""
}

// conf reads a value that init kept: account, token, inbox (the API inbox's identifier).
func conf(name string) string {
	for _, l := range readLines(filepath.Join(keyDir, "conf")) {
		if k, v, ok := strings.Cut(l, " "); ok && k == name {
			return v
		}
	}
	return ""
}

// ---- psql ----

func sql(q string) ([][]string, error) {
	var out []byte
	var err error
	for try := 0; try < 30; try++ {
		cmd := exec.Command("hydo-oci", "postgres", "psql", "-h", "127.0.0.1", "-U", "postgres", "-d", dbName,
			"-At", "-F", "\t", "-v", "ON_ERROR_STOP=1", "-c", q)
		cmd.Env = append(os.Environ(), "PGPASSWORD=hydo-pg-pass")
		out, err = cmd.CombinedOutput()
		if err == nil {
			break
		}
		time.Sleep(5 * time.Second)
	}
	if err != nil {
		return nil, fmt.Errorf("psql: %v: %s", err, strings.TrimSpace(string(out)))
	}
	var rows [][]string
	for _, l := range strings.Split(strings.TrimRight(string(out), "\n"), "\n") {
		if l != "" {
			rows = append(rows, strings.Split(l, "\t"))
		}
	}
	return rows, nil
}

// ---- init ----

func ready() int {
	a := do("GET", "/api", nil, false, 5*time.Second)
	if a.err == nil && a.status == 200 {
		return 0
	}
	return 1
}

const initRuby = `a = Account.find_or_create_by!(name: "hydo")
u = User.find_by(email: "hydo@example.test")
unless u
  u = User.new(name: "hydo", email: "hydo@example.test", password: "Hydo-pass-1!", password_confirmation: "Hydo-pass-1!")
  u.skip_confirmation!
  u.save!
end
AccountUser.find_or_create_by!(account: a, user: u) { |x| x.role = :administrator }
i = Inbox.find_by(account: a, name: "hydo") || Inbox.create!(account: a, name: "hydo", channel: Channel::Api.create!(account: a))
puts "HYDO-INIT #{a.id} #{u.access_token.token} #{i.channel.identifier}"`

func initAll() int {
	os.MkdirAll(keyDir, 0o755)
	if conf("token") != "" {
		fmt.Println("cwc: init: done before")
		return 0
	}
	appendSynced(filepath.Join(keyDir, "seed"), os.Getenv("HYDO_SEED"))
	cmd := exec.Command("hydo-oci", "rails", "bundle", "exec", "rails", "runner", initRuby)
	out, err := cmd.CombinedOutput()
	var f []string
	for _, l := range strings.Split(string(out), "\n") {
		if strings.HasPrefix(l, "HYDO-INIT ") {
			f = strings.Fields(l)
		}
	}
	if len(f) != 4 {
		t := string(out)
		if len(t) > 3000 {
			t = t[len(t)-3000:]
		}
		fmt.Printf("cwc: init: rails runner: %v\n%s\n", err, t)
		return 1
	}
	appendSynced(filepath.Join(keyDir, "conf"), "account "+f[1])
	appendSynced(filepath.Join(keyDir, "conf"), "token "+f[2])
	appendSynced(filepath.Join(keyDir, "conf"), "inbox "+f[3])
	fmt.Println("cwc: init: account", f[1], "inbox", f[3])
	return 0
}

// ---- the workload ----

func pause(r *rand.Rand) { time.Sleep(time.Duration(200+r.IntN(800)) * time.Millisecond) }

// write sends one write and records its outcome under each of the ops (a contact's message after a
// resolve is also the status write open).
func write(a func() answer, ops ...op) string {
	for _, o := range ops {
		begin(o)
	}
	ans := a()
	oc, why := outcome(ans)
	sys := num(ans.obj(), "id")
	for _, o := range ops {
		finish(o, oc, sys, why)
	}
	return oc
}

func opConversation() int {
	r := rng()
	key := "k" + strconv.Itoa(cmdID())
	inbox := conf("inbox")
	acct := conf("account")
	c := do("POST", "/public/api/v1/inboxes/"+inbox+"/contacts", map[string]any{"name": "hydo-" + key}, false, 30*time.Second)
	src, _ := c.obj()["source_id"].(string)
	if src == "" {
		fmt.Fprintln(os.Stderr, "cwc: contact:", c.err, c.text())
		return 0
	}
	pub := "/public/api/v1/inboxes/" + inbox + "/contacts/" + src + "/conversations"
	seq := 1
	so := op{"s", key, seq, "open"}
	begin(so)
	cv := do("POST", pub, map[string]any{}, false, 30*time.Second)
	oc, why := outcome(cv)
	disp := num(cv.obj(), "id")
	if oc == "ack" && disp == "" {
		oc, why = "unknown", "no id: "+cv.text()
	}
	finish(so, oc, disp, why)
	if oc != "ack" {
		return 0
	}
	appendSynced(filepath.Join(keyDir, "convs"), key+" "+disp)
	msgs := 0
	contactMsg := func(extra ...op) string {
		msgs++
		mk := fmt.Sprintf("%sm%d", key, msgs)
		return write(func() answer {
			return do("POST", pub+"/"+disp+"/messages", map[string]any{"content": content(mk)}, false, 30*time.Second)
		}, append([]op{{"p", mk, 1, "v1"}}, extra...)...)
	}
	for i := 0; i < 1+r.IntN(2); i++ {
		pause(r)
		if contactMsg() != "ack" {
			return 0
		}
	}
	pause(r)
	msgs++
	mk := fmt.Sprintf("%sm%d", key, msgs)
	if write(func() answer {
		return do("POST", "/api/v1/accounts/"+acct+"/conversations/"+disp+"/messages",
			map[string]any{"content": content(mk), "message_type": "outgoing", "private": false}, true, 30*time.Second)
	}, op{"o", mk, 1, "v1"}) != "ack" {
		return 0
	}
	if r.IntN(3) == 0 {
		return 0
	}
	pause(r)
	seq++
	if write(func() answer {
		return do("POST", "/api/v1/accounts/"+acct+"/conversations/"+disp+"/toggle_status",
			map[string]any{"status": "resolved"}, true, 30*time.Second)
	}, op{"s", key, seq, "resolved"}) != "ack" {
		return 0
	}
	appendSynced(filepath.Join(keyDir, "resolved"), key)
	if r.IntN(4) == 0 {
		return 0
	}
	pause(r)
	seq++
	// the event of an aimed kill (hydo explore --reactive-at cw.reopen_sent): the message's
	// commit and the reopen after it run while the request is in flight
	event("cw.reopen_sent")
	contactMsg(op{"s", key, seq, "open"})
	return 0
}

// ---- the read-back ----

func convs() map[string]string {
	out := map[string]string{}
	for _, l := range readLines(filepath.Join(keyDir, "convs")) {
		if k, v, ok := strings.Cut(l, " "); ok {
			out[k] = v
		}
	}
	return out
}

var statusName = map[string]string{"0": "open", "1": "resolved", "2": "pending", "3": "snoozed"}

// stored reads this seed's messages (key -> copies) and the account's conversations
// (display id -> status).
func stored() (map[string]int, map[string]string, error) {
	acct := conf("account")
	rows, err := sql(fmt.Sprintf(`select split_part(content, ' ', 1) from messages where account_id = %s and content like 'hydo-%%-%d %%'`, acct, seed()))
	if err != nil {
		return nil, nil, err
	}
	msgs := map[string]int{}
	suffix := fmt.Sprintf("-%d", seed())
	for _, r := range rows {
		msgs[strings.TrimSuffix(strings.TrimPrefix(r[0], "hydo-"), suffix)]++
	}
	rows, err = sql(fmt.Sprintf(`select display_id, status from conversations where account_id = %s`, acct))
	if err != nil {
		return nil, nil, err
	}
	st := map[string]string{}
	for _, r := range rows {
		if len(r) == 2 {
			st[r[0]] = statusName[r[1]]
		}
	}
	return msgs, st, nil
}

func waitServing(until time.Time) bool {
	for {
		a := do("GET", "/api/v1/accounts/"+conf("account")+"/conversations/meta", nil, true, 10*time.Second)
		if a.err == nil && a.status == 200 {
			return true
		}
		if time.Now().After(until) {
			return false
		}
		time.Sleep(3 * time.Second)
	}
}

func readBack() int {
	by, oc := opsByKey()
	if !waitServing(time.Now().Add(300 * time.Second)) {
		fmt.Println("no read-back: Chatwoot did not answer within 300 s of the heal")
		return 0
	}
	msgs, st, err := stored()
	if err != nil {
		fmt.Println("no read-back:", err)
		return 0
	}
	cs := convs()
	var keys []string
	for k := range by {
		keys = append(keys, k)
	}
	sort.Strings(keys)
	var ids, items []string
	odd := 0
	for _, k := range keys {
		v, copies := "x", 0
		if strings.Contains(k, "m") {
			if n := msgs[k]; n > 0 {
				v, copies = "v1", n
				if n > 1 {
					v = fmt.Sprintf("dup%d", n)
				}
			}
		} else if d, ok := cs[k]; ok {
			if s, ok := st[d]; ok {
				v = s
			}
		} else {
			// a conversation whose create had no certain answer: its display id is not known
			v = "unknown-id"
		}
		if v == "unknown-id" {
			for _, o := range by[k] {
				ids, items = append(ids, o.id()), append(items, o.id()+";s=info")
			}
			continue
		}
		i, it, o := statusItems(k, by[k], oc, v, copies)
		ids, items = append(ids, i...), append(items, it...)
		if o != "" {
			if odd++; odd <= 12 {
				fmt.Println(o)
			}
		}
	}
	writeStatus(ids, items)
	fmt.Printf("read back %d writes of %d keys\n", len(items), len(keys))
	return 0
}

// ---- the checks ----

// checkReopen: Chatwoot reopens a resolved conversation when its contact writes
// (Message#reopen_conversation, after the message's commit). So a conversation whose acknowledged
// resolve was followed by a contact's message that Chatwoot holds must be open, whatever answer
// that message got.
func checkReopen() int {
	if !waitServing(time.Now().Add(300 * time.Second)) {
		fmt.Println("cwc: check reopen: Chatwoot did not answer within 300 s of the heal")
		return 1
	}
	by, oc := opsByKey()
	msgs, st, err := stored()
	if err != nil {
		fmt.Println("cwc: check reopen:", err)
		return 1
	}
	cs := convs()
	bad, judged := 0, 0
	for k, d := range cs {
		ops := by[k]
		resolvedAt := -1
		for i, o := range ops {
			if o.kind == "s" && o.val == "resolved" && oc[o.id()] == "ack" {
				resolvedAt = i
			}
		}
		if resolvedAt < 0 {
			continue
		}
		// the reopening message is the conversation's last message, a contact's (opConversation)
		var after []string
		if len(ops) > resolvedAt+1 && ops[len(ops)-1].val == "open" {
			last, lastKey := 0, ""
			for mk, mops := range by {
				if n := atoiDef(strings.TrimPrefix(mk, k+"m"), 0); strings.HasPrefix(mk, k+"m") && n > last && mops[0].kind == "p" {
					last, lastKey = n, mk
				}
			}
			if lastKey != "" {
				after = append(after, lastKey)
			}
		}
		for _, mk := range after {
			if msgs[mk] == 0 {
				continue
			}
			judged++
			if st[d] != "open" {
				bad++
				fmt.Printf("cwc: check reopen: conversation %s (%s) is %s, but its contact's message %s after the acknowledged resolve is stored\n", d, k, st[d], mk)
			}
		}
	}
	if bad > 0 {
		return 1
	}
	fmt.Printf("cwc: check reopen: %d conversations with a stored message after a resolve, all open\n", judged)
	return 0
}

func checkServes() int {
	inbox := conf("inbox")
	c := do("POST", "/public/api/v1/inboxes/"+inbox+"/contacts", map[string]any{"name": "hydo-serves"}, false, 20*time.Second)
	src, _ := c.obj()["source_id"].(string)
	if src == "" {
		fmt.Println("cwc: check serves: contact:", c.err, c.text())
		return 1
	}
	pub := "/public/api/v1/inboxes/" + inbox + "/contacts/" + src + "/conversations"
	cv := do("POST", pub, map[string]any{}, false, 20*time.Second)
	disp := num(cv.obj(), "id")
	if disp == "" {
		fmt.Println("cwc: check serves: conversation:", cv.err, cv.text())
		return 1
	}
	m := do("POST", pub+"/"+disp+"/messages", map[string]any{"content": "hydo-serves"}, false, 20*time.Second)
	if m.err != nil || m.status != 200 {
		fmt.Println("cwc: check serves: message:", m.err, m.text())
		return 1
	}
	l := do("GET", pub+"/"+disp+"/messages", nil, false, 20*time.Second)
	if l.err != nil || l.status != 200 || !strings.Contains(string(l.body), "hydo-serves") {
		fmt.Println("cwc: check serves: list:", l.err, l.text())
		return 1
	}
	return 0
}

func main() {
	if len(os.Args) < 2 {
		fmt.Fprintln(os.Stderr, "usage: cwc ready|init|op conversation|readback|check reopen|check serves|sql <query>")
		os.Exit(2)
	}
	var rc int
	switch strings.Join(os.Args[1:min(3, len(os.Args))], " ") {
	case "ready":
		rc = ready()
	case "init":
		rc = initAll()
	case "op conversation":
		rc = opConversation()
	case "readback":
		rc = readBack()
	case "check reopen":
		rc = checkReopen()
	case "check serves":
		rc = checkServes()
	default:
		if os.Args[1] == "sql" && len(os.Args) > 2 {
			rows, err := sql(strings.Join(os.Args[2:], " "))
			for _, r := range rows {
				fmt.Println(strings.Join(r, "\t"))
			}
			if err != nil {
				fmt.Println(err)
				rc = 1
			}
		} else {
			rc = 2
		}
	}
	os.Exit(rc)
}
