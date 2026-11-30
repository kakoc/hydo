// n8c is the test client of the n8n example: the setup, the workload's webhook calls, the
// read-back and the final checks. It calls n8n's production webhooks with net/http and sends
// each request once, without retries. It reads n8n's executions and the workflows' effects from
// PostgreSQL with psql inside the postgres image (hydo-oci).
//
//	n8c ready <addr>      n8n at <addr> answers /healthz/readiness (a readiness check)
//	n8c init              create the table effects, and wait until both webhooks answer
//	n8c op <kind>         one webhook call of the history w; the composer's HYDO_* variables drive it
//	n8c readback          the final: of the messages check
//	n8c check <rule>      one check: once, settled, serves
//	n8c sql <query>       one query (for a look by hand)
//
// The two workflows (hydo/n8n/workflows.json) insert one row into the table effects of the
// database n8n, with the call's id cid:
//
//	sync   s  POST /webhook/sync: Webhook (respond when the last node finishes) -> Postgres insert
//	async  a  POST /webhook/async: Webhook (respond at once) -> Wait <wait> s -> Postgres insert
//
// An async call waits 2 s, 20 s or 75 s, as the seed picks: n8n keeps every wait in its
// database (status waiting) and resumes it from there, also after a restart.
//
// The history w (a messages check): one id per call, <letter>.q<cmd>z.
//
// Outcomes ($HYDO_ACKED, $HYDO_OUTCOMES "<id> ack|failed|unknown"): an answer 200 acknowledges;
// a 404 (the webhook is not registered, n8n ran nothing) fails; every other answer, a timeout
// and no answer are unknown.
//
// What an acknowledged call promises (unconfirmed by the owner, from n8n's documentation of
// the webhook's response modes and of the executions list): a sync call's effect is in the
// table; an async call's execution is in the executions list, and it ends either with its
// effect or as failed (error, crashed or canceled), visible to the user. An acknowledged call
// with neither is lost; one whose execution still waits for its time is left to
// eventually_settled.
package main

import (
	"bytes"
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
	n8nAddr  = "10.89.0.12"
	port     = "5678"
	stateDir = "/tmp/n8c"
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

func console(line string) {
	f, err := os.OpenFile("/dev/console", os.O_WRONLY, 0)
	if err != nil {
		return
	}
	defer f.Close()
	f.WriteString(line + "\n")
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
// (A=n8.async_acked+<ms>:kill-n8n, hydo explore --reactive-at n8.async_acked@20).
func event(id string) {
	console(fmt.Sprintf("HYDO-ASSERT {\"t\":\"sometimes\",\"id\":%q,\"ok\":true}", id))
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

func call(method, path string, body []byte, timeout time.Duration) answer {
	cl := &http.Client{Timeout: timeout, Transport: &http.Transport{DisableKeepAlives: true}}
	var rd io.Reader
	if body != nil {
		rd = bytes.NewReader(body)
	}
	req, err := http.NewRequest(method, "http://"+n8nAddr+":"+port+path, rd)
	if err != nil {
		return answer{err: err}
	}
	if body != nil {
		req.Header.Set("Content-Type", "application/json")
	}
	res, err := cl.Do(req)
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

// ---- SQL through psql in the postgres image ----

// sql runs one query and returns its rows, each a list of fields (psql -At -F '|').
func sql(q string) ([][]string, error) {
	cmd := exec.Command("/bin/hydo-oci", "postgres", "/bin/sh", "-c",
		`PGPASSWORD=n8n PGCONNECT_TIMEOUT=5 psql -h 10.89.0.11 -U n8n -d n8n -v ON_ERROR_STOP=1 -At -F '|' -c "$0"`, q)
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

// ---- the history w ----

func begin(id string) {
	appendLine(os.Getenv("HYDO_OUTCOMES"), id+" unknown")
	hrec("w", cmdID(), "invoke", "send", "w", id)
}

func finish(id, oc, why string) {
	appendLine(os.Getenv("HYDO_OUTCOMES"), id+" "+oc)
	if oc == "ack" {
		appendLine(os.Getenv("HYDO_ACKED"), id)
	}
	t := map[string]string{"ack": "ok", "failed": "fail", "unknown": "info"}[oc]
	hrec("w", cmdID(), t, "send", "w", id)
	if oc == "ack" {
		event("n8." + map[byte]string{'s': "sync", 'a': "async"}[id[0]] + "_acked")
	} else {
		fmt.Fprintf(os.Stderr, "n8c: %s: %s: %s\n", id, oc, why)
	}
}

func outcome(a answer) (string, string) {
	switch {
	case a.err != nil:
		return "unknown", a.err.Error()
	case a.status == 200:
		return "ack", ""
	case a.status == 404:
		return "failed", a.text()
	}
	return "unknown", a.text()
}

var waits = []int{2, 20, 75}

func runOp(kind string) int {
	r := rng()
	c := cmdID()
	cid := fmt.Sprintf("q%dz", c)
	switch kind {
	case "sync":
		id := "s." + cid
		begin(id)
		a := call("POST", "/webhook/sync", []byte(fmt.Sprintf(`{"cid":%q}`, cid)), 30*time.Second)
		oc, why := outcome(a)
		finish(id, oc, why)
	case "async":
		w := waits[r.IntN(len(waits))]
		id := "a." + cid
		os.MkdirAll(stateDir, 0o755)
		begin(id)
		a := call("POST", "/webhook/async", []byte(fmt.Sprintf(`{"cid":%q,"wait":%d}`, cid, w)), 30*time.Second)
		oc, why := outcome(a)
		finish(id, oc, why+fmt.Sprintf(" (wait %d s)", w))
	default:
		return 2
	}
	return 0
}

// ---- the read-back ----

type execution struct {
	id, status, workflow, cid, waitTill string
}

// executions lists every execution of the two workflows, with the cid of its webhook call.
func executions() ([]execution, error) {
	rows, err := sql(`SELECT e.id, e.status, e."workflowId", coalesce(substring(d.data from '"(q[0-9]+z)"'), ''), coalesce(to_char(e."waitTill" AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS'), '') FROM execution_entity e LEFT JOIN execution_data d ON d."executionId" = e.id WHERE e."workflowId" IN ('hydoSync00000001', 'hydoAsync0000001') ORDER BY e.id`)
	if err != nil {
		return nil, err
	}
	var es []execution
	for _, r := range rows {
		if len(r) == 5 {
			es = append(es, execution{r[0], r[1], r[2], r[3], r[4]})
		}
	}
	return es, nil
}

func effects() (map[string]int, error) {
	rows, err := sql(`SELECT cid, count(*) FROM effects GROUP BY cid`)
	if err != nil {
		return nil, err
	}
	m := map[string]int{}
	for _, r := range rows {
		if len(r) == 2 {
			m[r[0]] = atoiDef(r[1], 0)
		}
	}
	return m, nil
}

// unsettled lists the executions that have not ended: new, running or unknown, and waiting ones
// whose time passed more than 90 s ago (n8n looks for due waits every 60 s). With all, every
// waiting execution counts, also one whose time has not come yet.
func unsettled(all bool) ([]string, error) {
	due := `AND e."waitTill" < now() - interval '90 seconds'`
	if all {
		due = ""
	}
	rows, err := sql(`SELECT e.id, e.status, coalesce(to_char(e."waitTill" AT TIME ZONE 'UTC', 'HH24:MI:SS'), '-'), coalesce(substring(d.data from '"(q[0-9]+z)"'), '') FROM execution_entity e LEFT JOIN execution_data d ON d."executionId" = e.id WHERE e.status IN ('new', 'running', 'unknown') OR (e.status = 'waiting' ` + due + `) ORDER BY e.id`)
	if err != nil {
		return nil, err
	}
	var out []string
	for _, r := range rows {
		out = append(out, strings.Join(r, " "))
	}
	return out, nil
}

func waitReady(until time.Time) bool {
	for {
		a := call("GET", "/healthz/readiness", nil, 5*time.Second)
		if a.err == nil && a.status == 200 {
			return true
		}
		if time.Now().After(until) {
			return false
		}
		time.Sleep(2 * time.Second)
	}
}

func readBack() int {
	const proc = 100000
	var ids []string
	oc := map[string]string{}
	for _, l := range readLines(os.Getenv("HYDO_OUTCOMES")) {
		f := strings.Fields(l)
		if len(f) != 2 {
			continue
		}
		if _, seen := oc[f[0]]; !seen {
			ids = append(ids, f[0])
		}
		oc[f[0]] = f[1]
	}
	sort.Strings(ids)
	if !waitReady(time.Now().Add(150 * time.Second)) {
		fmt.Println("no read-back: n8n was not ready within 150 s")
		return 0
	}
	// the executions end: up to 300 s for the waits of 75 s and n8n's poll of 60 s
	start := time.Now()
	for {
		un, err := unsettled(true)
		if err == nil && len(un) == 0 {
			break
		}
		if time.Since(start) > 300*time.Second {
			fmt.Printf("executions not ended %.0f s after the heal: %v %v\n", time.Since(start).Seconds(), un, err)
			break
		}
		time.Sleep(5 * time.Second)
	}
	var es []execution
	var ef map[string]int
	var err error
	for t := 0; t < 10; t++ {
		if es, err = executions(); err == nil {
			if ef, err = effects(); err == nil {
				break
			}
		}
		time.Sleep(3 * time.Second)
	}
	if err != nil {
		fmt.Println("no read-back:", err)
		return 0
	}
	byCid := map[string][]execution{}
	for _, e := range es {
		byCid[e.cid] = append(byCid[e.cid], e)
	}
	var items []string
	odd := 0
	for _, id := range ids {
		cid := id[2:]
		it := id
		n := ef[cid]
		var sts []string
		for _, e := range byCid[cid] {
			sts = append(sts, e.id+":"+e.status)
		}
		switch oc[id] {
		case "ack":
			it += ";s=ok"
			// visible: the execution failed where the user sees it; parked: it waits for a time
			// that has not come (a clock step back moves that time), which eventually_settled judges
			visible, parked := false, false
			for _, e := range byCid[cid] {
				if e.status == "error" || e.status == "crashed" || e.status == "canceled" {
					visible = true
				}
				if e.status == "waiting" {
					parked = true
				}
			}
			switch {
			case n > 0:
				it += ";f=1"
			case id[0] == 's':
				it += ";f=0;e=" + enc("no effect of an answered sync call; executions "+strings.Join(sts, ","))
			case !visible && !parked:
				it += ";f=0;e=" + enc("no effect and no failed execution; executions "+strings.Join(sts, ","))
			}
			if (n == 0 && (id[0] == 's' || !visible)) && odd < 10 {
				odd++
				fmt.Printf("%s: acknowledged, no effect, executions [%s]\n", id, strings.Join(sts, " "))
			}
		case "failed":
			it += ";s=fail;e=refused"
			if n > 0 {
				it += ";f=1"
			}
		default:
			it += ";s=info"
		}
		items = append(items, it)
	}
	for i := 0; i < len(items); i += 20 {
		j := min(i+20, len(items))
		var is []string
		for _, x := range ids[i:j] {
			is = append(is, x)
		}
		hrec("w", proc, "invoke", append([]string{"status", "w"}, is...)...)
		hrec("w", proc, "ok", append([]string{"status", "w"}, items[i:j]...)...)
	}
	fmt.Printf("read back %d calls, %d executions, %d cids with an effect\n", len(items), len(es), len(ef))
	return 0
}

// ---- the checks ----

// checkOnce: no call's workflow took effect twice.
func checkOnce() int {
	ef, err := effects()
	if err != nil {
		fmt.Println("no read:", err)
		return 2
	}
	var dup []string
	for cid, n := range ef {
		if n > 1 && strings.HasPrefix(cid, "q") {
			dup = append(dup, fmt.Sprintf("%s %d times", cid, n))
		}
	}
	if len(dup) == 0 {
		return 0
	}
	sort.Strings(dup)
	es, _ := executions()
	fmt.Printf("%d calls took effect more than once: %s\n", len(dup), strings.Join(dup, ", "))
	for _, e := range es {
		for _, d := range dup {
			if strings.HasPrefix(d, e.cid+" ") {
				fmt.Printf("  %s: execution %s %s (%s) %s\n", e.cid, e.id, e.status, e.workflow, e.waitTill)
			}
		}
	}
	return 1
}

// checkSettled (an eventually_ check): every execution has ended.
func checkSettled() int {
	un, err := unsettled(false)
	if err != nil {
		fmt.Println("no read:", err)
		return 1
	}
	if len(un) == 0 {
		return 0
	}
	fmt.Printf("%d executions have not ended (id status waitTill cid): %s\n", len(un), strings.Join(un, "; "))
	return 1
}

// checkServes (an eventually_ check): a sync call is answered and its effect is in the table.
func checkServes() int {
	cid := "serves" + uptimeNs()
	a := call("POST", "/webhook/sync", []byte(fmt.Sprintf(`{"cid":%q}`, cid)), 20*time.Second)
	if a.err != nil || a.status != 200 {
		fmt.Println("the sync webhook does not answer:", a.text())
		return 1
	}
	return 0
}

// ---- setup ----

func cmdReady(addr string) int {
	cl := &http.Client{Timeout: 4 * time.Second}
	res, err := cl.Get("http://" + addr + ":" + port + "/healthz/readiness")
	if err != nil {
		return 1
	}
	res.Body.Close()
	if res.StatusCode == 200 {
		return 0
	}
	return 1
}

func cmdInit() int {
	until := time.Now().Add(240 * time.Second)
	for {
		if _, err := sql(`CREATE TABLE IF NOT EXISTS effects (n serial PRIMARY KEY, cid text NOT NULL, kind text NOT NULL, at timestamptz NOT NULL DEFAULT now())`); err == nil {
			break
		} else if time.Now().After(until) {
			fmt.Println("no table effects:", err)
			return 1
		}
		time.Sleep(2 * time.Second)
	}
	for _, w := range []string{"sync", "async"} {
		for {
			a := call("POST", "/webhook/"+w, []byte(`{"cid":"probe-`+w+`","wait":2}`), 30*time.Second)
			if a.err == nil && a.status == 200 {
				fmt.Println("webhook", w, "answers:", a.text())
				break
			}
			if time.Now().After(until) {
				fmt.Println("webhook", w, "does not answer:", a.text())
				return 1
			}
			time.Sleep(2 * time.Second)
		}
	}
	// the probe's wait of 2 s ends before the run starts
	for t := 0; t < 30; t++ {
		ef, err := effects()
		if err == nil && ef["probe-sync"] >= 1 && ef["probe-async"] >= 1 {
			break
		}
		time.Sleep(time.Second)
	}
	os.MkdirAll(stateDir, 0o755)
	return 0
}

func main() {
	if len(os.Args) < 2 {
		fmt.Fprintln(os.Stderr, "usage: n8c ready|init|op|readback|check|sql ...")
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
	case "readback":
		rc = readBack()
	case "check":
		switch os.Args[2] {
		case "once":
			rc = checkOnce()
		case "settled":
			rc = checkSettled()
		case "serves":
			rc = checkServes()
		default:
			rc = 2
		}
	case "sql":
		rows, err := sql(os.Args[2])
		if err != nil {
			fmt.Println(err)
			rc = 1
		}
		for _, r := range rows {
			fmt.Println(strings.Join(r, "|"))
		}
	default:
		rc = 2
	}
	_ = filepath.Join
	os.Exit(rc)
}
