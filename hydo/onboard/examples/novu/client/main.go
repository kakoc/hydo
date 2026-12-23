// nvc: the test client of the Novu example, for hydo's workload. Every trigger is recorded as a
// send of the history n (channel: the subscriber, group "-"), and the drain reads each
// subscriber's in-app messages at the end through the API.
//
// Commands:
//
//	nvc ready             exit 0 when the API answers its health check
//	nvc init              sign up the first user (its organization and environments), save the
//	                      Development environment's API key, create the workflow hydo (one in-app
//	                      step), retrying for 10 minutes
//	nvc op trigger        one trigger of hydo for one subscriber: POST /v1/events/trigger
//	nvc op bulk           three triggers in one request: POST /v1/events/trigger/bulk
//	nvc probe             a new trigger after the faults, whose in-app message must come in 180 s
//	nvc drain             read every subscriber's in-app messages until they stop changing
package main

import (
	"bytes"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"os"
	"sort"
	"strconv"
	"strings"
	"time"

	"github.com/kakoc/hydo/sdk/go/hydohist"
)

const (
	api      = "http://api:3000"
	keyFile  = "/data/nvc/key"
	email    = "hydo@novu.test"
	password = "Hydo-pass-1234!"
	workflow = "hydo"
)

var (
	subs = []string{"s1", "s2", "s3"}
	hn   = hydohist.New("n")
	cl   = &http.Client{Timeout: 30 * time.Second}
)

func envDef(k, d string) string {
	if v := os.Getenv(k); v != "" {
		return v
	}
	return d
}

func cmdID() int { n, _ := strconv.Atoi(os.Getenv("HYDO_CMD_ID")); return n }

func uptime() float64 {
	b, err := os.ReadFile("/proc/uptime")
	if err != nil {
		return 0
	}
	f, _ := strconv.ParseFloat(strings.Fields(string(b))[0], 64)
	return f
}

func appendLine(path, line string) {
	if path == "" {
		return
	}
	f, err := os.OpenFile(path, os.O_WRONLY|os.O_APPEND|os.O_CREATE, 0o644)
	if err != nil {
		return
	}
	defer f.Close()
	f.WriteString(line + "\n")
}

// event writes an SDK assertion record, the event of a reaction
// (hydo explore --reactive-at novu.trigger_acked@20).
func event(id string) {
	f, err := os.OpenFile("/dev/console", os.O_WRONLY, 0)
	if err != nil {
		return
	}
	defer f.Close()
	fmt.Fprintf(f, "HYDO-ASSERT {\"t\":\"sometimes\",\"id\":%q,\"ok\":true}\n", id)
}

// call sends one request; auth is "ApiKey <key>" or "Bearer <token>" or "".
func call(method, path, auth string, body any) (int, []byte, error) {
	var rd io.Reader
	if body != nil {
		b, _ := json.Marshal(body)
		rd = bytes.NewReader(b)
	}
	req, err := http.NewRequest(method, api+path, rd)
	if err != nil {
		return 0, nil, err
	}
	req.Header.Set("Content-Type", "application/json")
	if auth != "" {
		req.Header.Set("Authorization", auth)
	}
	resp, err := cl.Do(req)
	if err != nil {
		return 0, nil, err
	}
	defer resp.Body.Close()
	b, err := io.ReadAll(resp.Body)
	return resp.StatusCode, b, err
}

func key() string {
	b, err := os.ReadFile(keyFile)
	if err != nil {
		return ""
	}
	return "ApiKey " + strings.TrimSpace(string(b))
}

func ready() int {
	code, _, err := call("GET", "/v1/health-check", "", nil)
	if err != nil || code != 200 {
		return 1
	}
	return 0
}

func initOnce() error {
	if k := key(); k != "" {
		code, b, err := call("GET", "/v2/workflows/"+workflow, k, nil)
		if err == nil && code == 200 {
			return nil
		}
		fmt.Println("init: workflow:", code, err, short(b))
	}
	var tok string
	code, b, err := call("POST", "/v1/auth/register", "", map[string]any{
		"email": email, "password": password, "firstName": "Hydo", "lastName": "Test",
		"organizationName": "hydo",
	})
	if err != nil {
		return err
	}
	if code == 201 || code == 200 {
		var r struct{ Data struct{ Token string } }
		json.Unmarshal(b, &r)
		tok = r.Data.Token
	} else {
		fmt.Println("init: register:", code, short(b))
		code, b, err = call("POST", "/v1/auth/login", "", map[string]any{"email": email, "password": password})
		if err != nil || code/100 != 2 {
			return fmt.Errorf("login: %d %v %s", code, err, short(b))
		}
		var r struct{ Data struct{ Token string } }
		json.Unmarshal(b, &r)
		tok = r.Data.Token
	}
	if tok == "" {
		return errors.New("no token")
	}
	code, b, err = call("GET", "/v1/environments", "Bearer "+tok, nil)
	if err != nil || code != 200 {
		return fmt.Errorf("environments: %d %v %s", code, err, short(b))
	}
	var envs struct {
		Data []struct {
			Name    string
			ApiKeys []struct{ Key string } `json:"apiKeys"`
		}
	}
	json.Unmarshal(b, &envs)
	k := ""
	for _, e := range envs.Data {
		if e.Name == "Development" && len(e.ApiKeys) > 0 {
			k = e.ApiKeys[0].Key
		}
	}
	if k == "" {
		return fmt.Errorf("no API key: %s", short(b))
	}
	os.MkdirAll("/data/nvc", 0o755)
	if err := os.WriteFile(keyFile, []byte(k), 0o600); err != nil {
		return err
	}
	code, b, err = call("POST", "/v2/workflows", "ApiKey "+k, map[string]any{
		"name": "hydo", "workflowId": workflow, "active": true,
		"steps": []any{map[string]any{
			"name": "inbox", "type": "in_app",
			"controlValues": map[string]any{"subject": "hydo {{payload.m}}", "body": "{{payload.m}}"},
		}},
	})
	if err != nil || (code/100 != 2 && code != 409) {
		return fmt.Errorf("workflow: %d %v %s", code, err, short(b))
	}
	fmt.Println("init: workflow", code, short(b))
	return nil
}

func initAll() int {
	t0 := time.Now()
	for time.Since(t0) < 10*time.Minute {
		err := initOnce()
		if err == nil {
			fmt.Println("init: ready")
			return 0
		}
		fmt.Println("init:", err)
		time.Sleep(5 * time.Second)
	}
	return 1
}

func short(b []byte) string {
	s := strings.ReplaceAll(string(b), "\n", " ")
	if len(s) > 300 {
		s = s[:300]
	}
	return s
}

type trig struct {
	Name          string         `json:"name"`
	To            map[string]any `json:"to"`
	Payload       map[string]any `json:"payload"`
	TransactionID string         `json:"transactionId"`
}

func mk(id, sub string) trig {
	return trig{Name: workflow, To: map[string]any{"subscriberId": sub}, Payload: map[string]any{"m": id}, TransactionID: id}
}

// outcome of an answer: ok (2xx with acknowledged), fail (4xx), info (anything else).
func outcome(code int, err error) string {
	switch {
	case err != nil:
		return "info"
	case code/100 == 2:
		return "ok"
	case code/100 == 4 && code != 408 && code != 429:
		return "fail"
	}
	return "info"
}

func opTrigger() int {
	p := cmdID()
	id := fmt.Sprintf("m%d", p)
	sub := subs[p%len(subs)]
	op := hn.Invoke(p, "send", sub, id)
	code, b, err := call("POST", "/v1/events/trigger", key(), mk(id, sub))
	if err == nil && code/100 == 2 {
		var r struct {
			Data struct {
				Acknowledged bool
				Status       string
			}
		}
		json.Unmarshal(b, &r)
		if !r.Data.Acknowledged {
			fmt.Println("trigger", id, "not acknowledged:", short(b))
			op.Info()
			return 1
		}
	}
	switch outcome(code, err) {
	case "ok":
		op.Ok(sub, id)
		event("novu.trigger_acked")
		return 0
	case "fail":
		op.Fail()
	default:
		op.Info()
	}
	fmt.Println("trigger", id, code, err, short(b))
	return 1
}

func opBulk() int {
	p := cmdID()
	var evs []trig
	var ops []*hydohist.Op
	for i := 0; i < 3; i++ {
		id := fmt.Sprintf("m%db%d", p, i)
		sub := subs[(p+i)%len(subs)]
		evs = append(evs, mk(id, sub))
		ops = append(ops, hn.Invoke(p*10+i, "send", sub, id))
	}
	code, b, err := call("POST", "/v1/events/trigger/bulk", key(), map[string]any{"events": evs})
	res := outcome(code, err)
	var r struct {
		Data []struct {
			Acknowledged bool
			Status       string
		}
	}
	if res == "ok" {
		json.Unmarshal(b, &r)
	}
	bad := 0
	for i, op := range ops {
		switch {
		case res == "ok" && i < len(r.Data) && r.Data[i].Acknowledged:
			op.Ok(evs[i].To["subscriberId"].(string), evs[i].TransactionID)
		case res == "fail":
			op.Fail()
			bad++
		default:
			op.Info()
			bad++
		}
	}
	if bad > 0 {
		fmt.Println("bulk", p, code, err, short(b))
		return 1
	}
	event("novu.trigger_acked")
	return 0
}

// inbox returns a subscriber's in-app messages as items "<transactionId>;o=<message _id>", one
// per message: two messages of one trigger are two stored copies.
func inbox(sub string) ([]string, error) {
	var ids []string
	for page := 0; page < 50; page++ {
		code, b, err := call("GET", fmt.Sprintf("/v1/messages?channel=in_app&subscriberId=%s&limit=100&page=%d", sub, page), key(), nil)
		if err != nil {
			return nil, err
		}
		if code != 200 {
			return nil, fmt.Errorf("messages: %d %s", code, short(b))
		}
		var r struct {
			Data []struct {
				TransactionID string `json:"transactionId"`
				ID            string `json:"_id"`
			}
			HasMore bool `json:"hasMore"`
		}
		if err := json.Unmarshal(b, &r); err != nil {
			return nil, err
		}
		for _, m := range r.Data {
			ids = append(ids, m.TransactionID+";o="+m.ID)
		}
		if !r.HasMore || len(r.Data) == 0 {
			return ids, nil
		}
	}
	return ids, nil
}

func probe() int {
	id := fmt.Sprintf("probe%d", int(uptime()))
	deadline := time.Now().Add(180 * time.Second)
	sent := false
	for time.Now().Before(deadline) {
		if !sent {
			code, b, err := call("POST", "/v1/events/trigger", key(), mk(id, "sp"))
			if err == nil && code/100 == 2 {
				sent = true
			} else {
				fmt.Println("probe: trigger", code, err, short(b))
				time.Sleep(5 * time.Second)
				continue
			}
		}
		ids, err := inbox("sp")
		if err == nil {
			for _, x := range ids {
				if strings.HasPrefix(x, id+";") {
					fmt.Println("probe: delivered", id)
					return 0
				}
			}
		}
		time.Sleep(5 * time.Second)
	}
	fmt.Printf("probe: %s (sent %v) not in sp inbox after 180 s\n", id, sent)
	return 1
}

// drain reads every subscriber's inbox until the counts stay the same for 150 s (reads 15 s
// apart), then records one receive per subscriber and its end. 150 s is longer than a job's
// return after a worker crash: BullMQ moves a job whose worker died back to the queue once its
// lock expires (Novu's lockDuration, 90 s) at the next stalled check (every 30 s).
func drain() int {
	for i, s := range subs {
		hn.Invoke(100000+i, "sub", s, "-", "from=start").Ok(s, "-", "from=start")
	}
	last := ""
	same := 0
	got := map[string][]string{}
	deadline := time.Now().Add(600 * time.Second)
	for time.Now().Before(deadline) && same < 10 {
		sig := ""
		ok := true
		for _, s := range subs {
			ids, err := inbox(s)
			if err != nil {
				fmt.Println("drain:", s, err)
				ok = false
				break
			}
			got[s] = ids
			sig += fmt.Sprintf("%s=%d ", s, len(ids))
		}
		if ok && sig == last {
			same++
		} else {
			same = 0
		}
		last = sig
		fmt.Println("drain:", sig)
		if same < 10 {
			time.Sleep(15 * time.Second)
		}
	}
	if same < 10 {
		fmt.Println("drain: the inboxes did not settle within 600 s")
		return 1
	}
	for i, s := range subs {
		ids := got[s]
		sort.Strings(ids)
		op := hn.Invoke(100010+i, "recv", s, "-")
		op.Ok(append([]string{s, "-"}, ids...)...)
		hn.Record(100010+i, "ok", "drained", s, "-")
	}
	return 0
}

func main() {
	if len(os.Args) < 2 {
		fmt.Fprintln(os.Stderr, "usage: nvc ready|init|op trigger|op bulk|probe|drain")
		os.Exit(2)
	}
	switch os.Args[1] {
	case "ready":
		os.Exit(ready())
	case "init":
		os.Exit(initAll())
	case "op":
		if len(os.Args) > 2 && os.Args[2] == "bulk" {
			os.Exit(opBulk())
		}
		os.Exit(opTrigger())
	case "probe":
		os.Exit(probe())
	case "drain":
		os.Exit(drain())
	}
	os.Exit(2)
}
