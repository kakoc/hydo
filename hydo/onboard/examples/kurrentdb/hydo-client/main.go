// kdc: the test client of the KurrentDB example, for hydo's workload. It talks gRPC to a
// three-node KurrentDB cluster (insecure mode) through the official Go client.
//
//	kdc init         wait until the cluster has a leader that takes an append
//	kdc shared <id>  append the event e-<id> to the stream "acct" with optimistic concurrency: read
//	                 the last revision, append with that expected revision, and on a conflict read
//	                 again; after an append without an answer, look for the event before the next
//	                 try (each event has a fixed id, so a retry is idempotent)
//	kdc own <id>     append the event o-<id> to its own stream s-<id> with the expected state
//	                 NoStream, retried with the same event id
//	kdc check        the final check: every acknowledged event is in its stream at the acknowledged
//	                 revision, no event id is there twice, and every node holds the same "acct"
//	kdc leader       print the service name of the current leader (gossip)
//	kdc ready <host> exit 0 when the node answers /health/live
package main

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"os"
	"strings"
	"time"

	"github.com/google/uuid"
	"github.com/kurrent-io/KurrentDB-Client-Go/kurrentdb"
)

var (
	nodes    = strings.Split(envDef("KDC_NODES", "n1:2113,n2:2113,n3:2113"), ",")
	dir      = envDef("KDC_DIR", "/data/kdc")
	journal  = dir + "/outcomes"
	deadline = atoiDef(os.Getenv("KDC_DEADLINE"), 40)
	ns       = uuid.MustParse("6ba7b811-9dad-11d1-80b4-00c04fd430c8")
	httpc    = &http.Client{Timeout: 5 * time.Second}
)

func main() {
	if len(os.Args) < 2 {
		fmt.Fprintln(os.Stderr, "usage: kdc init | shared <id> | own <id> | check | leader | ready <host>")
		os.Exit(2)
	}
	switch os.Args[1] {
	case "init":
		os.Exit(initCluster())
	case "shared":
		os.Exit(shared(os.Args[2]))
	case "own":
		os.Exit(own(os.Args[2]))
	case "check":
		os.Exit(check())
	case "leader":
		os.Exit(leader())
	case "ready":
		r, err := httpc.Get("http://" + os.Args[2] + "/health/live")
		if err != nil {
			fmt.Println("not ready", err)
			os.Exit(1)
		}
		r.Body.Close() // any answer: the node serves HTTP (it is live only once its peers joined)
	default:
		os.Exit(2)
	}
}

// cluster connects through gossip to the leader; node connects to one node only.
func cluster() (*kurrentdb.Client, error) {
	cfg, err := kurrentdb.ParseConnectionString("kurrentdb://" + strings.Join(nodes, ",") + "?tls=false&nodePreference=leader&maxDiscoverAttempts=3&gossipTimeout=3&discoveryInterval=300")
	if err != nil {
		return nil, err
	}
	cfg.Logger = kurrentdb.NoopLogging() // the check's last output line must be its own summary
	return kurrentdb.NewClient(cfg)
}

func node(hostport string) (*kurrentdb.Client, error) {
	cfg, err := kurrentdb.ParseConnectionString("kurrentdb://" + hostport + "?tls=false&nodePreference=follower") // reads on this node, also when it follows
	if err != nil {
		return nil, err
	}
	cfg.Logger = kurrentdb.NoopLogging()
	return kurrentdb.NewClient(cfg)
}

func code(err error) kurrentdb.ErrorCode {
	if e, ok := kurrentdb.FromError(err); !ok {
		return e.Code()
	}
	return -1
}

func conflict(err error) bool {
	c := code(err)
	return c == kurrentdb.ErrorCodeWrongExpectedVersion || c == kurrentdb.ErrorCodeStreamRevisionConflict
}

func evID(kind, id string) uuid.UUID { return uuid.NewSHA1(ns, []byte(kind+"-"+id)) }

func evData(kind, id string) kurrentdb.EventData {
	b, _ := json.Marshal(map[string]string{"id": id, "kind": kind})
	return kurrentdb.EventData{EventID: evID(kind, id), EventType: "hydo-" + kind, ContentType: kurrentdb.ContentTypeJson, Data: b}
}

type ev struct {
	ID  uuid.UUID
	Rev uint64
}

// readAll reads a stream from its start; a missing stream is empty.
func readAll(c *kurrentdb.Client, stream string, timeout time.Duration) ([]ev, error) {
	ctx, cancel := context.WithTimeout(context.Background(), timeout)
	defer cancel()
	rs, err := c.ReadStream(ctx, stream, kurrentdb.ReadStreamOptions{Direction: kurrentdb.Forwards, From: kurrentdb.Start{}}, 1_000_000)
	if err != nil {
		if code(err) == kurrentdb.ErrorCodeResourceNotFound {
			return nil, nil
		}
		return nil, err
	}
	defer rs.Close()
	var out []ev
	for {
		e, err := rs.Recv()
		if errors.Is(err, io.EOF) {
			return out, nil
		}
		if err != nil {
			if code(err) == kurrentdb.ErrorCodeResourceNotFound {
				return nil, nil
			}
			return nil, err
		}
		out = append(out, ev{e.Event.EventID, e.Event.EventNumber})
	}
}

func lastRevision(c *kurrentdb.Client, stream string) (kurrentdb.StreamState, error) {
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()
	rs, err := c.ReadStream(ctx, stream, kurrentdb.ReadStreamOptions{Direction: kurrentdb.Backwards, From: kurrentdb.End{}, RequiresLeader: true}, 1)
	if err != nil {
		if code(err) == kurrentdb.ErrorCodeResourceNotFound {
			return kurrentdb.NoStream{}, nil
		}
		return nil, err
	}
	defer rs.Close()
	e, err := rs.Recv()
	if errors.Is(err, io.EOF) {
		return kurrentdb.NoStream{}, nil
	}
	if err != nil {
		if code(err) == kurrentdb.ErrorCodeResourceNotFound {
			return kurrentdb.NoStream{}, nil
		}
		return nil, err
	}
	return kurrentdb.Revision(e.Event.EventNumber), nil
}

func find(c *kurrentdb.Client, stream string, id uuid.UUID) (int, uint64, error) {
	evs, err := readAll(c, stream, 10*time.Second)
	if err != nil {
		return 0, 0, err
	}
	n, rev := 0, uint64(0)
	for _, e := range evs {
		if e.ID == id {
			n++
			rev = e.Rev
		}
	}
	return n, rev, nil
}

func initCluster() int {
	end := time.Now().Add(280 * time.Second)
	for {
		err := func() error {
			c, err := cluster()
			if err != nil {
				return err
			}
			defer c.Close()
			ctx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
			defer cancel()
			_, err = c.AppendToStream(ctx, "hydo-init", kurrentdb.AppendToStreamOptions{StreamState: kurrentdb.Any{}}, evData("init", "0"))
			return err
		}()
		if err == nil {
			fmt.Println("the cluster takes appends")
			return 0
		}
		if time.Now().After(end) {
			fmt.Println("no leader in time:", err)
			return 1
		}
		fmt.Println("init:", err)
		time.Sleep(3 * time.Second)
	}
}

func shared(id string) int {
	end := time.Now().Add(time.Duration(deadline) * time.Second)
	c, err := cluster()
	if err != nil {
		record(journal, id, "unknown", "")
		fmt.Println("connect:", err)
		return 1
	}
	defer c.Close()
	e := evData("acct", id)
	unknown, tries, conflicts := false, 0, 0
	var last error
	for time.Now().Before(end) {
		tries++
		if unknown {
			// an earlier try may have written the event: never write it a second time
			n, rev, err := find(c, "acct", e.EventID)
			if err != nil {
				last = err
				time.Sleep(500 * time.Millisecond)
				continue
			}
			if n > 0 {
				record(journal, id, "ack", fmt.Sprintf("acct@%d", rev))
				fmt.Println("shared", id, "found at", rev, "after an unknown try")
				return 0
			}
		}
		exp, err := lastRevision(c, "acct")
		if err != nil {
			last = err
			time.Sleep(500 * time.Millisecond)
			continue
		}
		dl := 5 * time.Second
		ctx, cancel := context.WithTimeout(context.Background(), 6*time.Second)
		res, err := c.AppendToStream(ctx, "acct", kurrentdb.AppendToStreamOptions{StreamState: exp, Deadline: &dl}, e)
		cancel()
		if err == nil {
			record(journal, id, "ack", fmt.Sprintf("acct@%d", res.NextExpectedVersion))
			event("kurrentdb.shared_acked")
			fmt.Println("shared", id, "at", res.NextExpectedVersion, "tries", tries, "conflicts", conflicts)
			return 0
		}
		if conflict(err) {
			conflicts++
			event("kurrentdb.conflict")
			continue
		}
		last = err
		unknown = true
		if code(err) == kurrentdb.ErrorCodeConnectionClosed {
			c.Close()
			if nc, cerr := cluster(); cerr == nil {
				c = nc
			}
		}
		time.Sleep(500 * time.Millisecond)
	}
	record(journal, id, "unknown", "")
	fmt.Println("shared", id, "no answer:", last)
	return 1
}

func own(id string) int {
	end := time.Now().Add(time.Duration(deadline) * time.Second)
	c, err := cluster()
	if err != nil {
		record(journal, "o"+id, "unknown", "")
		fmt.Println("connect:", err)
		return 1
	}
	defer c.Close()
	e := evData("own", id)
	stream := "s-" + id
	var last error
	for time.Now().Before(end) {
		dl := 5 * time.Second
		ctx, cancel := context.WithTimeout(context.Background(), 6*time.Second)
		res, err := c.AppendToStream(ctx, stream, kurrentdb.AppendToStreamOptions{StreamState: kurrentdb.NoStream{}, Deadline: &dl}, e)
		cancel()
		if err == nil {
			record(journal, "o"+id, "ack", fmt.Sprintf("%s@%d", stream, res.NextExpectedVersion))
			event("kurrentdb.own_acked")
			return 0
		}
		if conflict(err) {
			// the stream exists: the same event id with the same expected state should have
			// been answered as written (idempotent); look for it
			n, rev, ferr := find(c, stream, e.EventID)
			if ferr == nil && n > 0 {
				record(journal, "o"+id, "ack", fmt.Sprintf("%s@%d", stream, rev))
				fmt.Println("own", id, "conflict on a retry, the event is at", rev)
				return 0
			}
			fmt.Println("own", id, "conflict, event not found:", err, ferr)
		}
		last = err
		if code(err) == kurrentdb.ErrorCodeConnectionClosed {
			c.Close()
			if nc, cerr := cluster(); cerr == nil {
				c = nc
			}
		}
		time.Sleep(500 * time.Millisecond)
	}
	record(journal, "o"+id, "unknown", "")
	fmt.Println("own", id, "no answer:", last)
	return 1
}

func leader() int {
	names := hostsByIP()
	for _, n := range nodes {
		r, err := httpc.Get("http://" + n + "/gossip")
		if err != nil {
			continue
		}
		var g struct {
			Members []struct {
				State   string `json:"state"`
				IsAlive bool   `json:"isAlive"`
				IP      string `json:"httpEndPointIp"`
				IP2     string `json:"internalHttpEndPointIp"`
			} `json:"members"`
		}
		err = json.NewDecoder(r.Body).Decode(&g)
		r.Body.Close()
		if err != nil {
			continue
		}
		for _, m := range g.Members {
			if m.State == "Leader" && m.IsAlive {
				for _, ip := range []string{m.IP, m.IP2} {
					if nm, ok := names[ip]; ok {
						fmt.Println(nm)
						return 0
					}
				}
				fmt.Println(m.IP)
				return 0
			}
		}
	}
	return 1
}

func hostsByIP() map[string]string {
	m := map[string]string{}
	for _, l := range readLines("/etc/hosts") {
		f := strings.Fields(l)
		if len(f) >= 2 && !strings.HasPrefix(f[0], "#") {
			if _, ok := m[f[0]]; !ok {
				m[f[0]] = f[1]
			}
		}
	}
	return m
}

func check() int {
	var acct []ev
	var c *kurrentdb.Client
	end := time.Now().Add(time.Duration(atoiDef(os.Getenv("KDC_CHECK_WAIT"), 420)) * time.Second)
	for {
		var err error
		// a client whose discovery failed stays closed: connect again on every try
		if c != nil {
			c.Close()
		}
		c, err = cluster()
		if err == nil {
			acct, err = readAll(c, "acct", 15*time.Second)
		}
		if err == nil {
			break
		}
		if time.Now().After(end) {
			fmt.Println("no answer:", err)
			return 2
		}
		time.Sleep(3 * time.Second)
	}
	defer c.Close()
	bad := 0
	where := map[uuid.UUID][]uint64{}
	for _, e := range acct {
		where[e.ID] = append(where[e.ID], e.Rev)
	}
	idl, oc, sid := outcomes(journal)
	nShared, nOwn := 0, 0
	var lost, moved, dup, ownBad []string
	for _, id := range idl {
		if strings.HasPrefix(id, "o") {
			oid := id[1:]
			evs, err := readAll(c, "s-"+oid, 10*time.Second)
			if err != nil {
				fmt.Println("read s-"+oid+":", err)
				return 2
			}
			mine := 0
			for _, e := range evs {
				if e.ID == evID("own", oid) {
					mine++
				}
			}
			if oc[id] == "ack" {
				nOwn++
				if mine != 1 || len(evs) != 1 {
					ownBad = append(ownBad, fmt.Sprintf("s-%s (%d events, %d of them its own)", oid, len(evs), mine))
				}
			} else if mine > 1 || len(evs) > 1 {
				ownBad = append(ownBad, fmt.Sprintf("s-%s (%d events, %d of them its own; not acknowledged)", oid, len(evs), mine))
			}
			continue
		}
		revs := where[evID("acct", id)]
		if len(revs) > 1 {
			dup = append(dup, fmt.Sprintf("e-%s at %v", id, revs))
		}
		if oc[id] != "ack" {
			continue
		}
		nShared++
		if len(revs) == 0 {
			lost = append(lost, fmt.Sprintf("e-%s (%s)", id, sid[id]))
		} else if fmt.Sprintf("acct@%d", revs[0]) != sid[id] {
			moved = append(moved, fmt.Sprintf("e-%s (acknowledged %s, found at %d)", id, sid[id], revs[0]))
		}
	}
	report := func(what string, l []string) {
		if len(l) > 0 {
			bad++
			fmt.Printf("%s: %s\n", what, strings.Join(l, ", "))
		}
	}
	report("acknowledged events missing from acct", lost)
	report("acknowledged events at another revision of acct", moved)
	report("events twice in acct", dup)
	report("own streams with a wrong content", ownBad)
	// Every node must hold the same acct once it caught up (reads from each node directly).
	var diverged, down []string
	nend := time.Now().Add(60 * time.Second)
	for _, n := range nodes {
		var got []ev
		var err error
		for {
			var nc *kurrentdb.Client
			if nc, err = node(n); err == nil {
				got, err = readAll(nc, "acct", 10*time.Second)
				nc.Close()
			}
			if err == nil && same(got, acct) {
				break
			}
			if time.Now().After(nend) {
				break
			}
			time.Sleep(3 * time.Second)
		}
		if err != nil {
			fmt.Println("node", n, "read:", err)
			down = append(down, n)
			continue
		}
		if !same(got, acct) {
			diverged = append(diverged, fmt.Sprintf("%s (%d events, the leader %d, first difference at %d)", n, len(got), len(acct), firstDiff(got, acct)))
		}
	}
	report("nodes whose acct differs from the leader's", diverged)
	report("nodes that never answered a read after the faults", down)
	fmt.Printf("%d acknowledged appends to acct, %d events in acct, %d acknowledged own streams, %d lost, %d moved, %d twice, %d wrong own streams, %d diverged nodes\n",
		nShared, len(acct), nOwn, len(lost), len(moved), len(dup), len(ownBad), len(diverged))
	if bad > 0 {
		return 1
	}
	return 0
}

func same(a, b []ev) bool {
	return len(a) == len(b) && firstDiff(a, b) == len(a)
}

func firstDiff(a, b []ev) int {
	i := 0
	for ; i < len(a) && i < len(b); i++ {
		if a[i] != b[i] {
			return i
		}
	}
	return i
}
