// svc: the test client of the Svix example, for hydo's workload. It talks to svix-server's REST
// API as Svix's own SDKs do (a JWT of the organization, an idempotency-key header on every POST,
// and retries of 5xx answers and network errors with the same key), runs the webhook receiver,
// and records every message as a HYDO-HIST record of the messages history "hooks".
//
//	svc token          print an organization token (HS256, as `svix-server jwt generate`)
//	svc init           make the application and the endpoint, send one trial message, wait for it
//	svc send <id>      create one message with eventId <id>; its payload carries <id>
//	svc rcv            the webhook receiver: a service that appends each delivery to its log
//	svc drain          wait for the deliveries, then record what the receiver got and read back
//	                   each acknowledged message's attempts
//	svc ready          exit 0 when svix-server answers its health check
package main

import (
	"bytes"
	"crypto/hmac"
	"crypto/sha256"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"os"
	"sort"
	"strings"
	"sync"
	"time"
)

var (
	api      = envDef("SVC_API", "http://10.89.0.11:8071")
	hookURL  = envDef("SVC_HOOK", "http://10.89.0.15:8000/hook")
	secret   = envDef("SVC_JWT_SECRET", "hydo-svix-jwt-secret-0123456789abcdef")
	dir      = envDef("SVC_DIR", "/data/svc")
	rcvLog   = envDef("SVC_RCV_LOG", "/data/vol/rcv-data/deliveries")
	journal  = dir + "/outcomes"
	appUID   = "hydo"
	hist     = "hooks"
	channel  = "hooks"
	orgID    = "org_23rb8YdGqMT0qIzpgGwdXfHirMu"
	httpc    = &http.Client{Timeout: 5 * time.Second}
	// One SDK call: the first try and its 2 retries (50 ms, 100 ms) with one idempotency key, as
	// the JavaScript SDK's sendWithRetry does. The application calls again with a new key after
	// 1, 2 and 4 s (a new SDK call makes a new key).
	attempts = []time.Duration{0, 50 * time.Millisecond, 100 * time.Millisecond, time.Second, 50 * time.Millisecond, 100 * time.Millisecond, 2 * time.Second, 50 * time.Millisecond, 100 * time.Millisecond, 4 * time.Second, 50 * time.Millisecond, 100 * time.Millisecond}
)

func main() {
	if len(os.Args) < 2 {
		fmt.Fprintln(os.Stderr, "usage: svc token | init | send <id> | rcv | drain | ready")
		os.Exit(2)
	}
	switch os.Args[1] {
	case "token":
		fmt.Println(token())
	case "init":
		os.Exit(initApp())
	case "send":
		os.Exit(send(os.Args[2]))
	case "rcv":
		receiver()
	case "drain":
		os.Exit(drain())
	case "ready":
		r, err := httpc.Get(api + "/api/v1/health/")
		if err != nil || r.StatusCode/100 != 2 {
			fmt.Println("not ready", err)
			os.Exit(1)
		}
	default:
		os.Exit(2)
	}
}

func b64(b []byte) string { return base64.RawURLEncoding.EncodeToString(b) }

// token: an HS256 JWT of the default organization. Its times leave room for clock steps of hydo's
// faults: iat and nbf a year back, exp ten years ahead.
func token() string {
	now := time.Now().Unix()
	h, _ := json.Marshal(map[string]string{"alg": "HS256", "typ": "JWT"})
	c, _ := json.Marshal(map[string]any{"iat": now - 3600, "nbf": now - 365*86400, "exp": now + 10*365*86400, "iss": "svix-server", "sub": orgID})
	s := b64(h) + "." + b64(c)
	m := hmac.New(sha256.New, []byte(secret))
	m.Write([]byte(s))
	return s + "." + b64(m.Sum(nil))
}

// call sends one request; it returns the status (0: no answer) and the body.
func call(method, path string, body any, idem string) (int, []byte, error) {
	var rd io.Reader
	if body != nil {
		b, _ := json.Marshal(body)
		rd = bytes.NewReader(b)
	}
	req, _ := http.NewRequest(method, api+path, rd)
	req.Header.Set("Authorization", "Bearer "+token())
	req.Header.Set("Content-Type", "application/json")
	if idem != "" {
		req.Header.Set("idempotency-key", idem)
	}
	r, err := httpc.Do(req)
	if err != nil {
		return 0, nil, err
	}
	defer r.Body.Close()
	b, _ := io.ReadAll(r.Body)
	return r.StatusCode, b, nil
}

func initApp() int {
	deadline := time.Now().Add(110 * time.Second)
	step := func(what string, f func() (int, []byte, error), okCodes ...int) bool {
		for time.Now().Before(deadline) {
			st, b, err := f()
			for _, c := range okCodes {
				if st == c {
					fmt.Println(what, st)
					return true
				}
			}
			fmt.Println(what, st, err, strings.TrimSpace(string(b)))
			time.Sleep(2 * time.Second)
		}
		return false
	}
	if !step("app", func() (int, []byte, error) {
		return call("POST", "/api/v1/app/", map[string]any{"name": "hydo", "uid": appUID}, "")
	}, 201, 200, 409) {
		return 1
	}
	if !step("endpoint", func() (int, []byte, error) {
		return call("POST", "/api/v1/app/"+appUID+"/endpoint/", map[string]any{"url": hookURL, "uid": "rcv", "description": "hydo receiver"}, "")
	}, 201, 200, 409) {
		return 1
	}
	if !step("trial", func() (int, []byte, error) {
		return call("POST", "/api/v1/app/"+appUID+"/msg/", map[string]any{"eventType": "hydo.event", "eventId": "trial", "payload": map[string]string{"id": "trial"}}, "trial")
	}, 202, 201, 200, 409) {
		return 1
	}
	for time.Now().Before(deadline) {
		if deliveries()["trial"] > 0 {
			fmt.Println("trial delivered")
			return 0
		}
		time.Sleep(time.Second)
	}
	fmt.Println("the trial message did not reach the receiver")
	return 1
}

// send creates one message as the SDKs do: one idempotency key for the call, retries of network
// errors and 5xx answers. A 409 after an earlier attempt without a certain answer means that the
// message with this eventId exists: Svix stored the earlier attempt (hydo guide messages: a
// retry of the same intent answered "already exists" is ok).
func send(id string) int {
	proc := cmdID()
	hrec(hist, proc, "invoke", "send", channel, id)
	appendLine(os.Getenv("HYDO_OUTCOMES"), id+" unknown")
	body := map[string]any{"eventType": "hydo.event", "eventId": id, "payload": map[string]string{"id": id}}
	uncertain := false
	var last string
	start := time.Now()
	for i, wait := range attempts {
		time.Sleep(wait)
		if time.Since(start) > 50*time.Second {
			break // the command's time limit (60 s) is near
		}
		idem := fmt.Sprintf("hydo-%s-call%d", id, i/3)
		st, b, err := call("POST", "/api/v1/app/"+appUID+"/msg/", body, idem)
		switch {
		case st == 202 || st == 201 || st == 200:
			var m struct {
				ID string `json:"id"`
			}
			json.Unmarshal(b, &m)
			hrec(hist, proc, "ok", "send", channel, id+";o="+enc(m.ID))
			record(journal, id, "ack", m.ID)
			event(fmt.Sprintf("svix.send_acked_try%d", min(i, 2)))
			return 0
		case st == 409 && uncertain:
			fmt.Println("send", id, "409 on a retry: the message exists")
			hrec(hist, proc, "ok", "send", channel, id+";o="+enc(id))
			record(journal, id, "ack", id)
			event("svix.send_acked_after_conflict")
			return 0
		case st >= 400 && st < 500 && st != 423 && st != 409:
			last = fmt.Sprintf("%d %s", st, strings.TrimSpace(string(b)))
			hrec(hist, proc, "fail", "send", channel, id)
			record(journal, id, "failed", "")
			fmt.Println("send", id, last)
			return 1
		default:
			uncertain = true
			if err != nil {
				last = err.Error()
			} else {
				last = fmt.Sprintf("%d %s", st, strings.TrimSpace(string(b)))
			}
			fmt.Println("send", id, "try", i, last)
		}
	}
	hrec(hist, proc, "info", "send", channel, id)
	record(journal, id, "unknown", "")
	return 1
}

// receiver: the endpoint. Each delivery is one line "<id> <svix-id> <attempt header>", synced
// before the answer, so that a delivery answered 2xx survives a power cut.
func receiver() {
	os.MkdirAll(dirOf(rcvLog), 0o755)
	var mu sync.Mutex
	http.HandleFunc("/hook", func(w http.ResponseWriter, r *http.Request) {
		b, _ := io.ReadAll(r.Body)
		var p struct {
			ID string `json:"id"`
		}
		json.Unmarshal(b, &p)
		if p.ID == "" {
			p.ID = "-"
		}
		mu.Lock()
		appendSynced(rcvLog, fmt.Sprintf("%s %s %.3f", p.ID, r.Header.Get("svix-id"), uptime()))
		mu.Unlock()
		w.WriteHeader(204)
	})
	http.HandleFunc("/health", func(w http.ResponseWriter, r *http.Request) { w.WriteHeader(200) })
	fmt.Println(http.ListenAndServe(":8000", nil))
	os.Exit(1)
}

func dirOf(p string) string {
	if i := strings.LastIndexByte(p, '/'); i > 0 {
		return p[:i]
	}
	return "."
}

// deliveries counts the receiver's deliveries per id.
func deliveries() map[string]int {
	n := map[string]int{}
	for _, l := range readLines(rcvLog) {
		f := strings.Fields(l)
		if len(f) >= 1 {
			n[f[0]]++
		}
	}
	return n
}

// drain waits until every acknowledged id reached the receiver, or no new delivery came for the
// quiet window; then it records one receive per delivered id and the read-back of each
// acknowledged id: whether Svix has the message and how many attempts it made.
func drain() int {
	const proc = 100000
	hrec(hist, proc, "invoke", "sub", channel, "-", "from=start")
	hrec(hist, proc, "ok", "sub", channel, "-", "from=start")
	ids, oc, sid := outcomes(journal)
	deadline := uptime() + 230
	quiet := 70.0 // above the retry schedule's longest wait before the last tries (SVIX_RETRY_SCHEDULE)
	last, lastN := uptime(), -1
	for uptime() < deadline {
		d := deliveries()
		missing := 0
		total := 0
		for _, id := range ids {
			if oc[id] == "ack" && d[id] == 0 {
				missing++
			}
		}
		for _, c := range d {
			total += c
		}
		if total != lastN {
			lastN, last = total, uptime()
		}
		if missing == 0 && uptime()-last >= 5 {
			break
		}
		if uptime()-last >= quiet {
			break
		}
		time.Sleep(2 * time.Second)
	}
	d := deliveries()
	var got []string
	for id := range d {
		if id != "trial" && id != "-" {
			got = append(got, id)
		}
	}
	sort.Strings(got)
	for _, id := range got {
		for k := 0; k < d[id]; k++ {
			hrec(hist, proc, "invoke", "recv", channel, "-")
			hrec(hist, proc, "ok", "recv", channel, "-", id+";o="+enc(sid[id]))
		}
	}
	hrec(hist, proc, "ok", "drained", channel, "-")
	// The read-back: what Svix holds for each acknowledged id that the receiver never got.
	for _, id := range ids {
		if oc[id] != "ack" || d[id] > 0 {
			continue
		}
		st, b, err := call("GET", "/api/v1/app/"+appUID+"/msg/"+id+"/", nil, "")
		var m struct {
			ID        string `json:"id"`
			Timestamp string `json:"timestamp"`
		}
		json.Unmarshal(b, &m)
		line := fmt.Sprintf("svc: undelivered %s: GET msg %d %v id=%s created=%s", id, st, err, m.ID, m.Timestamp)
		if m.ID != "" {
			st2, b2, _ := call("GET", "/api/v1/app/"+appUID+"/attempt/msg/"+m.ID+"/", nil, "")
			var a struct {
				Data []struct {
					Status       int    `json:"status"`
					ResponseCode int    `json:"responseStatusCode"`
					Timestamp    string `json:"timestamp"`
				} `json:"data"`
			}
			json.Unmarshal(b2, &a)
			line += fmt.Sprintf("; attempts %d (GET %d)", len(a.Data), st2)
			for _, x := range a.Data {
				line += fmt.Sprintf(" [status %d code %d at %s]", x.Status, x.ResponseCode, x.Timestamp)
			}
		}
		fmt.Println(line)
		consoleLine(line)
	}
	return 0
}

func consoleLine(s string) {
	f, err := os.OpenFile("/dev/console", os.O_WRONLY|os.O_APPEND, 0o644)
	if err != nil {
		return
	}
	defer f.Close()
	fmt.Fprintln(f, s)
}
