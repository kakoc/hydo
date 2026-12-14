// pac is the test client of the Plausible Analytics example: the setup, the workload's events
// and goal changes, and the checks.
//
//	pac ready             Plausible answers /api/system/health/ready
//	pac init              the admin, the site, a Stats API key and a Plugins API token
//	pac op event          1 to 3 pageviews through POST /api/event
//	pac op goal           a new custom-event goal through the Plugins API
//	pac op ungoal         the deletion of an acknowledged goal through the Plugins API
//	pac check counted     each acknowledged event is counted once in the Stats API
//	pac check goals       each acknowledged goal change holds
//	pac check serves      a new event is counted within the check's deadline
//	pac stats             the pages and their counts, from the Stats API and from ClickHouse
//
// Plausible listens on 10.89.0.13:8000, ClickHouse on 10.89.0.12:8123.
//
// Each event has its own page /e/<cmd>x<i>, so the Stats API's breakdown by page gives the count
// of each event. Its id in $HYDO_OUTCOMES is e<cmd>x<i>. A 202 without the header
// x-plausible-dropped acknowledges it; a 4xx or a 202 with the header fails it (Plausible says it
// dropped the event); every other answer, a timeout and no answer are unknown. The client
// records the boot and the uptime of each acknowledgement in /data/pac/acks, so that the check
// can exempt the events that a crash of Plausible may lose: Plausible keeps the events of the
// last 5 s in memory (CLICKHOUSE_FLUSH_INTERVAL_MS).
//
// A goal is g<cmd>, a custom-event goal with that event name. Its create's id is g.<name>, its
// deletion's id is d.<name>. A goal is deleted at most once, and only after an acknowledged
// create.
package main

import (
	"bytes"
	"encoding/base64"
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
	"syscall"
	"time"
)

const (
	base      = "http://10.89.0.13:8000"
	chURL     = "http://10.89.0.12:8123/"
	domain    = "site1.hydo.test"
	stateDir  = "/data/pac"
	statsKey  = "hydo0stats0key0a1b2c3d4e5f60718293a4b5c6d7e8f9012345678abcdef0123"
	tokenFile = "/data/vol/plausible/hydo-plugins-token"
	ua        = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0" + ".0.0 Safari/537.36" // split: one constant, the same bytes
)

func atoiDef(s string, d int) int {
	if n, err := strconv.Atoi(strings.TrimSpace(s)); err == nil {
		return n
	}
	return d
}

func cmdID() int { return atoiDef(os.Getenv("HYDO_CMD_ID"), 0) }

func seed() uint64 { return uint64(atoiDef(os.Getenv("HYDO_SEED"), 0)) }

func rng() *rand.Rand { return rand.New(rand.NewPCG(seed(), uint64(cmdID()))) }

func appendLine(path, line string) {
	if path == "" {
		return
	}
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

func uptimeMs() int64 {
	b, err := os.ReadFile("/proc/uptime")
	if err != nil {
		return 0
	}
	f := strings.Fields(string(b))
	if len(f) == 0 {
		return 0
	}
	v, _ := strconv.ParseFloat(f[0], 64)
	return int64(v * 1000)
}

// boot is 1 in the first boot and 1 more after each power cut ($HYDO_FAULTS has a cut line).
func boot() int {
	n := 1
	for _, l := range readLines(os.Getenv("HYDO_FAULTS")) {
		if strings.HasPrefix(l, "cut ") {
			n++
		}
	}
	return n
}

func console(s string) {
	if f, err := os.OpenFile("/dev/console", os.O_WRONLY, 0); err == nil {
		fmt.Fprintln(f, s)
		f.Close()
	}
}

// event writes an SDK assertion record, the event of a reaction (A=pac.event_acked+<ms>:...).
func event(id string) {
	console(fmt.Sprintf("HYDO-ASSERT {\"t\":\"sometimes\",\"id\":%q,\"ok\":true}", id))
}

type answer struct {
	code    int
	body    []byte
	dropped string
	err     error
}

func do(req *http.Request, timeout time.Duration) answer {
	c := &http.Client{Timeout: timeout}
	resp, err := c.Do(req)
	if err != nil {
		return answer{err: err}
	}
	defer resp.Body.Close()
	b, err := io.ReadAll(resp.Body)
	if err != nil {
		return answer{code: resp.StatusCode, err: err}
	}
	return answer{code: resp.StatusCode, body: b, dropped: resp.Header.Get("x-plausible-dropped")}
}

func (a answer) String() string {
	if a.err != nil {
		return "error " + a.err.Error()
	}
	b := string(a.body)
	if len(b) > 300 {
		b = b[:300]
	}
	return fmt.Sprintf("%d %s", a.code, strings.ReplaceAll(b, "\n", " "))
}

func sendEvent(path, ip string, timeout time.Duration) answer {
	body, _ := json.Marshal(map[string]string{"name": "pageview", "url": "http://" + domain + path, "domain": domain})
	req, _ := http.NewRequest("POST", base+"/api/event", bytes.NewReader(body))
	req.Header.Set("Content-Type", "application/json")
	req.Header.Set("User-Agent", ua)
	req.Header.Set("X-Forwarded-For", ip)
	return do(req, timeout)
}

func pluginsToken() string {
	b, _ := os.ReadFile(tokenFile)
	return strings.TrimSpace(string(b))
}

func plugins(method, path string, body any, timeout time.Duration) answer {
	var r io.Reader
	if body != nil {
		b, _ := json.Marshal(body)
		r = bytes.NewReader(b)
	}
	req, _ := http.NewRequest(method, base+"/api/plugins/v1"+path, r)
	req.Header.Set("Content-Type", "application/json")
	req.Header.Set("Authorization", "Basic "+base64.StdEncoding.EncodeToString([]byte(pluginsToken())))
	return do(req, timeout)
}

// pageCounts asks the Stats API for the pageviews of every page. The range is fixed: "all" ends
// at today on the server's clock, which a clock step moves. init gives the site a history that
// starts on 2026-01-01, as a site that has run for a year has: Plausible counts no event older
// than the site's native_stats_start_at, and a clock step back would put the events of a new
// site before it.
func pageCounts() (map[string]int, error) {
	q := map[string]any{"site_id": domain, "metrics": []string{"pageviews"}, "date_range": []string{"2025-01-01", "2027-12-31"},
		"dimensions": []string{"event:page"}, "pagination": map[string]int{"limit": 10000, "offset": 0}}
	b, _ := json.Marshal(q)
	req, _ := http.NewRequest("POST", base+"/api/v2/query", bytes.NewReader(b))
	req.Header.Set("Content-Type", "application/json")
	req.Header.Set("Authorization", "Bearer "+statsKey)
	a := do(req, 20*time.Second)
	if a.err != nil || a.code != 200 {
		return nil, fmt.Errorf("stats api: %s", a)
	}
	var res struct {
		Results []struct {
			Metrics    []float64 `json:"metrics"`
			Dimensions []string  `json:"dimensions"`
		} `json:"results"`
	}
	if err := json.Unmarshal(a.body, &res); err != nil {
		return nil, err
	}
	m := map[string]int{}
	for _, r := range res.Results {
		if len(r.Dimensions) == 1 && len(r.Metrics) == 1 {
			m[r.Dimensions[0]] = int(r.Metrics[0])
		}
	}
	return m, nil
}

// chCounts asks ClickHouse for the rows of every page (a diagnostic: the check judges the Stats API).
func chCounts() (map[string]int, error) {
	q := "SELECT pathname, count() FROM plausible_events_db.events_v2 GROUP BY pathname FORMAT TSV"
	req, _ := http.NewRequest("POST", chURL, strings.NewReader(q))
	a := do(req, 20*time.Second)
	if a.err != nil || a.code != 200 {
		return nil, fmt.Errorf("clickhouse: %s", a)
	}
	m := map[string]int{}
	for _, l := range strings.Split(string(a.body), "\n") {
		f := strings.Split(l, "\t")
		if len(f) == 2 {
			m[f[0]] = atoiDef(f[1], 0)
		}
	}
	return m, nil
}

func cmdReady() int {
	req, _ := http.NewRequest("GET", base+"/api/system/health/ready", nil)
	a := do(req, 4*time.Second)
	if a.err == nil && a.code == 200 {
		return 0
	}
	return 1
}

const initExpr = `
pw = "Hydo-plausible-pass-7q!"
{:ok, u} = Plausible.Repo.insert(Plausible.Auth.User.new(%{email: "admin@hydo.test", name: "Admin", password: pw, password_confirmation: pw}))
{:ok, %{site: s0}} = Plausible.Sites.create(u, %{"domain" => "site1.hydo.test", "timezone" => "Etc/UTC"})
s = Plausible.Repo.update!(Ecto.Changeset.change(s0, native_stats_start_at: ~N[2026-01-01 00:00:00], stats_start_date: ~D[2026-01-01]))
{:ok, t} = Plausible.Teams.get_or_create(u)
{:ok, _} = Plausible.Auth.create_stats_api_key(u, t, "hydo", "KEY")
{:ok, _, raw} = Plausible.Plugins.API.Tokens.create(s, "hydo")
File.write!("/var/lib/plausible/hydo-plugins-token", raw)
IO.puts("HYDO-INIT-DONE")
`

func cmdInit() int {
	expr := strings.Replace(initExpr, "KEY", statsKey, 1)
	out, err := exec.Command("timeout", "300", "hydo-oci", "plausible", "/app/bin/plausible", "rpc", expr).CombinedOutput()
	fmt.Printf("rpc: %s\n", strings.TrimSpace(string(out)))
	if err != nil || !strings.Contains(string(out), "HYDO-INIT-DONE") {
		fmt.Println("init: the rpc failed")
		return 1
	}
	// Plausible takes events only for a site in its cache: wait until a probe is not dropped and
	// the Stats API answers.
	deadline := time.Now().Add(240 * time.Second)
	for time.Now().Before(deadline) {
		a := sendEvent("/probe", "10.200.0.1", 10*time.Second)
		if a.err == nil && a.code == 202 && a.dropped == "" {
			if _, err := pageCounts(); err == nil {
				a2 := plugins("GET", "/goals?limit=1", nil, 10*time.Second)
				if a2.code == 200 {
					fmt.Println("init: done")
					return 0
				}
				fmt.Printf("init: plugins api %s\n", a2)
			}
		}
		time.Sleep(2 * time.Second)
	}
	fmt.Println("init: the site was not ready in 240 s")
	return 1
}

func outcome(a answer) string {
	switch {
	case a.err != nil:
		return "unknown"
	case a.code >= 200 && a.code < 300:
		return "ack"
	case a.code >= 400 && a.code < 500:
		return "failed"
	}
	return "unknown"
}

func opEvent() int {
	r := rng()
	n := 1 + r.IntN(3)
	ip := fmt.Sprintf("10.%d.%d.%d", 100+r.IntN(50), r.IntN(250), 1+r.IntN(250))
	rc := 0
	for i := 1; i <= n; i++ {
		id := fmt.Sprintf("e%dx%d", cmdID(), i)
		appendLine(os.Getenv("HYDO_OUTCOMES"), id+" unknown")
		a := sendEvent("/e/"+id[1:], ip, 10*time.Second)
		oc := outcome(a)
		if oc == "ack" && a.dropped != "" {
			oc = "failed"
		}
		if oc == "ack" {
			appendLine(stateDir+"/acks", fmt.Sprintf("%s %d %d", id, boot(), uptimeMs()))
			appendLine(os.Getenv("HYDO_ACKED"), id)
			event("pac.event_acked")
		}
		appendLine(os.Getenv("HYDO_OUTCOMES"), id+" "+oc)
		if oc != "ack" {
			fmt.Printf("%s %s: %s\n", id, oc, a)
			rc = 1
		}
	}
	return rc
}

func opGoal() int {
	name := fmt.Sprintf("g%d", cmdID())
	id := "g." + name
	appendLine(os.Getenv("HYDO_OUTCOMES"), id+" unknown")
	a := plugins("PUT", "/goals", map[string]any{"goals": []any{map[string]any{"goal_type": "Goal.CustomEvent", "goal": map[string]string{"event_name": name}}}}, 15*time.Second)
	oc := outcome(a)
	if oc == "ack" {
		var res struct {
			Goals []struct {
				Goal struct {
					ID int `json:"id"`
				} `json:"goal"`
			} `json:"goals"`
		}
		json.Unmarshal(a.body, &res)
		gid := 0
		if len(res.Goals) == 1 {
			gid = res.Goals[0].Goal.ID
		}
		appendLine(stateDir+"/goals", fmt.Sprintf("%s %d", name, gid))
		appendLine(os.Getenv("HYDO_ACKED"), id)
	}
	appendLine(os.Getenv("HYDO_OUTCOMES"), id+" "+oc)
	if oc != "ack" {
		fmt.Printf("%s %s: %s\n", id, oc, a)
		return 1
	}
	return 0
}

// lock takes a goal for one deletion: a file that exists once.
func lock(name string) bool {
	os.MkdirAll(stateDir+"/del", 0o755)
	f, err := os.OpenFile(stateDir+"/del/"+name, os.O_CREATE|os.O_EXCL|os.O_WRONLY, 0o644)
	if err != nil {
		return false
	}
	f.Close()
	return true
}

func opUngoal() int {
	goals := readLines(stateDir + "/goals")
	if len(goals) == 0 {
		fmt.Println("no goal to delete yet")
		return 0
	}
	r := rng()
	start := r.IntN(len(goals))
	for k := 0; k < len(goals); k++ {
		f := strings.Fields(goals[(start+k)%len(goals)])
		if len(f) != 2 || f[1] == "0" || !lock(f[0]) {
			continue
		}
		id := "d." + f[0]
		appendLine(os.Getenv("HYDO_OUTCOMES"), id+" unknown")
		a := plugins("DELETE", "/goals/"+f[1], nil, 15*time.Second)
		oc := outcome(a)
		if oc == "ack" {
			appendLine(os.Getenv("HYDO_ACKED"), id)
		}
		appendLine(os.Getenv("HYDO_OUTCOMES"), id+" "+oc)
		if oc != "ack" {
			fmt.Printf("%s %s: %s\n", id, oc, a)
			return 1
		}
		return 0
	}
	fmt.Println("every goal is taken")
	return 0
}

func lastOutcomes() map[string]string {
	m := map[string]string{}
	for _, l := range readLines(os.Getenv("HYDO_OUTCOMES")) {
		f := strings.Fields(l)
		if len(f) == 2 {
			m[f[0]] = f[1]
		}
	}
	return m
}

type fault struct {
	kind, target string
	boot         int
	up           int64
}

func faults() []fault {
	var out []fault
	for _, l := range readLines(os.Getenv("HYDO_FAULTS")) {
		f := strings.Fields(l)
		if len(f) < 2 {
			continue
		}
		ft := fault{kind: f[0], target: f[1], boot: 1}
		for _, kv := range f[2:] {
			k, v, _ := strings.Cut(kv, "=")
			switch k {
			case "boot":
				ft.boot = atoiDef(v, 1)
			case "up_before_ms":
				ft.up, _ = strconv.ParseInt(v, 10, 64)
			}
		}
		out = append(out, ft)
	}
	return out
}

// exempt says whether an acknowledged event may be lost: Plausible keeps the last 5 s of events
// in memory, so a kill or a power loss of Plausible, or a power cut, may lose the events
// acknowledged in the 7 s before it; ClickHouse does not sync its parts, so its power loss or a
// power cut may lose the events of the 40 s before it.
func exempt(b int, up int64, fs []fault) string {
	for _, f := range fs {
		if f.boot != b {
			continue
		}
		win := int64(0)
		switch {
		case f.kind == "cut", f.kind == "power-loss" && f.target == "events":
			win = 40000
		case (f.kind == "kill" || f.kind == "power-loss") && f.target == "plausible":
			win = 7000
		}
		if win > 0 && up <= f.up+500 && up >= f.up-win {
			return f.kind + " " + f.target
		}
	}
	return ""
}

func cmdCounted() int {
	stats, err := pageCounts()
	if err != nil {
		fmt.Println(err)
		return 2
	}
	oc := lastOutcomes()
	acks := map[string][2]int64{}
	for _, l := range readLines(stateDir + "/acks") {
		f := strings.Fields(l)
		if len(f) == 3 {
			b, _ := strconv.ParseInt(f[1], 10, 64)
			u, _ := strconv.ParseInt(f[2], 10, 64)
			acks[f[0]] = [2]int64{b, u}
		}
	}
	fs := faults()
	var lost, twice, refused, phantom, exempted []string
	nAck := 0
	ids := make([]string, 0, len(oc))
	for id := range oc {
		if strings.HasPrefix(id, "e") {
			ids = append(ids, id)
		}
	}
	sort.Strings(ids)
	for _, id := range ids {
		c := stats["/e/"+id[1:]]
		switch oc[id] {
		case "ack":
			nAck++
			if c == 0 {
				a, ok := acks[id]
				if why := exempt(int(a[0]), a[1], fs); ok && why != "" {
					exempted = append(exempted, id+"("+why+")")
				} else {
					lost = append(lost, fmt.Sprintf("%s(up %d boot %d)", id, a[1], a[0]))
				}
			}
		case "failed":
			if c > 0 {
				refused = append(refused, id)
			}
		}
		if c > 1 {
			twice = append(twice, fmt.Sprintf("%s=%d", id, c))
		}
	}
	for p, c := range stats {
		if strings.HasPrefix(p, "/e/") {
			if _, ok := oc["e"+p[3:]]; !ok {
				phantom = append(phantom, fmt.Sprintf("%s=%d", p, c))
			}
		}
	}
	sort.Strings(phantom)
	if len(exempted) > 0 {
		fmt.Printf("exempt (a crash of Plausible or a power cut): %d: %s\n", len(exempted), short(exempted))
	}
	if len(lost)+len(twice)+len(refused)+len(phantom) == 0 {
		fmt.Printf("all %d acknowledged events counted once\n", nAck)
		return 0
	}
	if ch, err := chCounts(); err == nil {
		var rows []string
		for _, id := range append(append([]string{}, firstIDs(lost)...), firstIDs(twice)...) {
			rows = append(rows, fmt.Sprintf("%s=%d", id, ch["/e/"+id[1:]]))
		}
		fmt.Printf("clickhouse rows: %s\n", short(rows))
	}
	for _, l := range readLines(os.Getenv("HYDO_FAULTS")) {
		fmt.Println("fault: " + l)
	}
	fmt.Printf("lost: %s\ncounted more than once: %s\nrefused but counted: %s\nnever sent but counted: %s\n", short(lost), short(twice), short(refused), short(phantom))
	fmt.Printf("lost %d of %d acknowledged events, %d counted more than once, %d refused but counted, %d never sent\n", len(lost), nAck, len(twice), len(refused), len(phantom))
	return 1
}

func firstIDs(xs []string) []string {
	var out []string
	for _, x := range xs {
		if i := strings.IndexAny(x, "(="); i > 0 {
			x = x[:i]
		}
		out = append(out, x)
		if len(out) == 10 {
			break
		}
	}
	return out
}

func short(xs []string) string {
	if len(xs) > 40 {
		return strings.Join(xs[:40], " ") + fmt.Sprintf(" ... (%d)", len(xs))
	}
	return strings.Join(xs, " ")
}

func listGoals() (map[string]bool, error) {
	out := map[string]bool{}
	after := ""
	for page := 0; page < 50; page++ {
		p := "/goals?limit=100"
		if after != "" {
			p += "&after=" + after
		}
		a := plugins("GET", p, nil, 15*time.Second)
		if a.err != nil || a.code != 200 {
			return nil, fmt.Errorf("goals: %s", a)
		}
		var res struct {
			Goals []struct {
				Goal struct {
					EventName string `json:"event_name"`
				} `json:"goal"`
			} `json:"goals"`
			Meta struct {
				Pagination struct {
					After *string `json:"after"`
				} `json:"pagination"`
			} `json:"meta"`
		}
		if err := json.Unmarshal(a.body, &res); err != nil {
			return nil, err
		}
		for _, g := range res.Goals {
			out[g.Goal.EventName] = true
		}
		if res.Meta.Pagination.After == nil || *res.Meta.Pagination.After == "" || len(res.Goals) == 0 {
			return out, nil
		}
		after = *res.Meta.Pagination.After
	}
	return out, nil
}

func cmdGoals() int {
	have, err := listGoals()
	if err != nil {
		fmt.Println(err)
		return 2
	}
	oc := lastOutcomes()
	var lost, back, refused []string
	n := 0
	for id, o := range oc {
		if !strings.HasPrefix(id, "g.") {
			continue
		}
		name := id[2:]
		d, deleted := oc["d."+name]
		switch {
		case o == "failed":
			if have[name] {
				refused = append(refused, name)
			}
		case o == "ack" && !deleted:
			n++
			if !have[name] {
				lost = append(lost, name)
			}
		case o == "ack" && d == "ack":
			n++
			if have[name] {
				back = append(back, name)
			}
		}
	}
	sort.Strings(lost)
	sort.Strings(back)
	if len(lost)+len(back)+len(refused) == 0 {
		fmt.Printf("all %d acknowledged goal changes hold\n", n)
		return 0
	}
	fmt.Printf("lost: %s\ndeleted but back: %s\nrefused but there: %s\n", short(lost), short(back), short(refused))
	fmt.Printf("%d acknowledged goals lost, %d acknowledged deletions undone, %d refused goals there\n", len(lost), len(back), len(refused))
	return 1
}

// serves sends one new event and waits for its count: each try uses a new page.
func cmdServes() int {
	id := fmt.Sprintf("/s/%d", uptimeMs())
	prev := readLines(stateDir + "/serves")
	if len(prev) > 0 {
		if stats, err := pageCounts(); err == nil {
			for _, p := range prev {
				if stats[p] > 0 {
					fmt.Printf("%s counted\n", p)
					return 0
				}
			}
		}
	}
	a := sendEvent(id, "10.250.0.1", 10*time.Second)
	if a.err == nil && a.code == 202 && a.dropped == "" {
		appendLine(stateDir+"/serves", id)
	}
	fmt.Printf("sent %s: %s\n", id, a)
	return 1
}

func cmdStats() int {
	s, err := pageCounts()
	fmt.Printf("stats api: %d pages err=%v\n", len(s), err)
	c, err := chCounts()
	fmt.Printf("clickhouse: %d pages err=%v\n", len(c), err)
	keys := map[string]bool{}
	for k := range s {
		keys[k] = true
	}
	for k := range c {
		keys[k] = true
	}
	var ks []string
	for k := range keys {
		ks = append(ks, k)
	}
	sort.Strings(ks)
	for _, k := range ks {
		fmt.Printf("%s %d %d\n", k, s[k], c[k])
	}
	return 0
}

func main() {
	if len(os.Args) < 2 {
		fmt.Fprintln(os.Stderr, "usage: pac ready|init|op <kind>|check <name>|stats")
		os.Exit(2)
	}
	rc := 2
	switch os.Args[1] {
	case "ready":
		rc = cmdReady()
	case "init":
		rc = cmdInit()
	case "stats":
		rc = cmdStats()
	case "op":
		if len(os.Args) > 2 {
			switch os.Args[2] {
			case "event":
				rc = opEvent()
			case "goal":
				rc = opGoal()
			case "ungoal":
				rc = opUngoal()
			}
		}
	case "check":
		if len(os.Args) > 2 {
			switch os.Args[2] {
			case "counted":
				rc = cmdCounted()
			case "goals":
				rc = cmdGoals()
			case "serves":
				rc = cmdServes()
			}
		}
	}
	os.Exit(rc)
}
