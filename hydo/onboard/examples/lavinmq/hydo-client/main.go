// lmc: the test client of the LavinMQ example, for hydo's workload, and the consumers.
//
//	lmc init         declare the durable queue q (through any node; followers proxy to the leader)
//	lmc pub <id>     publish 5 persistent messages p<id>.1..5 to q with publisher confirms, through
//	                 node n<id mod 3 + 1>; each confirmed message is acknowledged
//	lmc txpub <id>   publish 3 persistent messages t<id>.1..3 to q in one AMQP transaction
//	                 (tx.select, tx.commit) through node n<id mod 3 + 1>; acknowledged when the
//	                 commit is answered
//	lmc cons         a consumer: reads q (manual acknowledgements, prefetch 10) through n1, n2, n3
//	                 in turn, appends "<message id> <redelivered> <boot id>" to $LMC_FX (synced)
//	                 before it acknowledges, and reconnects after any error
//	lmc check        the final check: the consumers received every confirmed message
//	lmc leader       print the leader's service name (etcd's election lavinmq/leader)
//	lmc ready <node> exit 0 when the node takes an AMQP connection
package main

import (
	"bytes"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"os"
	"sort"
	"strconv"
	"strings"
	"time"

	amqp "github.com/rabbitmq/amqp091-go"
)

var (
	nodes   = strings.Split(envDef("LMC_NODES", "n1,n2,n3"), ",")
	etcds   = strings.Split(envDef("LMC_ETCD", "etcd1:2379,etcd2:2379,etcd3:2379"), ",")
	dir     = envDef("LMC_DIR", "/data/lmc")
	fxDir   = envDef("LMC_FXDIR", "/data/vol/fx")
	queue   = envDef("LMC_QUEUE", "q")
	perPub  = atoiDef(os.Getenv("LMC_PER_PUB"), 5)
	journal = dir + "/outcomes"
	httpc   = &http.Client{Timeout: 5 * time.Second}
)

func main() {
	if len(os.Args) < 2 {
		fmt.Fprintln(os.Stderr, "usage: lmc init | pub <id> | cons | check | leader | ready <node>")
		os.Exit(2)
	}
	switch os.Args[1] {
	case "init":
		os.Exit(initQ())
	case "pub":
		os.Exit(pub(os.Args[2]))
	case "txpub":
		os.Exit(txpub(os.Args[2]))
	case "cons":
		cons()
	case "check":
		os.Exit(check())
	case "leader":
		l := leader()
		if l == "" {
			os.Exit(1)
		}
		fmt.Println(l)
	case "ready":
		c, err := dial(os.Args[2])
		if err != nil {
			fmt.Println("not ready", err)
			os.Exit(1)
		}
		c.Close()
	default:
		os.Exit(2)
	}
}

func dial(node string) (*amqp.Connection, error) {
	return amqp.DialConfig("amqp://guest:guest@"+node+":5672/", amqp.Config{
		Dial:      amqp.DefaultDial(5 * time.Second),
		Heartbeat: 5 * time.Second,
	})
}

func declare(ch *amqp.Channel) error {
	_, err := ch.QueueDeclare(queue, true, false, false, false, nil)
	return err
}

func initQ() int {
	end := time.Now().Add(280 * time.Second)
	for i := 0; time.Now().Before(end); i++ {
		c, err := dial(nodes[i%len(nodes)])
		if err == nil {
			ch, err2 := c.Channel()
			if err2 == nil {
				err2 = declare(ch)
			}
			c.Close()
			if err2 == nil {
				return 0
			}
			err = err2
		}
		fmt.Println("init:", err)
		time.Sleep(2 * time.Second)
	}
	return 1
}

func pub(id string) int {
	n := atoiDef(id, 0)
	node := nodes[n%len(nodes)]
	ids := make([]string, perPub)
	for k := range ids {
		ids[k] = fmt.Sprintf("p%s.%d", id, k+1)
	}
	fail := func(oc string, why any) int {
		for _, m := range ids {
			record(journal, m, oc, "")
		}
		fmt.Println("pub", id, node, oc, why)
		return 1
	}
	c, err := dial(node)
	if err != nil {
		return fail("failed", err) // no connection: nothing was sent
	}
	defer c.Close()
	ch, err := c.Channel()
	if err != nil {
		return fail("failed", err)
	}
	if err := ch.Confirm(false); err != nil {
		return fail("failed", err)
	}
	conf := ch.NotifyPublish(make(chan amqp.Confirmation, perPub))
	for _, m := range ids {
		err := ch.Publish("", queue, false, false, amqp.Publishing{
			DeliveryMode: amqp.Persistent, MessageId: m, Body: []byte(m),
		})
		if err != nil {
			return fail("unknown", err)
		}
	}
	got := map[uint64]bool{}
	timeout := time.After(20 * time.Second)
	acked := 0
	for len(got) < perPub {
		select {
		case cf, ok := <-conf:
			if !ok {
				goto done
			}
			got[cf.DeliveryTag] = cf.Ack
		case <-timeout:
			goto done
		}
	}
done:
	for k, m := range ids {
		ack, seen := got[uint64(k+1)]
		switch {
		case seen && ack:
			record(journal, m, "ack", "")
			acked++
		case seen:
			record(journal, m, "failed", "") // nacked
		default:
			record(journal, m, "unknown", "")
		}
	}
	if acked > 0 {
		event("lavinmq.confirmed")
	}
	if acked < perPub {
		fmt.Println("pub", id, node, "confirmed", acked, "of", perPub)
		return 1
	}
	return 0
}

func txpub(id string) int {
	n := atoiDef(id, 0)
	node := nodes[n%len(nodes)]
	tx := "t" + id
	c, err := dial(node)
	if err != nil {
		record(journal, tx, "failed", "")
		fmt.Println("txpub", id, node, err)
		return 1
	}
	defer c.Close()
	ch, err := c.Channel()
	if err == nil {
		err = ch.Tx()
	}
	if err != nil {
		record(journal, tx, "failed", "")
		fmt.Println("txpub", id, node, err)
		return 1
	}
	for k := 1; k <= 3; k++ {
		m := fmt.Sprintf("%s.%d", tx, k)
		if err := ch.Publish("", queue, false, false, amqp.Publishing{DeliveryMode: amqp.Persistent, MessageId: m, Body: []byte(m)}); err != nil {
			record(journal, tx, "failed", "") // nothing was committed
			fmt.Println("txpub", id, node, err)
			return 1
		}
	}
	done := make(chan error, 1)
	go func() { done <- ch.TxCommit() }()
	select {
	case err = <-done:
	case <-time.After(20 * time.Second):
		err = fmt.Errorf("no answer to tx.commit in 20 s")
	}
	if err != nil {
		record(journal, tx, "unknown", "")
		fmt.Println("txpub", id, node, err)
		return 1
	}
	record(journal, tx, "ack", "")
	event("lavinmq.tx_committed")
	return 0
}

func bootID() string {
	b, _ := os.ReadFile("/proc/sys/kernel/random/boot_id")
	return strings.TrimSpace(string(b))
}

func cons() {
	fx := envDef("LMC_FX", "/fx/c")
	boot := bootID()
	for i := 0; ; i++ {
		node := nodes[i%len(nodes)]
		err := consumeOnce(node, fx, boot)
		fmt.Println("cons:", node, err)
		time.Sleep(time.Second)
	}
}

func consumeOnce(node, fx, boot string) error {
	c, err := dial(node)
	if err != nil {
		return err
	}
	defer c.Close()
	ch, err := c.Channel()
	if err != nil {
		return err
	}
	if err := declare(ch); err != nil {
		return err
	}
	if err := ch.Qos(10, 0, false); err != nil {
		return err
	}
	ds, err := ch.Consume(queue, "", false, false, false, false, nil)
	if err != nil {
		return err
	}
	closed := c.NotifyClose(make(chan *amqp.Error, 1))
	for {
		select {
		case d, ok := <-ds:
			if !ok {
				return fmt.Errorf("deliveries closed")
			}
			appendSynced(fx, fmt.Sprintf("%s %v %s %d", d.MessageId, d.Redelivered, boot, time.Now().UnixNano()))
			if err := d.Ack(false); err != nil {
				return err
			}
		case e := <-closed:
			return fmt.Errorf("connection closed: %v", e)
		}
	}
}

func received() (map[string]int, int) {
	got := map[string]int{}
	redel := 0
	ents, _ := os.ReadDir(fxDir)
	for _, e := range ents {
		for _, l := range readLines(fxDir + "/" + e.Name()) {
			f := strings.Fields(l)
			if len(f) < 3 || !(strings.HasPrefix(f[0], "p") || strings.HasPrefix(f[0], "t")) {
				continue
			}
			got[f[0]]++
			if f[1] == "true" {
				redel++
			}
		}
	}
	return got, redel
}

// queueDepth asks the management API of each node (a follower proxies it) for q's ready and
// unacknowledged messages.
func queueDepth() (int, int, string) {
	for _, n := range nodes {
		req, _ := http.NewRequest("GET", "http://"+n+":15672/api/queues/%2F/"+queue, nil)
		req.SetBasicAuth("guest", "guest")
		r, err := httpc.Do(req)
		if err != nil {
			continue
		}
		b, _ := io.ReadAll(r.Body)
		r.Body.Close()
		var q struct {
			Ready   int `json:"messages_ready"`
			Unacked int `json:"messages_unacknowledged"`
		}
		if r.StatusCode == 200 && json.Unmarshal(b, &q) == nil {
			return q.Ready, q.Unacked, n
		}
	}
	return -1, -1, ""
}

func check() int {
	ids, oc, _ := outcomes(journal)
	var acked []string
	nUnknown := 0
	var txAcked, txUnknown []string
	for _, id := range ids {
		if strings.HasPrefix(id, "t") {
			switch oc[id] {
			case "ack":
				txAcked = append(txAcked, id)
			case "unknown":
				txUnknown = append(txUnknown, id)
			}
			continue
		}
		switch oc[id] {
		case "ack":
			acked = append(acked, id)
		case "unknown":
			nUnknown++
		}
	}
	for _, t := range txAcked {
		for k := 1; k <= 3; k++ {
			acked = append(acked, fmt.Sprintf("%s.%d", t, k))
		}
	}
	// wait until the consumers received every confirmed message and the queue is empty
	end := time.Now().Add(300 * time.Second)
	var missing []string
	var got map[string]int
	redel := 0
	ready, unacked, via := -1, -1, ""
	for {
		got, redel = received()
		missing = missing[:0]
		for _, id := range acked {
			if got[id] == 0 {
				missing = append(missing, id)
			}
		}
		ready, unacked, via = queueDepth()
		if (len(missing) == 0 && ready == 0 && unacked == 0) || time.Now().After(end) {
			break
		}
		time.Sleep(3 * time.Second)
	}
	twice := 0
	for _, n := range got {
		if n > 1 {
			twice++
		}
	}
	bad := 0
	if len(missing) > 0 {
		bad++
		sort.Slice(missing, func(i, j int) bool { return natLess(missing[i], missing[j]) })
		fmt.Printf("confirmed messages that no consumer received in 300 s: %s (queue: %d ready, %d unacknowledged, via %s; leader %s)\n",
			strings.Join(missing, ", "), ready, unacked, via, leader())
	}
	if ready < 0 {
		fmt.Println("no node's management API answered (the queue's depth is unknown)")
	}
	// a transaction is atomic: all of its 3 messages arrive, or none (an unanswered commit)
	var partial []string
	for _, t := range append(append([]string{}, txAcked...), txUnknown...) {
		k := 0
		for i := 1; i <= 3; i++ {
			if got[fmt.Sprintf("%s.%d", t, i)] > 0 {
				k++
			}
		}
		if k != 0 && k != 3 {
			partial = append(partial, fmt.Sprintf("%s (%d of 3, %s)", t, k, oc[t]))
		}
	}
	if len(partial) > 0 {
		bad++
		fmt.Printf("transactions that arrived in part: %s\n", strings.Join(partial, ", "))
	}
	fmt.Printf("%d committed transactions (%d unknown), %d partial; ", len(txAcked), len(txUnknown), len(partial))
	fmt.Printf("%d confirmed messages (%d unknown), %d received, %d missing, %d received more than once, %d redelivered deliveries, queue %d ready %d unacknowledged\n",
		len(acked), nUnknown, len(got), len(missing), twice, redel, ready, unacked)
	if bad > 0 {
		return 1
	}
	return 0
}

func natLess(a, b string) bool {
	pa, pb := strings.SplitN(a[1:], ".", 2), strings.SplitN(b[1:], ".", 2)
	x, _ := strconv.Atoi(pa[0])
	y, _ := strconv.Atoi(pb[0])
	if x != y {
		return x < y
	}
	return a < b
}

// leader asks etcd for the election lavinmq/leader; its value is the leader's advertised URI
// tcp://n<i>:5679?...
func leader() string {
	body, _ := json.Marshal(map[string]string{"name": base64.StdEncoding.EncodeToString([]byte("lavinmq/leader"))})
	for _, e := range etcds {
		r, err := httpc.Post("http://"+e+"/v3/election/leader", "application/json", bytes.NewReader(body))
		if err != nil {
			continue
		}
		b, _ := io.ReadAll(r.Body)
		r.Body.Close()
		var m struct {
			KV struct {
				Value string `json:"value"`
			} `json:"kv"`
		}
		if json.Unmarshal(b, &m) != nil || m.KV.Value == "" {
			continue
		}
		v, _ := base64.StdEncoding.DecodeString(m.KV.Value)
		s := strings.TrimPrefix(string(v), "tcp://")
		if i := strings.IndexAny(s, ":?/"); i >= 0 {
			s = s[:i]
		}
		return s
	}
	return ""
}
