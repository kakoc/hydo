// ntc is the test client of the ntfy example: the workload's subscribers and publishes, the
// read-back and the checks. It speaks ntfy's HTTP API as a phone or a script does: a publish is
// PUT /<topic>, a subscriber reads the stream GET /<topic>/json, and it catches up after a broken
// stream with ?since=<the last message id> (docs/subscribe/api.md).
//
//	ntc ready               ntfy answers GET /v1/health with "healthy": true
//	ntc init                the run's seed in /data/ntc
//	ntc op pubsub           a subscriber of a topic of its own, then two to five messages
//	                        published to it one after the other (the composer's HYDO_*)
//	ntc readback            the final: of the messages check: each publish's message, read back
//	                        from the message cache (GET /<topic>/json?poll=1&since=all)
//	ntc check live          no subscriber's stream skipped an acknowledged message: when the
//	                        stream delivered a later message of its topic, it delivered this one
//	ntc check serves        ntfy takes a message and replays it from its cache
//
// Keys and values. A message is the register <topic key>m<i>, where the topic key is t<n> (n is
// the command that made it) and the topic is "hydo-<seed>-t<n>". Its body is its key, and its
// value is v1 while the cache holds it. The history w (a messages check) has one id per publish,
// p.<key>.1.v1.
//
// Outcomes ($HYDO_ACKED, $HYDO_OUTCOMES "<id> ack|failed|unknown"): a 200 answer with the
// message's id acknowledges; a 4xx answer fails; a closed connection, a timeout and a 5xx
// answer are unknown. A command stops publishing after an unknown outcome.
package main

import (
	"bufio"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"os"
	"path/filepath"
	"sort"
	"strconv"
	"strings"
	"sync"
	"time"
)

const (
	host   = "10.89.0.11:80"
	keyDir = "/data/ntc"
)

func topic(key string) string { return fmt.Sprintf("hydo-%d-%s", seed(), key) }

type ntEvent struct {
	ID      string `json:"id"`
	Time    int64  `json:"time"`
	Event   string `json:"event"`
	Topic   string `json:"topic"`
	Message string `json:"message"`
}

func ready() int {
	c := &http.Client{Timeout: 5 * time.Second}
	resp, err := c.Get("http://" + host + "/v1/health")
	if err != nil {
		return 1
	}
	defer resp.Body.Close()
	b, _ := io.ReadAll(resp.Body)
	if resp.StatusCode == 200 && strings.Contains(string(b), `"healthy":true`) {
		return 0
	}
	return 1
}

func initAll() int {
	os.MkdirAll(filepath.Join(keyDir, "live"), 0o755)
	if len(readLines(filepath.Join(keyDir, "seed"))) == 0 {
		appendSynced(filepath.Join(keyDir, "seed"), os.Getenv("HYDO_SEED"))
	}
	fmt.Println("ntc: init: seed", seed())
	return 0
}

func publish(t, body string) (string, string, string) {
	req, _ := http.NewRequest("PUT", "http://"+host+"/"+t, strings.NewReader(body))
	c := &http.Client{Timeout: 30 * time.Second}
	resp, err := c.Do(req)
	if err != nil {
		return "unknown", "", err.Error()
	}
	defer resp.Body.Close()
	b, _ := io.ReadAll(resp.Body)
	var e ntEvent
	json.Unmarshal(b, &e)
	switch {
	case resp.StatusCode == 200 && e.ID != "":
		return "ack", e.ID, ""
	case resp.StatusCode >= 400 && resp.StatusCode < 500:
		return "failed", "", fmt.Sprintf("%d %s", resp.StatusCode, strings.TrimSpace(string(b)))
	}
	return "unknown", "", fmt.Sprintf("%d %s", resp.StatusCode, strings.TrimSpace(string(b)))
}

// ---- the subscriber ----

// sub reads a topic's stream, and opens it again with since=<the last id> when it breaks. Each
// opening is a generation; got records the generation that delivered each message.
type sub struct {
	mu      sync.Mutex
	t       string
	gen     int
	open    bool
	last    string
	got     map[string]int // message body -> the generation that delivered it first
	order   []string       // bodies in the order that a generation delivered them: "<gen> <body>"
	stopped bool
	opened  chan struct{}
}

func (s *sub) run() {
	first := true
	for {
		s.mu.Lock()
		if s.stopped {
			s.mu.Unlock()
			return
		}
		q := ""
		if !first {
			if s.last != "" {
				q = "?since=" + s.last
			} else {
				q = "?since=all"
			}
		}
		s.mu.Unlock()
		resp, err := (&http.Client{}).Get("http://" + host + "/" + s.t + "/json" + q)
		if err != nil {
			time.Sleep(time.Second)
			continue
		}
		s.mu.Lock()
		s.gen++
		g := s.gen
		s.mu.Unlock()
		sc := bufio.NewScanner(resp.Body)
		for sc.Scan() {
			var e ntEvent
			if json.Unmarshal(sc.Bytes(), &e) != nil {
				continue
			}
			s.mu.Lock()
			switch e.Event {
			case "open":
				if !s.open {
					s.open = true
					close(s.opened)
				}
			case "message":
				if _, ok := s.got[e.Message]; !ok {
					s.got[e.Message] = g
				}
				s.order = append(s.order, fmt.Sprintf("%d %s", g, e.Message))
				s.last = e.ID
			}
			stop := s.stopped
			s.mu.Unlock()
			if stop {
				break
			}
		}
		resp.Body.Close()
		first = false
		time.Sleep(500 * time.Millisecond)
	}
}

func opPubsub() int {
	r := rng()
	key := "t" + strconv.Itoa(cmdID())
	s := &sub{t: topic(key), got: map[string]int{}, opened: make(chan struct{})}
	go s.run()
	select {
	case <-s.opened:
	case <-time.After(60 * time.Second):
		fmt.Fprintln(os.Stderr, "ntc: op pubsub: the stream did not open within 60 s")
		return 0
	}
	n := 2 + r.IntN(4)
	var acked []string
	for i := 1; i <= n; i++ {
		time.Sleep(time.Duration(200+r.IntN(800)) * time.Millisecond)
		body := fmt.Sprintf("%sm%d", key, i)
		o := op{"p", body, 1, "v1"}
		begin(o)
		oc, mid, why := publish(s.t, body)
		finish(o, oc, mid, why)
		if oc == "ack" {
			acked = append(acked, body)
		}
		if oc == "unknown" {
			break
		}
	}
	// wait for the stream to deliver every acknowledged message
	until := time.Now().Add(60 * time.Second)
	for time.Now().Before(until) {
		s.mu.Lock()
		all := true
		for _, b := range acked {
			if _, ok := s.got[b]; !ok {
				all = false
			}
		}
		s.mu.Unlock()
		if all {
			break
		}
		time.Sleep(200 * time.Millisecond)
	}
	s.mu.Lock()
	s.stopped = true
	// the record of this subscriber for `ntc check live`: the acknowledged messages in publish
	// order, and what each generation of the stream delivered in order
	var lines []string
	lines = append(lines, "acked "+strings.Join(acked, " "))
	lines = append(lines, s.order...)
	s.mu.Unlock()
	os.MkdirAll(filepath.Join(keyDir, "live"), 0o755)
	for _, l := range lines {
		appendSynced(filepath.Join(keyDir, "live", key), l)
	}
	return 0
}

// ---- the read-back ----

// cached reads every message of a topic from the cache (poll=1&since=all), by body.
func cached(t string) (map[string]int, error) {
	c := &http.Client{Timeout: 60 * time.Second}
	resp, err := c.Get("http://" + host + "/" + t + "/json?poll=1&since=all")
	if err != nil {
		return nil, err
	}
	defer resp.Body.Close()
	if resp.StatusCode != 200 {
		b, _ := io.ReadAll(resp.Body)
		return nil, fmt.Errorf("GET /%s/json: %d %s", t, resp.StatusCode, strings.TrimSpace(string(b)))
	}
	out := map[string]int{}
	ids := map[string]bool{}
	sc := bufio.NewScanner(resp.Body)
	for sc.Scan() {
		var e ntEvent
		if json.Unmarshal(sc.Bytes(), &e) == nil && e.Event == "message" && !ids[e.ID] {
			ids[e.ID] = true
			out[e.Message]++
		}
	}
	return out, sc.Err()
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

func topicKey(k string) string {
	if i := strings.LastIndex(k, "m"); i > 0 {
		return k[:i]
	}
	return k
}

func readBack() int {
	by, oc := opsByKey()
	if !waitServing(time.Now().Add(300 * time.Second)) {
		fmt.Println("no read-back: ntfy did not answer within 300 s of the heal")
		return 0
	}
	var keys []string
	for k := range by {
		keys = append(keys, k)
	}
	sort.Strings(keys)
	topics := map[string]map[string]int{}
	var ids, items []string
	odd := 0
	for _, k := range keys {
		tk := topicKey(k)
		if _, ok := topics[tk]; !ok {
			m, err := cached(topic(tk))
			if err != nil {
				fmt.Println("no read-back:", err)
				return 0
			}
			topics[tk] = m
		}
		v, copies := "x", topics[tk][k]
		if copies > 0 {
			v = "v1"
		}
		if copies > 1 {
			if odd++; odd <= 12 {
				fmt.Printf("%s: %d messages of the cache hold its body\n", k, copies)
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
	fmt.Printf("read back %d publishes of %d topics\n", len(items), len(topics))
	return 0
}

// ---- the checks ----

// checkLive: messages of one topic are published one after the other, each after the answer to
// the one before. So when a stream's generation delivered message j, it should have delivered
// every acknowledged message i < j that it had not delivered before, unless an earlier generation
// did (a catch-up with since= starts after the last message that the subscriber saw).
func checkLive() int {
	files, _ := filepath.Glob(filepath.Join(keyDir, "live", "t*"))
	sort.Strings(files)
	bad, judged := 0, 0
	for _, file := range files {
		ls := readLines(file)
		if len(ls) == 0 || !strings.HasPrefix(ls[0], "acked") {
			continue
		}
		acked := strings.Fields(ls[0])[1:]
		pos := map[string]int{}
		for i, b := range acked {
			pos[b] = i
		}
		seen := map[string]bool{}
		for _, l := range ls[1:] {
			if strings.HasPrefix(l, "acked") {
				break
			}
			f := strings.Fields(l)
			if len(f) != 2 {
				continue
			}
			b := f[1]
			j, ok := pos[b]
			if ok {
				for _, a := range acked[:j] {
					if !seen[a] {
						bad++
						if bad <= 12 {
							fmt.Printf("ntc: check live: topic %s: the stream (opening %s) delivered %s, but no opening delivered %s, which ntfy acknowledged before it\n",
								topic(filepath.Base(file)), f[0], b, a)
						}
						seen[a] = true // name each skipped message once
					}
				}
				judged++
			}
			seen[b] = true
		}
	}
	if bad > 0 {
		return 1
	}
	fmt.Printf("ntc: check live: %d deliveries judged, no acknowledged message skipped\n", judged)
	return 0
}

func checkServes() int {
	t := fmt.Sprintf("hydo-serves-%d", time.Now().UnixNano()%1000000)
	oc, _, why := publish(t, "serves")
	if oc != "ack" {
		fmt.Println("ntc: check serves: publish:", why)
		return 1
	}
	m, err := cached(t)
	if err != nil || m["serves"] == 0 {
		fmt.Println("ntc: check serves: the cache does not hold the message:", err)
		return 1
	}
	return 0
}

func main() {
	if len(os.Args) < 2 {
		fmt.Fprintln(os.Stderr, "usage: ntc ready|init|op pubsub|readback|check live|check serves")
		os.Exit(2)
	}
	var rc int
	switch strings.Join(os.Args[1:], " ") {
	case "ready":
		rc = ready()
	case "init":
		rc = initAll()
	case "op pubsub":
		rc = opPubsub()
	case "readback":
		rc = readBack()
	case "check live":
		rc = checkLive()
	case "check serves":
		rc = checkServes()
	default:
		rc = 2
	}
	os.Exit(rc)
}
