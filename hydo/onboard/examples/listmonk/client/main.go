// lmc is the test client of the Listmonk example: the workload's subscribers and campaigns, an
// SMTP server that takes Listmonk's e-mails, the read-back and the checks. It speaks Listmonk's
// JSON API with the session of the admin that the Compose file's LISTMONK_ADMIN_USER creates,
// as the admin's browser does.
//
//	lmc ready               Listmonk answers GET /health
//	lmc smtp                the SMTP server of the service smtp: it keeps one line for each
//	                        e-mail, "<recipient> <subject>", synced before it answers 250
//	lmc init                Listmonk's SMTP settings point at the service smtp; the list
//	                        hydo-sub for the subscribers' writes, and the list hydo-camp with
//	                        40 subscribers for the campaigns
//	lmc op subscriber       one subscriber of hydo-sub, and in some commands an edit of its name
//	                        or its delete
//	lmc op campaign         one campaign to hydo-camp, started and waited for until it ends
//	lmc readback            the final: of the messages check: each subscriber write's effect
//	lmc check campaigns     every campaign that Listmonk finished reached each of the 40
//	                        subscribers when the SMTP server had no fault, and counts no more
//	                        sent e-mails than the server took for it
//	lmc check serves        Listmonk takes a subscriber and shows it
//
// Keys and values. A subscriber is the register s<n> (n is the command that made it). Its
// e-mail is "hydo-<seed>-s<n>@example.com" and its name "hydo s<n> v<k>", where k is the seq of
// the write that set it; its value is v<k>. The history w (a messages check) has one id per
// write, <letter>.<key>.<seq>.<value>:
//
//	create  p  POST /api/subscribers (value v1)
//	edit    e  PUT /api/subscribers/<id> with a new name (value v<seq>)
//	delete  x  DELETE /api/subscribers/<id> (value x)
//
// Outcomes ($HYDO_ACKED, $HYDO_OUTCOMES "<id> ack|failed|unknown"): a 2xx answer acknowledges; a
// 4xx answer fails; a closed connection, a timeout and a 5xx answer are unknown.
package main

import (
	"bufio"
	"bytes"
	"encoding/json"
	"fmt"
	"io"
	"net"
	"net/http"
	"net/http/cookiejar"
	"net/url"
	"os"
	"os/exec"
	"path/filepath"
	"sort"
	"strconv"
	"strings"
	"sync"
	"time"
)

const (
	host      = "10.89.0.11:9000"
	smtpHost  = "10.89.0.13"
	keyDir    = "/data/lmc"
	mailFile  = "/data/lmc/mail"
	adminUser = "hydoadmin"
	adminPass = "Hydo-admin-pass-1"
	campSubs  = 40
)

func conf(name string) string {
	l := readLines(filepath.Join(keyDir, name))
	if len(l) == 0 {
		return ""
	}
	return l[len(l)-1]
}

func email(key string) string { return fmt.Sprintf("hydo-%d-%s@example.com", seed(), key) }

func subName(key string, v int) string { return fmt.Sprintf("hydo %s v%d", key, v) }

// ---- HTTP with the admin's session ----

type answer struct {
	code int
	body []byte
	err  error
}

func (a answer) obj() map[string]any {
	var m map[string]any
	json.Unmarshal(a.body, &m)
	return m
}

func (a answer) data() map[string]any {
	d, _ := a.obj()["data"].(map[string]any)
	return d
}

func (a answer) text() string {
	s := strings.TrimSpace(string(a.body))
	if len(s) > 300 {
		s = s[:300] + "..."
	}
	return s
}

func (a answer) outcome() (string, string) {
	switch {
	case a.err != nil:
		return "unknown", a.err.Error()
	case a.code >= 200 && a.code < 300:
		return "ack", ""
	case a.code >= 400 && a.code < 500:
		return "failed", fmt.Sprintf("%d %s", a.code, a.text())
	}
	return "unknown", fmt.Sprintf("%d %s", a.code, a.text())
}

var (
	jarOnce sync.Once
	client  *http.Client
)

func httpClient() *http.Client {
	jarOnce.Do(func() {
		jar, _ := cookiejar.New(nil)
		client = &http.Client{Jar: jar,
			CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse }}
		// the session of an earlier command
		if s := conf("session"); s != "" {
			u, _ := url.Parse("http://" + host + "/")
			jar.SetCookies(u, []*http.Cookie{{Name: "session", Value: s, Path: "/"}})
		}
	})
	return client
}

func login() error {
	c := httpClient()
	resp, err := c.PostForm("http://"+host+"/admin/login", url.Values{"username": {adminUser}, "password": {adminPass}, "next": {"/admin"}})
	if err != nil {
		return err
	}
	defer resp.Body.Close()
	io.Copy(io.Discard, resp.Body)
	if resp.StatusCode != 302 {
		return fmt.Errorf("POST /admin/login: %d", resp.StatusCode)
	}
	u, _ := url.Parse("http://" + host + "/")
	for _, ck := range c.Jar.Cookies(u) {
		if ck.Name == "session" {
			appendSynced(filepath.Join(keyDir, "session"), ck.Value)
			return nil
		}
	}
	return fmt.Errorf("POST /admin/login: no session cookie")
}

func do(method, path string, body any, timeout time.Duration) answer {
	a := do1(method, path, body, timeout)
	if a.err == nil && (a.code == 401 || a.code == 403) {
		// the session is gone (a restart keeps it in the database, a cut may not): sign in
		// again, and send the request once more, because a refused request had no effect
		if err := login(); err == nil {
			a = do1(method, path, body, timeout)
		}
	}
	return a
}

func do1(method, path string, body any, timeout time.Duration) answer {
	var rd io.Reader
	if body != nil {
		b, _ := json.Marshal(body)
		rd = bytes.NewReader(b)
	}
	req, err := http.NewRequest(method, "http://"+host+path, rd)
	if err != nil {
		return answer{err: err}
	}
	if body != nil {
		req.Header.Set("Content-Type", "application/json")
	}
	c := httpClient()
	cc := *c
	cc.Timeout = timeout
	resp, err := cc.Do(req)
	if err != nil {
		return answer{err: err}
	}
	defer resp.Body.Close()
	b, err := io.ReadAll(resp.Body)
	return answer{code: resp.StatusCode, body: b, err: err}
}

func ready() int {
	c := &http.Client{Timeout: 5 * time.Second}
	resp, err := c.Get("http://" + host + "/health")
	if err != nil {
		return 1
	}
	resp.Body.Close()
	if resp.StatusCode == 200 {
		return 0
	}
	return 1
}

func waitServing(until time.Time) bool {
	for ready() != 0 {
		if time.Now().After(until) {
			return false
		}
		time.Sleep(3 * time.Second)
	}
	return true
}

// ---- the SMTP server ----

func smtpServe() int {
	os.MkdirAll(keyDir, 0o755)
	ln, err := net.Listen("tcp", "0.0.0.0:25")
	if err != nil {
		fmt.Println("lmc: smtp:", err)
		return 1
	}
	var mu sync.Mutex
	for {
		conn, err := ln.Accept()
		if err != nil {
			continue
		}
		go func(c net.Conn) {
			defer c.Close()
			r := bufio.NewReader(c)
			w := func(s string) { c.Write([]byte(s + "\r\n")) }
			w("220 hydo ESMTP")
			var rcpts []string
			for {
				c.SetReadDeadline(time.Now().Add(10 * time.Minute))
				line, err := r.ReadString('\n')
				if err != nil {
					return
				}
				cmd := strings.ToUpper(strings.TrimSpace(line))
				switch {
				case strings.HasPrefix(cmd, "EHLO"):
					w("250-hydo")
					w("250 8BITMIME")
				case strings.HasPrefix(cmd, "HELO"):
					w("250 hydo")
				case strings.HasPrefix(cmd, "MAIL FROM"):
					rcpts = nil
					w("250 OK")
				case strings.HasPrefix(cmd, "RCPT TO"):
					a := strings.TrimSpace(line[strings.Index(line, ":")+1:])
					a = strings.Trim(strings.Fields(a)[0], "<>")
					rcpts = append(rcpts, strings.ToLower(a))
					w("250 OK")
				case cmd == "DATA":
					w("354 go on")
					subject := ""
					for {
						l, err := r.ReadString('\n')
						if err != nil {
							return
						}
						t := strings.TrimRight(l, "\r\n")
						if t == "." {
							break
						}
						if subject == "" && strings.HasPrefix(strings.ToLower(t), "subject:") {
							subject = strings.TrimSpace(t[len("subject:"):])
						}
					}
					mu.Lock()
					for _, rc := range rcpts {
						appendSynced(mailFile, rc+" "+strings.ReplaceAll(subject, " ", "_"))
					}
					mu.Unlock()
					w("250 OK queued")
				case cmd == "RSET":
					rcpts = nil
					w("250 OK")
				case cmd == "NOOP":
					w("250 OK")
				case cmd == "QUIT":
					w("221 bye")
					return
				default:
					w("502 not implemented")
				}
			}
		}(conn)
	}
}

// ---- init ----

func listID(name string) string { return conf("list-" + name) }

func initAll() int {
	os.MkdirAll(keyDir, 0o755)
	if conf("done") != "" {
		fmt.Println("lmc: init: done before")
		return 0
	}
	appendSynced(filepath.Join(keyDir, "seed"), os.Getenv("HYDO_SEED"))
	if err := login(); err != nil {
		fmt.Println("lmc: init: login:", err)
		return 1
	}
	// the SMTP settings: the first server of the list points at the service smtp
	g := do("GET", "/api/settings", nil, 60*time.Second)
	st := g.data()
	if g.code != 200 || st == nil {
		fmt.Println("lmc: init: settings:", g.code, g.err, g.text())
		return 1
	}
	servers, _ := st["smtp"].([]any)
	if len(servers) == 0 {
		fmt.Println("lmc: init: settings: no SMTP server")
		return 1
	}
	s0, _ := servers[0].(map[string]any)
	s0["enabled"], s0["host"], s0["port"] = true, smtpHost, 25
	s0["auth_protocol"], s0["tls_type"], s0["username"], s0["password"] = "none", "none", "", ""
	s0["max_msg_retries"] = 2
	st["smtp"] = []any{s0}
	st["app.message_rate"] = 20
	p := do("PUT", "/api/settings", st, 60*time.Second)
	if p.code != 200 {
		fmt.Println("lmc: init: settings: PUT:", p.code, p.err, p.text())
		return 1
	}
	// Listmonk reloads itself after new settings
	time.Sleep(3 * time.Second)
	if !waitServing(time.Now().Add(120 * time.Second)) {
		fmt.Println("lmc: init: Listmonk did not answer after the settings")
		return 1
	}
	for _, name := range []string{"hydo-sub", "hydo-camp"} {
		a := do("POST", "/api/lists", map[string]any{"name": name, "type": "private", "optin": "single"}, 60*time.Second)
		id, _ := a.data()["id"].(float64)
		if a.code != 200 || id == 0 {
			fmt.Println("lmc: init: list", name+":", a.code, a.err, a.text())
			return 1
		}
		appendSynced(filepath.Join(keyDir, "list-"+name), strconv.Itoa(int(id)))
	}
	camp := atoiDef(listID("hydo-camp"), 0)
	for i := 1; i <= campSubs; i++ {
		a := do("POST", "/api/subscribers", map[string]any{
			"email": fmt.Sprintf("hydo-%d-r%d@example.com", seed(), i), "name": fmt.Sprintf("hydo r%d", i),
			"status": "enabled", "lists": []int{camp}, "preconfirm_subscriptions": true,
		}, 60*time.Second)
		if a.code != 200 {
			fmt.Println("lmc: init: subscriber of hydo-camp:", a.code, a.err, a.text())
			return 1
		}
	}
	appendSynced(filepath.Join(keyDir, "done"), "1")
	fmt.Println("lmc: init: the SMTP server, the lists and", campSubs, "subscribers of hydo-camp")
	return 0
}

// ---- the subscribers ----

func opSubscriber() int {
	r := rng()
	key := "s" + strconv.Itoa(cmdID())
	list := atoiDef(listID("hydo-sub"), 0)
	if list == 0 {
		fmt.Fprintln(os.Stderr, "lmc: op subscriber: no list (init did not run)")
		return 0
	}
	seq := 1
	o := op{"p", key, seq, "v1"}
	begin(o)
	a := do("POST", "/api/subscribers", map[string]any{
		"email": email(key), "name": subName(key, seq), "status": "enabled", "lists": []int{list},
		"preconfirm_subscriptions": true,
	}, 60*time.Second)
	oc, why := a.outcome()
	fid, _ := a.data()["id"].(float64)
	id := strconv.Itoa(int(fid))
	if oc == "ack" && fid == 0 {
		oc, why = "unknown", "a 2xx answer without the subscriber's id: "+a.text()
	}
	finish(o, oc, id, why)
	if oc != "ack" {
		return 0
	}
	plan := r.IntN(6) // 0: delete; 1, 2: an edit of the name; else the create only
	if plan > 2 {
		return 0
	}
	time.Sleep(time.Duration(200+r.IntN(800)) * time.Millisecond)
	seq++
	if plan == 0 {
		o := op{"x", key, seq, "x"}
		begin(o)
		a := do("DELETE", "/api/subscribers/"+id, nil, 60*time.Second)
		oc, why := a.outcome()
		finish(o, oc, id, why)
		return 0
	}
	o = op{"e", key, seq, "v" + strconv.Itoa(seq)}
	begin(o)
	a = do("PUT", "/api/subscribers/"+id, map[string]any{
		"email": email(key), "name": subName(key, seq), "status": "enabled", "lists": []int{list},
		"preconfirm_subscriptions": true,
	}, 60*time.Second)
	oc, why = a.outcome()
	finish(o, oc, id, why)
	return 0
}

// ---- the campaigns ----

func campaignState(id string) (string, int, error) {
	a := do("GET", "/api/campaigns/"+id, nil, 30*time.Second)
	if a.code != 200 {
		return "", 0, fmt.Errorf("GET /api/campaigns/%s: %d %v %s", id, a.code, a.err, a.text())
	}
	d := a.data()
	s, _ := d["status"].(string)
	sent, _ := d["sent"].(float64)
	return s, int(sent), nil
}

func opCampaign() int {
	list := atoiDef(listID("hydo-camp"), 0)
	if list == 0 {
		fmt.Fprintln(os.Stderr, "lmc: op campaign: no list (init did not run)")
		return 0
	}
	name := fmt.Sprintf("hydo-%d-c%d", seed(), cmdID())
	a := do("POST", "/api/campaigns", map[string]any{
		"name": name, "subject": name, "lists": []int{list}, "from_email": "hydo <hydo@example.com>",
		"content_type": "plain", "messenger": "email", "type": "regular", "body": "hello from " + name,
	}, 60*time.Second)
	fid, _ := a.data()["id"].(float64)
	if a.code != 200 || fid == 0 {
		fmt.Fprintln(os.Stderr, "lmc: op campaign: create:", a.code, a.err, a.text())
		return 0
	}
	id := strconv.Itoa(int(fid))
	appendSynced(filepath.Join(keyDir, "campaigns"), id+" "+name)
	s := do("PUT", "/api/campaigns/"+id+"/status", map[string]any{"status": "running"}, 60*time.Second)
	if s.code != 200 {
		fmt.Fprintln(os.Stderr, "lmc: op campaign: start:", s.code, s.err, s.text())
		return 0
	}
	appendSynced(filepath.Join(keyDir, "started"), id)
	event("lm.campaign_started") // the event of an aimed kill: A=lm.campaign_started+<ms>:kill-now-app
	until := time.Now().Add(150 * time.Second)
	for time.Now().Before(until) {
		st, sent, err := campaignState(id)
		if err == nil && (st == "finished" || st == "cancelled" || st == "paused") {
			fmt.Printf("lmc: op campaign: %s %s, sent %d\n", name, st, sent)
			return 0
		}
		time.Sleep(time.Second)
	}
	fmt.Println("lmc: op campaign:", name, "did not end within 150 s")
	return 0
}

// mails counts the e-mails of each subject to each recipient.
func mails() map[string]map[string]int {
	out := map[string]map[string]int{}
	for _, l := range readLines(mailFile) {
		f := strings.Fields(l)
		if len(f) != 2 {
			continue
		}
		if out[f[1]] == nil {
			out[f[1]] = map[string]int{}
		}
		out[f[1]][f[0]]++
	}
	return out
}

func checkCampaigns() int {
	if !waitServing(time.Now().Add(300 * time.Second)) {
		fmt.Println("lmc: check campaigns: Listmonk did not answer within 300 s of the heal")
		return 1
	}
	started := map[string]bool{}
	for _, l := range readLines(filepath.Join(keyDir, "started")) {
		started[l] = true
	}
	names := map[string]string{}
	for _, l := range readLines(filepath.Join(keyDir, "campaigns")) {
		if f := strings.Fields(l); len(f) == 2 && started[f[0]] {
			names[f[0]] = f[1]
		}
	}
	// a campaign that runs at the heal goes on: wait for it to end
	state, sentOf := map[string]string{}, map[string]int{}
	until := time.Now().Add(300 * time.Second)
	for {
		running := 0
		for id := range names {
			st, sent, err := campaignState(id)
			if err != nil {
				fmt.Println("lmc: check campaigns:", err)
				return 1
			}
			state[id], sentOf[id] = st, sent
			if st == "running" || st == "scheduled" {
				running++
			}
		}
		if running == 0 || time.Now().After(until) {
			break
		}
		time.Sleep(3 * time.Second)
	}
	time.Sleep(5 * time.Second) // the last e-mails of the SMTP pool
	ms := mails()
	// a fault of the service smtp, or of every link of a service ($HYDO_FAULTS names the
	// tokens: smtp, or a wildcard such as app-*), lets e-mails fail, which Listmonk counts as
	// not sent; without one, every e-mail must reach the server
	f := os.Getenv("HYDO_FAULTS")
	smtpFaults := strings.Contains(f, "smtp") || strings.Contains(f, "*")
	var ids []string
	for id := range names {
		ids = append(ids, id)
	}
	sort.Strings(ids)
	bad, judged := 0, 0
	for _, id := range ids {
		if state[id] != "finished" {
			fmt.Printf("lmc: check campaigns: campaign %s (%s) is %s, sent %d (not judged)\n", id, names[id], state[id], sentOf[id])
			continue
		}
		judged++
		got := ms[names[id]]
		var missing, dups []string
		for i := 1; i <= campSubs; i++ {
			rc := fmt.Sprintf("hydo-%d-r%d@example.com", seed(), i)
			switch n := got[rc]; {
			case n == 0:
				missing = append(missing, fmt.Sprintf("r%d", i))
			case n > 1:
				dups = append(dups, fmt.Sprintf("r%d x%d", i, n))
			}
		}
		// an e-mail that the SMTP server did not take (it was down, paused or cut off) is not
		// sent, and Listmonk finishes a campaign with such errors: the count must say so
		delivered := campSubs - len(missing)
		if !smtpFaults && len(missing) > 0 {
			// without a fault of the SMTP server, every e-mail of a finished campaign reaches it
			bad++
			fmt.Printf("lmc: check campaigns: campaign %s (%s) finished with sent %d, but %d of the %d subscribers got no e-mail, and the SMTP server had no fault: %s\n",
				id, names[id], sentOf[id], len(missing), campSubs, strings.Join(missing, " "))
		} else if sentOf[id] > delivered {
			bad++
			fmt.Printf("lmc: check campaigns: campaign %s (%s) finished with sent %d, but the SMTP server took e-mails for %d of the %d subscribers; no e-mail for %s\n",
				id, names[id], sentOf[id], delivered, campSubs, strings.Join(missing, " "))
		} else if len(missing) > 0 {
			fmt.Printf("lmc: check campaigns: campaign %s (%s) finished with sent %d and %d e-mails taken (the SMTP server refused or missed the others)\n",
				id, names[id], sentOf[id], delivered)
		}
		if len(dups) > 0 {
			fmt.Printf("lmc: check campaigns: campaign %s (%s): subscribers that got its e-mail more than once: %s\n", id, names[id], strings.Join(dups, ", "))
		}
	}
	if bad > 0 {
		return 1
	}
	fmt.Printf("lmc: check campaigns: %d finished campaigns, each counted no more e-mails than the SMTP server took\n", judged)
	return 0
}

// ---- the read-back of the subscribers, from PostgreSQL ----

func sql(q string) ([][]string, error) {
	var out []byte
	var err error
	for i := 0; i < 20; i++ {
		cmd := exec.Command("hydo-oci", "db", "psql", "-h", "127.0.0.1", "-U", "listmonk", "-d", "listmonk",
			"-At", "-F", "\t", "-v", "ON_ERROR_STOP=1", "-c", q)
		cmd.Env = append(os.Environ(), "PGPASSWORD=listmonk")
		out, err = cmd.CombinedOutput()
		if err == nil {
			break
		}
		time.Sleep(3 * time.Second)
	}
	if err != nil {
		return nil, fmt.Errorf("psql: %v: %s", err, strings.TrimSpace(string(out)))
	}
	var rows [][]string
	for _, l := range strings.Split(string(out), "\n") {
		if l != "" {
			rows = append(rows, strings.Split(l, "\t"))
		}
	}
	return rows, nil
}

func readBack() int {
	by, oc := opsByKey()
	if !waitServing(time.Now().Add(300 * time.Second)) {
		fmt.Println("no read-back: Listmonk did not answer within 300 s of the heal")
		return 0
	}
	rows, err := sql(fmt.Sprintf(`SELECT email, name FROM subscribers WHERE email LIKE 'hydo-%d-s%%'`, seed()))
	if err != nil {
		fmt.Println("no read-back:", err)
		return 0
	}
	have := map[string][]string{}
	pre := fmt.Sprintf("hydo-%d-", seed())
	for _, r := range rows {
		if len(r) != 2 {
			continue
		}
		k := strings.TrimSuffix(strings.TrimPrefix(r[0], pre), "@example.com")
		f := strings.Fields(r[1])
		have[k] = append(have[k], f[len(f)-1])
	}
	var keys []string
	for k := range by {
		keys = append(keys, k)
	}
	sort.Strings(keys)
	var ids, items []string
	odd := 0
	for _, k := range keys {
		v, copies := "x", len(have[k])
		if copies == 1 {
			v = have[k][0]
		} else if copies > 1 {
			v = fmt.Sprintf("dup%d", copies)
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
	fmt.Printf("read back %d writes of %d subscribers\n", len(items), len(keys))
	return 0
}

func checkServes() int {
	list := atoiDef(listID("hydo-sub"), 0)
	key := fmt.Sprintf("serves%d", time.Now().UnixNano()%1000000)
	a := do("POST", "/api/subscribers", map[string]any{
		"email": email(key), "name": key, "status": "enabled", "lists": []int{list}, "preconfirm_subscriptions": true,
	}, 30*time.Second)
	fid, _ := a.data()["id"].(float64)
	if a.code != 200 || fid == 0 {
		fmt.Println("lmc: check serves: create:", a.code, a.err, a.text())
		return 1
	}
	id := strconv.Itoa(int(fid))
	if g := do("GET", "/api/subscribers/"+id, nil, 30*time.Second); g.code != 200 {
		fmt.Println("lmc: check serves: read:", g.code, g.err, g.text())
		return 1
	}
	do("DELETE", "/api/subscribers/"+id, nil, 30*time.Second)
	return 0
}

func main() {
	if len(os.Args) < 2 {
		fmt.Fprintln(os.Stderr, "usage: lmc ready|smtp|init|op subscriber|op campaign|readback|check campaigns|check serves")
		os.Exit(2)
	}
	var rc int
	switch strings.Join(os.Args[1:], " ") {
	case "ready":
		rc = ready()
	case "smtp":
		rc = smtpServe()
	case "init":
		rc = initAll()
	case "op subscriber":
		rc = opSubscriber()
	case "op campaign":
		rc = opCampaign()
	case "readback":
		rc = readBack()
	case "check campaigns":
		rc = checkCampaigns()
	case "check serves":
		rc = checkServes()
	default:
		rc = 2
	}
	os.Exit(rc)
}
