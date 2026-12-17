// wmc is the test client of the Windmill example: the workload's jobs, the read-back and the
// checks. It speaks Windmill's REST API as a script of a Windmill user does: it signs in as the
// first superadmin, saves one bash script, and runs it with POST /api/w/admins/jobs/run/p/<path>.
// The script writes a line to a folder of the data disk that the worker mounts, at its start
// and at its end, so the client counts how often each job ran.
//
//	wmc ready               Windmill answers GET /api/version
//	wmc init                the sign-in token and the script u/admin/hydo_run
//	wmc op job              one to three jobs of the script, each waited for (the composer's
//	                        HYDO_*)
//	wmc readback            the final: of the messages check: each job's runs and its end in
//	                        Windmill's record
//	wmc check serves        Windmill runs a job to its end
//
// Keys and values. A job is the register j<n>.<i> (n is the command that queued it, i its
// number there). Its value is v1 when Windmill's record says that it succeeded and the script
// ran to its end once; x when the script never ran to its end; and the item counts each run to
// the end as a copy, so a job that ran to its end twice is a duplicate. The history w (a messages
// check) has one id per job, j.<key>.1.v1.
//
// Outcomes ($HYDO_ACKED, $HYDO_OUTCOMES "<id> ack|failed|unknown"): a 201 answer with the job's
// id acknowledges that Windmill queued it; a 4xx answer fails; a closed connection, a timeout
// and a 5xx answer are unknown.
package main

import (
	"bytes"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"os"
	"path/filepath"
	"sort"
	"strconv"
	"strings"
	"time"
)

const (
	host     = "10.89.0.12:8000"
	keyDir   = "/data/wmc"
	runsFile = "/data/vol/hydo_runs/runs" // the worker's /hydo-runs/runs
	ws       = "admins"
	script   = "u/admin/hydo_run"
)

// the script: its key argument, a line at its start and one at its end, each synced
const scriptBody = `key="$1"
echo "start $WM_JOB_ID $key" >> /hydo-runs/runs
sync /hydo-runs/runs
sleep 1
echo "end $WM_JOB_ID $key" >> /hydo-runs/runs
sync /hydo-runs/runs
echo "$key"
`

func conf(name string) string {
	l := readLines(filepath.Join(keyDir, name))
	if len(l) == 0 {
		return ""
	}
	return l[len(l)-1]
}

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

func api(method, path string, body any, timeout time.Duration) answer {
	var rd io.Reader
	if body != nil {
		b, _ := json.Marshal(body)
		rd = bytes.NewReader(b)
	}
	req, err := http.NewRequest(method, "http://"+host+"/api"+path, rd)
	if err != nil {
		return answer{err: err}
	}
	if t := conf("token"); t != "" {
		req.Header.Set("Authorization", "Bearer "+t)
	}
	if body != nil {
		req.Header.Set("Content-Type", "application/json")
	}
	resp, err := (&http.Client{Timeout: timeout}).Do(req)
	if err != nil {
		return answer{err: err}
	}
	defer resp.Body.Close()
	b, err := io.ReadAll(resp.Body)
	return answer{code: resp.StatusCode, body: b, err: err}
}

func ready() int {
	a := api("GET", "/version", nil, 5*time.Second)
	if a.err == nil && a.code == 200 {
		return 0
	}
	return 1
}

func initAll() int {
	os.MkdirAll(keyDir, 0o755)
	if conf("script") != "" {
		fmt.Println("wmc: init: done before")
		return 0
	}
	appendSynced(filepath.Join(keyDir, "seed"), os.Getenv("HYDO_SEED"))
	if conf("token") == "" {
		a := api("POST", "/auth/login", map[string]any{"email": "admin@windmill.dev", "password": "changeme"}, 60*time.Second)
		t := strings.Trim(strings.TrimSpace(string(a.body)), `"`)
		if a.code != 200 || t == "" {
			fmt.Println("wmc: init: login:", a.code, a.err, a.text())
			return 1
		}
		appendSynced(filepath.Join(keyDir, "token"), t)
	}
	a := api("POST", "/w/"+ws+"/scripts/create", map[string]any{
		"path": script, "summary": "hydo", "description": "the job of hydo's workload",
		"content": scriptBody, "language": "bash",
		"schema": map[string]any{
			"$schema": "https://json-schema.org/draft/2020-12/schema", "type": "object",
			"properties": map[string]any{"key": map[string]any{"type": "string"}},
			"required":   []string{"key"},
		},
	}, 60*time.Second)
	if a.code != 201 && a.code != 200 {
		fmt.Println("wmc: init: script:", a.code, a.err, a.text())
		return 1
	}
	// the script can run once Windmill has its lock (a dependency job, quick for bash)
	until := time.Now().Add(240 * time.Second)
	for {
		g := api("GET", "/w/"+ws+"/scripts/get/p/"+script, nil, 30*time.Second)
		if g.code == 200 {
			if _, ok := g.obj()["lock"]; ok || g.obj()["lock_error_logs"] == nil {
				break
			}
		}
		if time.Now().After(until) {
			fmt.Println("wmc: init: the script is not deployed after 240 s:", g.code, g.text())
			return 1
		}
		time.Sleep(2 * time.Second)
	}
	appendSynced(filepath.Join(keyDir, "script"), script)
	fmt.Println("wmc: init: signed in, the script", script, "saved")
	return 0
}

// ---- the workload ----

// jobState reads Windmill's record of a job: "completed" with success, "failed", "queued"
// (queued or running), "none" (404), or "" when Windmill did not answer.
func jobState(id string, timeout time.Duration) string {
	a := api("GET", "/w/"+ws+"/jobs_u/get/"+id, nil, timeout)
	switch {
	case a.err != nil || a.code >= 500:
		return ""
	case a.code == 404:
		return "none"
	case a.code != 200:
		return ""
	}
	m := a.obj()
	switch m["type"] {
	case "CompletedJob":
		if s, _ := m["success"].(bool); s {
			return "completed"
		}
		return "failed"
	case "QueuedJob":
		return "queued"
	}
	return ""
}

func opJob() int {
	r := rng()
	n := 1 + r.IntN(3)
	for i := 1; i <= n; i++ {
		key := fmt.Sprintf("j%d.%d", cmdID(), i)
		// a key may not hold a dot in the history id: j<n>x<i>
		key = strings.Replace(key, ".", "x", 1)
		o := op{"j", key, 1, "v1"}
		begin(o)
		a := api("POST", "/w/"+ws+"/jobs/run/p/"+script, map[string]any{"key": key}, 60*time.Second)
		oc, why := a.outcome()
		id := strings.Trim(strings.TrimSpace(string(a.body)), `"`)
		if oc == "ack" && len(id) < 30 {
			oc, why = "unknown", "a 2xx answer without a job id: "+a.text()
		}
		if oc == "ack" {
			appendSynced(filepath.Join(keyDir, "ids"), key+" "+id)
		}
		finish(o, oc, id, why)
		if oc != "ack" {
			return 0
		}
		// wait for its end (it takes about a second), as a user that waits for the result does
		until := time.Now().Add(60 * time.Second)
		for time.Now().Before(until) {
			if s := jobState(id, 20*time.Second); s == "completed" || s == "failed" {
				break
			}
			time.Sleep(500 * time.Millisecond)
		}
		time.Sleep(time.Duration(100+r.IntN(400)) * time.Millisecond)
	}
	return 0
}

// ---- the read-back ----

// runs counts the starts and the ends of each job id in the worker's file.
func runs() (map[string]int, map[string]int) {
	starts, ends := map[string]int{}, map[string]int{}
	for _, l := range readLines(runsFile) {
		f := strings.Fields(l)
		if len(f) < 2 {
			continue
		}
		switch f[0] {
		case "start":
			starts[f[1]]++
		case "end":
			ends[f[1]]++
		}
	}
	return starts, ends
}

func jobIDs() map[string]string {
	out := map[string]string{}
	for _, l := range readLines(filepath.Join(keyDir, "ids")) {
		if f := strings.Fields(l); len(f) == 2 {
			out[f[0]] = f[1]
		}
	}
	return out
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

func readBack() int {
	by, oc := opsByKey()
	if !waitServing(time.Now().Add(300 * time.Second)) {
		fmt.Println("no read-back: Windmill did not answer within 300 s of the heal")
		return 0
	}
	ids := jobIDs()
	// the queue drains: every acknowledged job ends within 300 s of the heal, or it never runs
	until := time.Now().Add(300 * time.Second)
	state := map[string]string{}
	for {
		pending := 0
		for k, id := range ids {
			if s := state[k]; s == "completed" || s == "failed" || s == "none" {
				continue
			}
			s := jobState(id, 20*time.Second)
			state[k] = s
			if s != "completed" && s != "failed" && s != "none" {
				pending++
			}
		}
		if pending == 0 || time.Now().After(until) {
			break
		}
		time.Sleep(3 * time.Second)
	}
	starts, ends := runs()
	var keys []string
	for k := range by {
		keys = append(keys, k)
	}
	sort.Strings(keys)
	var hids, items []string
	odd := 0
	for _, k := range keys {
		id := ids[k]
		v, copies := "x", 0
		if id != "" {
			copies = ends[id]
			switch {
			case copies == 1 && state[k] == "completed":
				v = "v1"
			case copies > 1:
				v = fmt.Sprintf("dup%d", copies)
				if odd++; odd <= 12 {
					fmt.Printf("%s: job %s ran to its end %d times (%d starts), Windmill's record: %s\n", k, id, copies, starts[id], state[k])
				}
			case copies == 1:
				v = "end-" + state[k]
				if odd++; odd <= 12 {
					fmt.Printf("%s: job %s ran to its end, but Windmill's record says %q\n", k, id, state[k])
				}
			default:
				if odd++; odd <= 12 {
					fmt.Printf("%s: job %s never ran to its end (%d starts), Windmill's record: %q\n", k, id, starts[id], state[k])
				}
			}
		}
		i, it, o := statusItems(k, by[k], oc, v, copies)
		hids, items = append(hids, i...), append(items, it...)
		if o != "" {
			if odd++; odd <= 12 {
				fmt.Println(o)
			}
		}
	}
	writeStatus(hids, items)
	fmt.Printf("read back %d jobs (%d runs started, %d ended in the worker's file)\n", len(items), len(starts), len(ends))
	return 0
}

func checkServes() int {
	key := fmt.Sprintf("serves%d", time.Now().UnixNano()%1000000)
	a := api("POST", "/w/"+ws+"/jobs/run/p/"+script, map[string]any{"key": key}, 30*time.Second)
	id := strings.Trim(strings.TrimSpace(string(a.body)), `"`)
	if a.code != 201 || id == "" {
		fmt.Println("wmc: check serves: run:", a.code, a.err, a.text())
		return 1
	}
	until := time.Now().Add(120 * time.Second)
	for time.Now().Before(until) {
		if s := jobState(id, 20*time.Second); s == "completed" {
			return 0
		} else if s == "failed" {
			fmt.Println("wmc: check serves: the job failed")
			return 1
		}
		time.Sleep(time.Second)
	}
	fmt.Println("wmc: check serves: the job did not end within 120 s")
	return 1
}

func main() {
	if len(os.Args) < 2 {
		fmt.Fprintln(os.Stderr, "usage: wmc ready|init|op job|readback|check serves")
		os.Exit(2)
	}
	var rc int
	switch strings.Join(os.Args[1:], " ") {
	case "ready":
		rc = ready()
	case "init":
		rc = initAll()
	case "op job":
		rc = opJob()
	case "readback":
		rc = readBack()
	case "check serves":
		rc = checkServes()
	default:
		rc = 2
	}
	_ = strconv.Itoa
	os.Exit(rc)
}
