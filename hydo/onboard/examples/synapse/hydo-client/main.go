// mxc: the test client of the Synapse example, for hydo's workload. It talks to Synapse's client
// API as two users that it registers with the shared secret (the admin registration API).
//
//	mxc init          register alice and bob, alice creates the room, bob joins it
//	mxc send <id>     alice sends the message m<id> with the transaction id t<id> (PUT
//	                  .../send/m.room.message/t<id>), retried with the same transaction id on no
//	                  answer or 5xx, as the Matrix specification allows, until MXC_DEADLINE seconds pass
//	mxc receipt <id>  bob reads the latest message and sends his read receipt for it
//	mxc check         the final check: every acknowledged message is in the room once, with the
//	                  acknowledged event id, no transaction id made two events, and bob's read
//	                  receipt is not older than his newest acknowledged receipt
//	mxc ready         exit 0 when Synapse answers /health
package main

import (
	"bytes"
	"crypto/hmac"
	"crypto/sha1"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"os"
	"sort"
	"strings"
	"time"
)

var (
	hs       = envDef("MXC_HS", "http://synapse:8008")
	secret   = envDef("MXC_SECRET", "hydo-registration-shared-secret")
	dir      = envDef("MXC_DIR", "/data/mxc")
	journal  = dir + "/outcomes"
	stateF   = dir + "/state"
	deadline = atoiDef(os.Getenv("MXC_DEADLINE"), 40)
	httpc    = &http.Client{Timeout: time.Duration(atoiDef(os.Getenv("MXC_HTTP_TIMEOUT"), 5)) * time.Second}
)

func main() {
	if len(os.Args) < 2 {
		fmt.Fprintln(os.Stderr, "usage: mxc init | send <id> | receipt <id> | check | ready")
		os.Exit(2)
	}
	switch os.Args[1] {
	case "init":
		os.Exit(initRoom())
	case "send":
		os.Exit(send(os.Args[2]))
	case "receipt":
		os.Exit(receipt(os.Args[2]))
	case "check":
		os.Exit(check())
	case "ready":
		r, err := httpc.Get(hs + "/health")
		if err != nil || r.StatusCode != 200 {
			fmt.Println("not ready", err)
			os.Exit(1)
		}
		r.Body.Close()
	default:
		os.Exit(2)
	}
}

func call(method, path, tok string, body any) (int, []byte, error) {
	var rd io.Reader
	if body != nil {
		b, _ := json.Marshal(body)
		rd = bytes.NewReader(b)
	}
	req, _ := http.NewRequest(method, hs+path, rd)
	if tok != "" {
		req.Header.Set("Authorization", "Bearer "+tok)
	}
	req.Header.Set("Content-Type", "application/json")
	r, err := httpc.Do(req)
	if err != nil {
		return 0, nil, err
	}
	defer r.Body.Close()
	b, _ := io.ReadAll(r.Body)
	return r.StatusCode, b, nil
}

func short(b []byte) string {
	s := strings.TrimSpace(string(b))
	return s[:min(300, len(s))]
}

type state struct {
	Alice, Bob, Room string
}

func load() state {
	var s state
	b, _ := os.ReadFile(stateF)
	json.Unmarshal(b, &s)
	return s
}

// register makes a user with the shared secret (POST /_synapse/admin/v1/register) and returns
// its access token; an existing user signs in with its password instead.
func register(user string, admin bool) (string, error) {
	st, b, err := call("GET", "/_synapse/admin/v1/register", "", nil)
	if st != 200 {
		return "", fmt.Errorf("nonce: %d %v %s", st, err, short(b))
	}
	var n struct {
		Nonce string `json:"nonce"`
	}
	json.Unmarshal(b, &n)
	pw := "pw-" + user
	mac := hmac.New(sha1.New, []byte(secret))
	adm := "notadmin"
	if admin {
		adm = "admin"
	}
	mac.Write([]byte(n.Nonce + "\x00" + user + "\x00" + pw + "\x00" + adm))
	st, b, err = call("POST", "/_synapse/admin/v1/register", "", map[string]any{"nonce": n.Nonce, "username": user, "password": pw,
		"admin": admin, "mac": hex.EncodeToString(mac.Sum(nil))})
	if st != 200 {
		st2, b2, err2 := call("POST", "/_matrix/client/v3/login", "", map[string]any{"type": "m.login.password",
			"identifier": map[string]string{"type": "m.id.user", "user": user}, "password": pw, "device_id": "HYDO" + strings.ToUpper(user)})
		if st2 != 200 {
			return "", fmt.Errorf("register %s: %d %v %s; login %d %v %s", user, st, err, short(b), st2, err2, short(b2))
		}
		b = b2
	}
	var r struct {
		Token string `json:"access_token"`
	}
	json.Unmarshal(b, &r)
	return r.Token, nil
}

func initRoom() int {
	end := time.Now().Add(280 * time.Second)
	for {
		if st, _, _ := call("GET", "/health", "", nil); st == 200 {
			break
		}
		if time.Now().After(end) {
			fmt.Println("no Synapse in time")
			return 1
		}
		time.Sleep(2 * time.Second)
	}
	var s state
	var err error
	for {
		if s.Alice == "" {
			s.Alice, err = register("alice", true)
		}
		if err == nil && s.Bob == "" {
			s.Bob, err = register("bob", false)
		}
		if err == nil && s.Room == "" {
			var st int
			var b []byte
			st, b, err = call("POST", "/_matrix/client/v3/createRoom", s.Alice, map[string]any{"preset": "public_chat", "name": "hydo"})
			var r struct {
				Room string `json:"room_id"`
			}
			json.Unmarshal(b, &r)
			s.Room = r.Room
			if st != 200 || s.Room == "" {
				err = fmt.Errorf("createRoom %d %v %s", st, err, short(b))
			}
		}
		if err == nil {
			st, b, e := call("POST", "/_matrix/client/v3/join/"+url.PathEscape(s.Room), s.Bob, map[string]any{})
			if st != 200 {
				err = fmt.Errorf("join %d %v %s", st, e, short(b))
			}
		}
		if err == nil {
			break
		}
		fmt.Println("init:", err)
		if time.Now().After(end) {
			return 1
		}
		time.Sleep(3 * time.Second)
	}
	b, _ := json.Marshal(s)
	os.MkdirAll(dir, 0o755)
	if f, err := os.Create(stateF); err == nil {
		f.Write(b)
		f.Sync()
		f.Close()
	}
	fmt.Println("room", s.Room)
	return 0
}

func send(id string) int {
	s := load()
	end := time.Now().Add(time.Duration(deadline) * time.Second)
	path := fmt.Sprintf("/_matrix/client/v3/rooms/%s/send/m.room.message/t%s", url.PathEscape(s.Room), id)
	tries := 0
	last := ""
	for time.Now().Before(end) {
		tries++
		st, b, err := call("PUT", path, s.Alice, map[string]string{"msgtype": "m.text", "body": "m" + id})
		if st == 200 {
			var r struct {
				Event string `json:"event_id"`
			}
			json.Unmarshal(b, &r)
			record(journal, id, "ack", r.Event)
			event("synapse.send_acked")
			if tries > 1 {
				event("synapse.send_acked_after_retry")
			}
			return 0
		}
		if st >= 400 && st < 500 && st != 429 {
			record(journal, id, "failed", "")
			fmt.Println("send", id, st, short(b))
			return 1
		}
		last = fmt.Sprintf("%d %v %s", st, err, short(b))
		time.Sleep(time.Second)
	}
	record(journal, id, "unknown", "")
	fmt.Println("send", id, "no answer after", tries, "tries:", last)
	return 1
}

type mev struct {
	ID      string `json:"event_id"`
	Type    string `json:"type"`
	Content struct {
		Body string `json:"body"`
	} `json:"content"`
}

func timeline(s state) ([]mev, error) {
	var out []mev
	from := ""
	for i := 0; i < 100; i++ {
		q := "dir=f&limit=500"
		if from != "" {
			q += "&from=" + url.QueryEscape(from)
		}
		st, b, err := call("GET", fmt.Sprintf("/_matrix/client/v3/rooms/%s/messages?%s", url.PathEscape(s.Room), q), s.Alice, nil)
		if st != 200 {
			return nil, fmt.Errorf("messages %d %v %s", st, err, short(b))
		}
		var r struct {
			Chunk []mev  `json:"chunk"`
			End   string `json:"end"`
		}
		if err := json.Unmarshal(b, &r); err != nil {
			return nil, err
		}
		out = append(out, r.Chunk...)
		if r.End == "" || len(r.Chunk) == 0 {
			break
		}
		from = r.End
	}
	return out, nil
}

func receipt(id string) int {
	s := load()
	st, b, err := call("GET", fmt.Sprintf("/_matrix/client/v3/rooms/%s/messages?dir=b&limit=1", url.PathEscape(s.Room)), s.Bob, nil)
	var r struct {
		Chunk []mev `json:"chunk"`
	}
	if st != 200 || json.Unmarshal(b, &r) != nil || len(r.Chunk) == 0 {
		fmt.Println("receipt", id, "latest:", st, err, short(b))
		return 1
	}
	ev := r.Chunk[0].ID
	st, b, err = call("POST", fmt.Sprintf("/_matrix/client/v3/rooms/%s/receipt/m.read/%s", url.PathEscape(s.Room), url.PathEscape(ev)), s.Bob, map[string]any{})
	switch {
	case st == 200:
		record(journal, "r"+id, "ack", ev)
		event("synapse.receipt_acked")
		return 0
	case st >= 400 && st < 500:
		record(journal, "r"+id, "failed", ev)
	default:
		record(journal, "r"+id, "unknown", ev)
	}
	fmt.Println("receipt", id, st, err, short(b))
	return 1
}

// bobsReceipt reads bob's m.read receipt in the room from an initial sync.
func bobsReceipt(s state) (string, error) {
	filter := `{"room":{"timeline":{"limit":1},"state":{"types":[]},"ephemeral":{"types":["m.receipt"]}},"presence":{"types":[]},"account_data":{"types":[]}}`
	st, b, err := call("GET", "/_matrix/client/v3/sync?timeout=0&filter="+url.QueryEscape(filter), s.Bob, nil)
	if st != 200 {
		return "", fmt.Errorf("sync %d %v %s", st, err, short(b))
	}
	var r struct {
		Rooms struct {
			Join map[string]struct {
				Ephemeral struct {
					Events []struct {
						Type    string                               `json:"type"`
						Content map[string]map[string]map[string]any `json:"content"`
					} `json:"events"`
				} `json:"ephemeral"`
			} `json:"join"`
		} `json:"rooms"`
	}
	if err := json.Unmarshal(b, &r); err != nil {
		return "", err
	}
	for _, e := range r.Rooms.Join[s.Room].Ephemeral.Events {
		if e.Type != "m.receipt" {
			continue
		}
		for evID, kinds := range e.Content {
			if _, ok := kinds["m.read"]["@bob:hydo.test"]; ok {
				return evID, nil
			}
		}
	}
	return "", nil
}

func check() int {
	s := load()
	var tl []mev
	end := time.Now().Add(120 * time.Second)
	for {
		var err error
		if tl, err = timeline(s); err == nil {
			break
		}
		if time.Now().After(end) {
			fmt.Println("no answer:", err)
			return 2
		}
		time.Sleep(3 * time.Second)
	}
	pos := map[string]int{}
	byBody := map[string][]string{}
	for i, e := range tl {
		pos[e.ID] = i
		if e.Type == "m.room.message" {
			byBody[e.Content.Body] = append(byBody[e.Content.Body], e.ID)
		}
	}
	bad := 0
	idl, oc, sid := outcomes(journal)
	nSent, nRcpt := 0, 0
	var lost, other, dup []string
	newest, newestID := -1, ""
	for _, id := range idl {
		if strings.HasPrefix(id, "r") {
			if oc[id] == "ack" {
				nRcpt++
				if p, ok := pos[sid[id]]; ok && p > newest {
					newest, newestID = p, sid[id]
				}
			}
			continue
		}
		evs := byBody["m"+id]
		if len(evs) > 1 {
			dup = append(dup, fmt.Sprintf("t%s (%s)", id, strings.Join(evs, " ")))
		}
		if oc[id] != "ack" {
			continue
		}
		nSent++
		switch {
		case len(evs) == 0:
			lost = append(lost, fmt.Sprintf("m%s (%s)", id, sid[id]))
		case evs[0] != sid[id]:
			other = append(other, fmt.Sprintf("m%s (acknowledged %s, in the room %s)", id, sid[id], evs[0]))
		}
	}
	rep := func(what string, l []string) {
		if len(l) > 0 {
			bad++
			sort.Strings(l)
			fmt.Printf("%s: %s\n", what, strings.Join(l, ", "))
		}
	}
	rep("acknowledged messages missing from the room", lost)
	rep("acknowledged messages with another event id", other)
	rep("transaction ids with several events", dup)
	if newest >= 0 {
		var rc string
		var err error
		rend := time.Now().Add(60 * time.Second)
		for {
			rc, err = bobsReceipt(s)
			if err == nil {
				if p, ok := pos[rc]; ok && p >= newest {
					break
				}
			}
			if time.Now().After(rend) {
				break
			}
			time.Sleep(3 * time.Second)
		}
		if err != nil {
			fmt.Println("receipt:", err)
			return 2
		}
		if p, ok := pos[rc]; !ok || p < newest {
			bad++
			fmt.Printf("bob's read receipt is on %s (position %d), older than his acknowledged receipt on %s (position %d)\n", rc, pos[rc], newestID, newest)
		}
	}
	fmt.Printf("%d acknowledged messages, %d messages in the room, %d acknowledged receipts, %d lost, %d with another id, %d transaction ids twice\n",
		nSent, len(byBody), nRcpt, len(lost), len(other), len(dup))
	if bad > 0 {
		return 1
	}
	return 0
}
