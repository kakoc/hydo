// mmc: the test client of the Mattermost example. One static program with one subcommand per
// client operation. Each write records HYDO-HIST records of the history `mm` (hydo guide
// messages): one before the request and one after the answer.
//
//	mmc ready                  exit 0 when Mattermost answers /api/v4/system/ping
//	mmc init                   the users, the team hydo and its channels c0, c1, c2
//	mmc post <id> <seed>       a new root post p<id> in a channel the seed picks
//	mmc reply <id> <seed>      a reply r<id> to a root post the seed picks
//	mmc delete <id> <seed>     delete a post the seed picks (d<id>)
//	mmc react <id> <seed>      a reaction x<id> on a post the seed picks
//	mmc header <id> <seed>     change a channel's header, as a channel admin does
//	mmc readback               the final state of every write (status records of the history mm)
//	mmc unread                 print each channel's unread count for the user reader
//
// Every choice comes from the seed hydo gives. The program reads the guest clock only through
// /proc/uptime for its deadlines, which a clock step (T=) does not move.
package main

import (
	"bytes"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"os"
	"os/exec"
	"sort"
	"strconv"
	"strings"
	"time"
)

const (
	base     = "http://10.89.0.12:8065/api/v4"
	adminPw  = "Hydo-admin-pw-1"
	readerPw = "Hydo-reader-pw-1"
	hist     = "mm"
	opsFile  = "/data/mmc/ops"   // one line per write: <id> <kind> <post id> <emoji>
	cacheF   = "/data/mmc/state" // the token and the ids, so that a command need not log in
)

var channels = []string{"c0", "c1", "c2"}
var emojis = []string{"thumbsup", "heart", "smile", "tada", "rocket", "eyes"}

// ---- the history recorder (the wire format of hydo_hist.sh) ----

func uptime() float64 {
	b, err := os.ReadFile("/proc/uptime")
	if err != nil {
		return 0
	}
	f := strings.Fields(string(b))
	v, _ := strconv.ParseFloat(f[0], 64)
	return v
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

func hrec(proc any, typ string, args ...string) {
	out := os.Getenv("HYDO_HIST_OUT")
	if out == "off" {
		return
	}
	if out == "" {
		out = "/dev/console"
	}
	f, err := os.OpenFile(out, os.O_WRONLY|os.O_APPEND|os.O_CREATE, 0o644)
	if err != nil {
		return
	}
	defer f.Close()
	f.WriteString(fmt.Sprintf("HYDO-HIST %s %v %s %s %s\n", hist, proc, typ, uptimeNs(), strings.Join(args, " ")))
}

// event writes an SDK assertion record, the event of a reaction (A=mm.post_sent+<ms>:kill-mm)
func event(id string) {
	f, err := os.OpenFile("/dev/console", os.O_WRONLY, 0)
	if err != nil {
		return
	}
	defer f.Close()
	fmt.Fprintf(f, "HYDO-ASSERT {\"t\":\"sometimes\",\"id\":%q,\"ok\":true}\n", id)
}

func appendSync(path, line string) {
	if path == "" {
		return
	}
	os.MkdirAll(path[:strings.LastIndexByte(path, '/')], 0o755)
	f, err := os.OpenFile(path, os.O_WRONLY|os.O_APPEND|os.O_CREATE|os.O_SYNC, 0o644)
	if err != nil {
		return
	}
	defer f.Close()
	f.WriteString(line + "\n")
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

func cmdID() string { return os.Getenv("HYDO_CMD_ID") }

func begin(id string) {
	appendSync(os.Getenv("HYDO_OUTCOMES"), id+" unknown")
	hrec(cmdID(), "invoke", "send", hist, id)
}

// finish records the outcome: ack, failed (an answer that says nothing changed) or unknown
func finish(id, oc, sysid, why string) {
	appendSync(os.Getenv("HYDO_OUTCOMES"), id+" "+oc)
	if oc == "ack" {
		appendSync(os.Getenv("HYDO_ACKED"), id)
	}
	it := id
	if sysid != "" {
		it += ";o=" + enc(sysid)
	}
	hrec(cmdID(), map[string]string{"ack": "ok", "failed": "fail", "unknown": "info"}[oc], "send", hist, it)
	fmt.Printf("%s: %s %s %s\n", id, oc, sysid, why)
}

// ---- HTTP ----

type answer struct {
	status int
	body   []byte
	token  string
	err    error
}

func (a answer) text() string {
	if a.err != nil {
		return a.err.Error()
	}
	s := string(a.body)
	if len(s) > 160 {
		s = s[:160]
	}
	return fmt.Sprintf("HTTP %d %s", a.status, s)
}

func call(method, path, token string, body any, timeout time.Duration) answer {
	var rd io.Reader
	if body != nil {
		b, _ := json.Marshal(body)
		rd = bytes.NewReader(b)
	}
	req, err := http.NewRequest(method, base+path, rd)
	if err != nil {
		return answer{err: err}
	}
	req.Header.Set("Content-Type", "application/json")
	req.Header.Set("X-Requested-With", "XMLHttpRequest")
	if token != "" {
		req.Header.Set("Authorization", "Bearer "+token)
	}
	cl := &http.Client{Timeout: timeout}
	res, err := cl.Do(req)
	if err != nil {
		return answer{err: err}
	}
	defer res.Body.Close()
	b, err := io.ReadAll(res.Body)
	return answer{status: res.StatusCode, body: b, token: res.Header.Get("Token"), err: err}
}

func die(code int, f string, a ...any) {
	fmt.Fprintf(os.Stderr, "mmc: "+f+"\n", a...)
	os.Exit(code)
}

func atoi(s string) int64 {
	v, err := strconv.ParseInt(s, 10, 64)
	if err != nil {
		die(2, "not a number: %s", s)
	}
	return v
}

// ---- the session and the ids ----

type state struct {
	Token    string   `json:"token"`
	Admin    string   `json:"admin"`
	Reader   string   `json:"reader"`
	RToken   string   `json:"rtoken"`
	Team     string   `json:"team"`
	Channels []string `json:"channels"`
}

func login(user, pw string) (string, string, error) {
	a := call("POST", "/users/login", "", map[string]string{"login_id": user, "password": pw}, 10*time.Second)
	if a.err != nil || a.status != 200 || a.token == "" {
		return "", "", fmt.Errorf("login %s: %s", user, a.text())
	}
	var u struct{ Id string }
	json.Unmarshal(a.body, &u)
	return a.token, u.Id, nil
}

func idOf(a answer) string {
	var o struct{ Id string }
	json.Unmarshal(a.body, &o)
	return o.Id
}

// load reads the cached state; the commands use it as it is (a stale token answers 401, and the
// next command logs in again)
func load() state {
	var s state
	if b, err := os.ReadFile(cacheF); err == nil && json.Unmarshal(b, &s) == nil && s.Token != "" && len(s.Channels) == 3 {
		return s
	}
	s, err := fetchState()
	if err != nil {
		die(3, "no session: %v", err)
	}
	return s
}

func fetchState() (state, error) {
	var s state
	var err error
	if s.Token, s.Admin, err = login("admin", adminPw); err != nil {
		return s, err
	}
	if s.RToken, s.Reader, err = login("reader", readerPw); err != nil {
		return s, err
	}
	a := call("GET", "/teams/name/hydo", s.Token, nil, 10*time.Second)
	if a.status != 200 {
		return s, fmt.Errorf("team: %s", a.text())
	}
	s.Team = idOf(a)
	for _, c := range channels {
		a := call("GET", "/teams/"+s.Team+"/channels/name/"+c, s.Token, nil, 10*time.Second)
		if a.status != 200 {
			return s, fmt.Errorf("channel %s: %s", c, a.text())
		}
		s.Channels = append(s.Channels, idOf(a))
	}
	b, _ := json.Marshal(s)
	os.MkdirAll("/data/mmc", 0o755)
	os.WriteFile(cacheF+".tmp", b, 0o644)
	os.Rename(cacheF+".tmp", cacheF)
	return s, nil
}

// relogin drops the cache after a 401 (the session ended: a restore, or a lost write)
func relogin(a answer) {
	if a.status == 401 {
		os.Remove(cacheF)
	}
}

// ---- ready and init ----

func ready() {
	a := call("GET", "/system/ping", "", nil, 3*time.Second)
	if a.err != nil || a.status != 200 || !bytes.Contains(a.body, []byte(`"OK"`)) {
		os.Exit(1)
	}
}

func initAll() {
	end := uptime() + 300
	for {
		err := initOnce()
		if err == nil {
			fmt.Println("init: users admin and reader, team hydo, channels c0 c1 c2")
			return
		}
		if uptime() > end {
			die(1, "init: %v", err)
		}
		fmt.Fprintln(os.Stderr, "init:", err)
		time.Sleep(2 * time.Second)
	}
}

func initOnce() error {
	// the first user of a new server becomes its system admin
	a := call("POST", "/users", "", map[string]string{"email": "admin@hydo.test", "username": "admin", "password": adminPw}, 20*time.Second)
	if a.err != nil || (a.status != 201 && a.status != 400) {
		return fmt.Errorf("admin: %s", a.text())
	}
	tok, _, err := login("admin", adminPw)
	if err != nil {
		return err
	}
	a = call("POST", "/users", tok, map[string]string{"email": "reader@hydo.test", "username": "reader", "password": readerPw}, 20*time.Second)
	if a.err != nil || (a.status != 201 && a.status != 400) {
		return fmt.Errorf("reader: %s", a.text())
	}
	a = call("POST", "/teams", tok, map[string]string{"name": "hydo", "display_name": "hydo", "type": "O"}, 20*time.Second)
	if a.err != nil || (a.status != 201 && a.status != 400) {
		return fmt.Errorf("team: %s", a.text())
	}
	a = call("GET", "/teams/name/hydo", tok, nil, 10*time.Second)
	if a.status != 200 {
		return fmt.Errorf("team: %s", a.text())
	}
	team := idOf(a)
	a = call("GET", "/users/username/reader", tok, nil, 10*time.Second)
	if a.status != 200 {
		return fmt.Errorf("reader: %s", a.text())
	}
	reader := idOf(a)
	a = call("POST", "/teams/"+team+"/members", tok, map[string]string{"team_id": team, "user_id": reader}, 20*time.Second)
	if a.err != nil || a.status != 201 {
		return fmt.Errorf("reader joins the team: %s", a.text())
	}
	for _, c := range channels {
		a = call("POST", "/channels", tok, map[string]string{"team_id": team, "name": c, "display_name": c, "type": "O"}, 20*time.Second)
		if a.err != nil || (a.status != 201 && a.status != 400) {
			return fmt.Errorf("channel %s: %s", c, a.text())
		}
		a = call("GET", "/teams/"+team+"/channels/name/"+c, tok, nil, 10*time.Second)
		if a.status != 200 {
			return fmt.Errorf("channel %s: %s", c, a.text())
		}
		a = call("POST", "/channels/"+idOf(a)+"/members", tok, map[string]string{"user_id": reader}, 20*time.Second)
		if a.err != nil || a.status != 201 {
			return fmt.Errorf("reader joins %s: %s", c, a.text())
		}
	}
	_, err = fetchState()
	return err
}

// ---- the writes ----

type post struct {
	Id        string `json:"id"`
	RootId    string `json:"root_id"`
	Type      string `json:"type"`
	Message   string `json:"message"`
	ChannelId string `json:"channel_id"`
}

// listing returns the channel's latest posts, newest first
func listing(s state, ch string) []post {
	a := call("GET", "/channels/"+ch+"/posts?per_page=60", s.Token, nil, 10*time.Second)
	if a.status != 200 {
		relogin(a)
		die(1, "list: %s", a.text())
	}
	var l struct {
		Order []string        `json:"order"`
		Posts map[string]post `json:"posts"`
	}
	json.Unmarshal(a.body, &l)
	var out []post
	for _, id := range l.Order {
		if p, ok := l.Posts[id]; ok && p.Type == "" {
			out = append(out, p)
		}
	}
	return out
}

// outcome: 201 and 200 acknowledge; 400, 403 and 404 say that nothing changed; the rest is unknown
func outcome(a answer) string {
	switch {
	case a.err != nil:
		return "unknown"
	case a.status == 200 || a.status == 201:
		return "ack"
	case a.status == 400 || a.status == 403 || a.status == 404:
		return "failed"
	}
	return "unknown"
}

func create(id, seed int64, reply bool) {
	s := load()
	ch := s.Channels[seed%3]
	body := map[string]string{"channel_id": ch}
	name := fmt.Sprintf("p%d", id)
	if reply {
		name = fmt.Sprintf("r%d", id)
		var roots []post
		for _, p := range listing(s, ch) {
			if p.RootId == "" {
				roots = append(roots, p)
			}
		}
		if len(roots) == 0 {
			fmt.Println("reply: no root post yet")
			return
		}
		body["root_id"] = roots[(seed/3)%int64(len(roots))].Id
	}
	body["message"] = name
	body["pending_post_id"] = fmt.Sprintf("%s:%d", s.Admin, 1_700_000_000_000+id)
	root := body["root_id"]
	if root == "" {
		root = "-"
	}
	appendSync(opsFile, fmt.Sprintf("%s %s %s -", name, map[bool]string{false: "post", true: "reply"}[reply], root))
	begin(name)
	event("mm.post_sent")
	a := call("POST", "/posts", s.Token, body, 20*time.Second)
	relogin(a)
	oc := outcome(a)
	finish(name, oc, idOf(a), a.text())
	if oc == "ack" {
		event("mm.post_acked")
	}
}

func pick(s state, seed int64) (post, bool) {
	l := listing(s, s.Channels[seed%3])
	if len(l) == 0 {
		return post{}, false
	}
	return l[(seed/3)%int64(len(l))], true
}

func del(id, seed int64) {
	s := load()
	p, ok := pick(s, seed)
	if !ok {
		fmt.Println("delete: no post yet")
		return
	}
	name := fmt.Sprintf("d%d", id)
	appendSync(opsFile, fmt.Sprintf("%s delete %s -", name, p.Id))
	begin(name)
	a := call("DELETE", "/posts/"+p.Id, s.Token, nil, 20*time.Second)
	relogin(a)
	finish(name, outcome(a), p.Id, p.Message+" "+a.text())
}

func react(id, seed int64) {
	s := load()
	p, ok := pick(s, seed)
	if !ok {
		fmt.Println("react: no post yet")
		return
	}
	name := fmt.Sprintf("x%d", id)
	e := emojis[(seed/7)%int64(len(emojis))]
	appendSync(opsFile, fmt.Sprintf("%s react %s %s", name, p.Id, e))
	begin(name)
	a := call("POST", "/reactions", s.Token, map[string]string{"user_id": s.Admin, "post_id": p.Id, "emoji_name": e}, 20*time.Second)
	relogin(a)
	finish(name, outcome(a), p.Id, e+" "+a.text())
}

// header changes a channel's header: the operation of a channel admin, beside the posts
func header(id, seed int64) {
	s := load()
	ch := s.Channels[seed%3]
	a := call("PUT", "/channels/"+ch+"/patch", s.Token, map[string]string{"header": fmt.Sprintf("h%d", id)}, 20*time.Second)
	relogin(a)
	fmt.Printf("header h%d on %s: %s\n", id, channels[seed%3], a.text())
	if a.err == nil && a.status == 200 {
		event("mm.header_changed")
	} else {
		event("mm.header_refused")
	}
	if a.err != nil || a.status >= 500 {
		os.Exit(1)
	}
}

// ---- SQL through psql in the postgres image ----

func sql(q string) ([][]string, error) {
	cmd := exec.Command("/bin/hydo-oci", "db", "/bin/sh", "-c",
		`PGPASSWORD=mmpw PGCONNECT_TIMEOUT=5 psql -h 10.89.0.11 -U mmuser -d mattermost -v ON_ERROR_STOP=1 -At -F '|' -c "$0"`, q)
	var out, errb bytes.Buffer
	cmd.Stdout, cmd.Stderr = &out, &errb
	done := make(chan error, 1)
	if err := cmd.Start(); err != nil {
		return nil, err
	}
	go func() { done <- cmd.Wait() }()
	select {
	case err := <-done:
		if err != nil {
			return nil, fmt.Errorf("psql: %v: %s", err, strings.TrimSpace(errb.String()))
		}
	case <-time.After(30 * time.Second):
		cmd.Process.Kill()
		return nil, fmt.Errorf("psql: no answer within 30 s")
	}
	var rows [][]string
	for _, l := range strings.Split(out.String(), "\n") {
		if l = strings.TrimRight(l, "\r"); l != "" {
			rows = append(rows, strings.Split(l, "|"))
		}
	}
	return rows, nil
}

// ---- the read-back ----

type op struct{ id, kind, target, emoji string }

func readOps() []op {
	b, _ := os.ReadFile(opsFile)
	seen := map[string]bool{}
	var out []op
	for _, l := range strings.Split(string(b), "\n") {
		f := strings.Fields(l)
		if len(f) == 4 && !seen[f[0]] {
			seen[f[0]] = true
			out = append(out, op{f[0], f[1], f[2], f[3]})
		}
	}
	return out
}

// readback waits until Mattermost answers (up to 200 s of guest uptime), then reads every write's
// effect from the database and writes one status item per write
func readback() {
	end := uptime() + 200
	for {
		a := call("GET", "/system/ping", "", nil, 3*time.Second)
		if a.err == nil && a.status == 200 {
			break
		}
		if uptime() > end {
			fmt.Println("readback: Mattermost does not answer")
			break
		}
		time.Sleep(2 * time.Second)
	}
	ops := readOps()
	var posts, reacts [][]string
	var err error
	for {
		posts, err = sql(`SELECT id, message, rootid, deleteat FROM posts WHERE type = '' AND message ~ '^[pr][0-9]+$'`)
		if err == nil {
			reacts, err = sql(`SELECT postid, emojiname FROM reactions WHERE deleteat = 0`)
		}
		if err == nil || uptime() > end+60 {
			break
		}
		time.Sleep(2 * time.Second)
	}
	proc := "readback"
	if err != nil {
		hrec(proc, "invoke", "status", hist)
		hrec(proc, "info", "status", hist)
		fmt.Println("readback:", err)
		os.Exit(1)
	}
	byMsg := map[string][]string{} // message -> post ids
	deleted := map[string]bool{}
	exists := map[string]bool{}
	for _, r := range posts {
		if len(r) < 4 {
			continue
		}
		byMsg[r[1]] = append(byMsg[r[1]], r[0])
		exists[r[0]] = true
		deleted[r[0]] = r[3] != "0"
	}
	reacted := map[string]bool{}
	for _, r := range reacts {
		if len(r) == 2 {
			reacted[r[0]+" "+r[1]] = true
		}
	}
	var items, ids []string
	dups := 0
	for _, o := range ops {
		it := o.id
		switch o.kind {
		case "post", "reply":
			ps := byMsg[o.id]
			switch {
			case len(ps) == 1:
				it += ";o=" + ps[0] + ";s=ok;f=1"
			case len(ps) > 1:
				it += ";o=" + ps[0] + ";s=fail;f=1;e=" + enc(fmt.Sprintf("stored %d times", len(ps)))
				dups++
			default:
				it += ";s=fail;f=0;e=missing"
			}
		case "delete":
			switch {
			case !exists[o.target]:
				it += ";o=" + o.target + ";s=info"
			case deleted[o.target]:
				it += ";o=" + o.target + ";s=ok;f=1"
			default:
				it += ";o=" + o.target + ";s=fail;f=0;e=not_deleted"
			}
		case "react":
			switch {
			case reacted[o.target+" "+o.emoji]:
				it += ";o=" + o.target + ";s=ok;f=1"
			case deleted[o.target]:
				it += ";o=" + o.target + ";s=ok" // the post is gone: the reaction is not judged
			default:
				it += ";o=" + o.target + ";s=fail;f=0;e=missing"
			}
		default:
			continue
		}
		ids = append(ids, o.id)
		items = append(items, it)
	}
	for i := 0; i < len(items); i += 6 { // short console lines
		j := min(i+6, len(items))
		hrec(proc, "invoke", append([]string{"status", hist}, ids[i:j]...)...)
		hrec(proc, "ok", append([]string{"status", hist}, items[i:j]...)...)
	}
	fmt.Printf("read back %d writes, %d posts, %d reactions, %d stored twice\n", len(items), len(posts), len(reacts), dups)
}

// unread prints the reader's unread counts as the API gives them, beside the posts the
// reader has not seen (the reader never views a channel)
func unread() {
	s := load()
	var names []string
	for i, ch := range s.Channels {
		a := call("GET", "/users/"+s.Reader+"/channels/"+ch+"/unread", s.RToken, nil, 10*time.Second)
		names = append(names, fmt.Sprintf("%s %s", channels[i], strings.TrimSpace(string(a.body))))
	}
	sort.Strings(names)
	fmt.Println(strings.Join(names, "\n"))
}

func main() {
	if len(os.Args) < 2 {
		die(2, "usage: mmc ready|init|post|reply|delete|react|header|readback|unread ...")
	}
	arg := func(i int) int64 {
		if len(os.Args) <= i {
			die(2, "missing argument")
		}
		return atoi(os.Args[i])
	}
	switch os.Args[1] {
	case "ready":
		ready()
	case "init":
		initAll()
	case "post":
		create(arg(2), arg(3), false)
	case "reply":
		create(arg(2), arg(3), true)
	case "delete":
		del(arg(2), arg(3))
	case "react":
		react(arg(2), arg(3))
	case "header":
		header(arg(2), arg(3))
	case "readback":
		readback()
	case "unread":
		unread()
	default:
		die(2, "unknown command %s", os.Args[1])
	}
}
