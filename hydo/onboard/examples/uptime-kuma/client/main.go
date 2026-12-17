// ukc is the test client of the Uptime Kuma example: the workload's monitors and their pushed
// heartbeats, the read-back and the checks. Uptime Kuma's own web page drives the server through
// Socket.IO, and so does ukc: a WebSocket of Engine.IO version 4 (ws.go).
//
//	ukc ready               Uptime Kuma answers GET /api/entry-page
//	ukc init                the first user (the setup event) and its sign-in token in /data/ukc
//	ukc op add              one push monitor, two to four heartbeats pushed to it, and in some
//	                        commands an edit of its name or its delete (the composer's HYDO_*)
//	ukc readback            the final: of the messages check: each write's effect, read back
//	ukc check serves        Uptime Kuma adds a monitor and takes a heartbeat for it
//
// Uptime Kuma listens on 10.89.0.11:3001 with SQLite in /app/data (UPTIME_KUMA_DB_TYPE=sqlite).
//
// Keys and values. A monitor is the register m<n> (n is the command that added it). Its name is
// "hydo-<key>-<seed> v<k>": k is the seq of the write that set it. A heartbeat is the register
// m<n>b<i>; its message is its key and its value is v1 while it is stored. The history w (a
// messages check) has one id per write, <letter>.<key>.<seq>.<value>:
//
//	add     p  the event add, a push monitor with the client's push token (value v1)
//	edit    e  the event editMonitor with a new name (value v<seq>)
//	delete  x  the event deleteMonitor (value x)
//	beat    b  GET /api/push/<token>?status=up&msg=<key> (value v1)
//
// Outcomes ($HYDO_ACKED, $HYDO_OUTCOMES "<id> ack|failed|unknown"): an answer {ok: true}
// acknowledges; {ok: false} fails, with the effect judged at the end; a closed connection, a
// timeout and any other answer are unknown. A key whose write ended unknown takes no further
// writes. A command that deletes its monitor pushes no heartbeats, because a delete takes the
// monitor's heartbeats with it.
package main

import (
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
	host      = "10.89.0.11:3001"
	keyDir    = "/data/ukc"
	adminUser = "hydoadmin"
	adminPass = "Hydo-admin-pass-1!"
)

func monitorName(key string, version int) string {
	return fmt.Sprintf("hydo-%s-%d v%d", key, seed(), version)
}

func pushToken(key string) string { return fmt.Sprintf("hydo%d%s", seed(), key) }

// monitorObj is a push monitor as Uptime Kuma's page sends it for the events add and
// editMonitor (the fields that the server reads without a default).
func monitorObj(key string, version int) map[string]any {
	return map[string]any{
		"type": "push", "name": monitorName(key, version), "description": "",
		"parent": nil, "pushToken": pushToken(key), "active": true,
		"interval": 60, "retryInterval": 60, "resendInterval": 0, "maxretries": 0, "timeout": 48,
		"url": "https://", "method": "GET", "hostname": nil, "port": nil,
		"ignoreTls": false, "upsideDown": false, "expiryNotification": false,
		"domainExpiryNotification": false, "packetSize": 56, "maxredirects": 10,
		"accepted_statuscodes":     []string{"200-299"},
		"dns_resolve_type":         "A",
		"dns_resolve_server":       "127.0.0.1", // unused by a push monitor
		"notificationIDList":       map[string]any{},
		"kafkaProducerBrokers":     []any{},
		"kafkaProducerSaslOptions": map[string]any{"mechanism": "None"},
		"kafkaProducerSsl":         false,
		"kafkaProducerAllowAutoTopicCreation": false,
		"rabbitmqNodes":    []any{},
		"conditions":       []any{},
		"httpBodyEncoding": "json",
		"saveResponse":     false, "saveErrorResponse": true, "responseMaxLength": 1024,
		"cacheBust": false, "gamedigGivenPortOnly": true,
		"jsonPathOperator": "==", "snmpVersion": "2c",
		"ping_numeric": true, "ping_count": 1, "ping_per_request_timeout": 2,
		"ntpStratumThreshold": 16, "ntpTimeOffsetThreshold": 1000, "ntpRootDispersionThreshold": 1000,
	}
}

// ---- the session ----

func token() string {
	l := readLines(filepath.Join(keyDir, "token"))
	if len(l) == 0 {
		return ""
	}
	return l[len(l)-1]
}

// session opens a Socket.IO connection and signs in with the kept token, or with the password
// when the token is refused (a new token is kept then).
func session(timeout time.Duration) (*sio, error) {
	s, err := dialSIO(host, timeout)
	if err != nil {
		return nil, err
	}
	if t := token(); t != "" {
		r, err := s.call("loginByToken", t)
		if err != nil {
			s.close()
			return nil, err
		}
		if b, _ := r["ok"].(bool); b {
			return s, nil
		}
	}
	r, err := s.call("login", map[string]any{"username": adminUser, "password": adminPass, "token": ""})
	if err != nil {
		s.close()
		return nil, err
	}
	if b, _ := r["ok"].(bool); !b {
		s.close()
		return nil, fmt.Errorf("login: %v", r["msg"])
	}
	if t, _ := r["token"].(string); t != "" {
		appendSynced(filepath.Join(keyDir, "token"), t)
	}
	return s, nil
}

func ready() int {
	c := &http.Client{Timeout: 5 * time.Second}
	resp, err := c.Get("http://" + host + "/api/entry-page")
	if err != nil {
		return 1
	}
	resp.Body.Close()
	if resp.StatusCode == 200 {
		return 0
	}
	return 1
}

func initAll() int {
	os.MkdirAll(keyDir, 0o755)
	if token() != "" {
		fmt.Println("ukc: init: done before")
		return 0
	}
	appendSynced(filepath.Join(keyDir, "seed"), os.Getenv("HYDO_SEED"))
	s, err := dialSIO(host, 60*time.Second)
	if err != nil {
		fmt.Println("ukc: init:", err)
		return 1
	}
	defer s.close()
	r, err := s.call("setup", adminUser, adminPass)
	if err != nil {
		fmt.Println("ukc: init: setup:", err)
		return 1
	}
	if b, _ := r["ok"].(bool); !b {
		fmt.Println("ukc: init: setup:", r["msg"])
		return 1
	}
	r, err = s.call("login", map[string]any{"username": adminUser, "password": adminPass, "token": ""})
	if err != nil {
		fmt.Println("ukc: init: login:", err)
		return 1
	}
	t, _ := r["token"].(string)
	if t == "" {
		fmt.Println("ukc: init: login:", r)
		return 1
	}
	appendSynced(filepath.Join(keyDir, "token"), t)
	fmt.Println("ukc: init: the user", adminUser, "signed in")
	return 0
}

// ---- the workload ----

// sioOutcome: an answer {ok: true} acknowledges, {ok: false} fails, no answer is unknown.
func sioOutcome(r map[string]any, err error) (string, string) {
	if err != nil {
		return "unknown", err.Error()
	}
	if b, ok := r["ok"].(bool); ok {
		if b {
			return "ack", ""
		}
		return "failed", fmt.Sprint(r["msg"])
	}
	return "unknown", fmt.Sprint(r)
}

func push(key string, beat int) (string, string) {
	c := &http.Client{Timeout: 30 * time.Second}
	u := fmt.Sprintf("http://%s/api/push/%s?status=up&msg=%s&ping=%d", host, pushToken(key), fmt.Sprintf("%sb%d", key, beat), beat)
	resp, err := c.Get(u)
	if err != nil {
		return "unknown", err.Error()
	}
	defer resp.Body.Close()
	b, _ := io.ReadAll(resp.Body)
	var m map[string]any
	json.Unmarshal(b, &m)
	switch {
	case resp.StatusCode == 200 && m["ok"] == true:
		return "ack", ""
	case resp.StatusCode == 404 && m["ok"] == false:
		return "failed", fmt.Sprintf("%d %s", resp.StatusCode, strings.TrimSpace(string(b)))
	}
	return "unknown", fmt.Sprintf("%d %s", resp.StatusCode, strings.TrimSpace(string(b)))
}

func opAdd() int {
	r := rng()
	key := "m" + strconv.Itoa(cmdID())
	s, err := session(60 * time.Second)
	if err != nil {
		// nothing was sent: no record
		fmt.Fprintln(os.Stderr, "ukc: op add: no session:", err)
		return 0
	}
	defer s.close()
	seq := 1
	o := op{"p", key, seq, "v1"}
	begin(o)
	res, err := s.call("add", monitorObj(key, seq))
	oc, why := sioOutcome(res, err)
	mid := ""
	if v, ok := res["monitorID"].(float64); ok {
		mid = strconv.Itoa(int(v))
	}
	if oc == "ack" {
		appendSynced(filepath.Join(keyDir, "ids"), key+" "+mid)
	}
	finish(o, oc, mid, why)
	if oc != "ack" {
		return 0
	}
	plan := r.IntN(6) // 0: delete; 1, 2: an edit between the beats; else beats only
	if plan == 0 {
		time.Sleep(time.Duration(200+r.IntN(800)) * time.Millisecond)
		seq++
		o := op{"x", key, seq, "x"}
		begin(o)
		res, err := s.call("deleteMonitor", int(atoiDef(mid, 0)), false)
		oc, why := sioOutcome(res, err)
		finish(o, oc, mid, why)
		return 0
	}
	beats := 2 + r.IntN(3)
	for b := 1; b <= beats; b++ {
		time.Sleep(time.Duration(300+r.IntN(900)) * time.Millisecond)
		bk := fmt.Sprintf("%sb%d", key, b)
		o := op{"b", bk, 1, "v1"}
		begin(o)
		oc, why := push(key, b)
		finish(o, oc, mid, why)
		if oc == "unknown" {
			return 0
		}
		if (plan == 1 || plan == 2) && b == 1 {
			seq++
			o := op{"e", key, seq, "v" + strconv.Itoa(seq)}
			m := monitorObj(key, seq)
			m["id"] = atoiDef(mid, 0)
			begin(o)
			res, err := s.call("editMonitor", m)
			oc, why := sioOutcome(res, err)
			finish(o, oc, mid, why)
			if oc != "ack" {
				return 0
			}
		}
	}
	return 0
}

// ---- the read-back ----

type monitor struct {
	id      int
	name    string
	version string
	key     string
}

// monitors reads the user's monitors from the event monitorList that the server sends after the
// sign-in.
func monitors(s *sio) (map[string][]monitor, error) {
	raw, err := s.waitEvent("monitorList", 60*time.Second)
	if err != nil {
		return nil, err
	}
	var list []any
	switch r := raw.(type) {
	case map[string]any:
		for _, x := range r {
			list = append(list, x)
		}
	case []any:
		list = r
	}
	out := map[string][]monitor{}
	suffix := fmt.Sprintf("-%d", seed())
	for _, x := range list {
		m, _ := x.(map[string]any)
		name, _ := m["name"].(string)
		f := strings.Fields(name)
		if len(f) != 2 || !strings.HasPrefix(f[0], "hydo-") || !strings.HasSuffix(f[0], suffix) {
			continue
		}
		key := strings.TrimSuffix(strings.TrimPrefix(f[0], "hydo-"), suffix)
		id, _ := m["id"].(float64)
		out[key] = append(out[key], monitor{int(id), name, f[1], key})
	}
	return out, nil
}

// beats reads the messages of every heartbeat of a monitor (the event getMonitorBeats over ten
// years, so that a clock step does not hide a beat).
func beats(s *sio, id int) (map[string]int, error) {
	r, err := s.call("getMonitorBeats", id, 87600)
	if err != nil {
		return nil, err
	}
	if b, _ := r["ok"].(bool); !b {
		return nil, fmt.Errorf("getMonitorBeats %d: %v", id, r["msg"])
	}
	out := map[string]int{}
	list, _ := r["data"].([]any)
	for _, x := range list {
		m, _ := x.(map[string]any)
		if msg, _ := m["msg"].(string); msg != "" {
			out[msg]++
		}
	}
	return out, nil
}

func readBack() int {
	by, oc := opsByKey()
	var s *sio
	var err error
	until := time.Now().Add(300 * time.Second)
	for {
		s, err = session(60 * time.Second)
		if err == nil || time.Now().After(until) {
			break
		}
		time.Sleep(3 * time.Second)
	}
	if err != nil {
		fmt.Println("no read-back: Uptime Kuma did not sign in within 300 s of the heal:", err)
		return 0
	}
	defer s.close()
	ms, err := monitors(s)
	if err != nil {
		fmt.Println("no read-back:", err)
		return 0
	}
	var keys []string
	for k := range by {
		keys = append(keys, k)
	}
	sort.Strings(keys)
	beatsOf := map[string]map[string]int{}
	var ids, items []string
	odd := 0
	for _, k := range keys {
		v, copies := "x", 0
		if i := strings.Index(k, "b"); i > 0 {
			// a heartbeat: its monitor's beats hold its key as the message
			mk := k[:i]
			if len(ms[mk]) == 1 {
				if _, ok := beatsOf[mk]; !ok {
					b, err := beats(s, ms[mk][0].id)
					if err != nil {
						fmt.Println("no read-back:", err)
						return 0
					}
					beatsOf[mk] = b
				}
				if n := beatsOf[mk][k]; n > 0 {
					v, copies = "v1", n
				}
			}
		} else {
			ss := ms[k]
			copies = len(ss)
			switch {
			case len(ss) == 1:
				v = ss[0].version
			case len(ss) > 1:
				v = fmt.Sprintf("dup%d", len(ss))
				if odd++; odd <= 12 {
					fmt.Printf("%s: %d monitors hold its name\n", k, len(ss))
				}
			}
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
	fmt.Printf("read back %d writes of %d keys (%d monitors of this run)\n", len(items), len(keys), len(ms))
	return 0
}

// ---- the checks ----

func checkServes() int {
	s, err := session(30 * time.Second)
	if err != nil {
		fmt.Println("ukc: check serves: sign-in:", err)
		return 1
	}
	defer s.close()
	key := fmt.Sprintf("s%d", time.Now().UnixNano()%1000000)
	r, err := s.call("add", monitorObj(key, 1))
	if oc, why := sioOutcome(r, err); oc != "ack" {
		fmt.Println("ukc: check serves: add:", why)
		return 1
	}
	if oc, why := push(key, 1); oc != "ack" {
		fmt.Println("ukc: check serves: push:", why)
		return 1
	}
	if v, ok := r["monitorID"].(float64); ok {
		s.call("deleteMonitor", int(v), false)
	}
	return 0
}

func main() {
	if len(os.Args) < 2 {
		fmt.Fprintln(os.Stderr, "usage: ukc ready|init|op add|readback|check serves")
		os.Exit(2)
	}
	var rc int
	switch strings.Join(os.Args[1:], " ") {
	case "ready":
		rc = ready()
	case "init":
		rc = initAll()
	case "op add":
		rc = opAdd()
	case "readback":
		rc = readBack()
	case "check serves":
		rc = checkServes()
	default:
		rc = 2
	}
	os.Exit(rc)
}
