// fkc: the test client of the Faktory example, for hydo's workload. It speaks Faktory's work
// protocol (TCP port 7419, version 2, with the password hash) and records every operation as a
// HYDO-HIST record of the messages history "jobs".
//
//	fkc push <id>       push one job (PUSH); the job's jid is hydo-job-<id>, its argument <id>
//	fkc work <proc>     fetch one job (FETCH), work 2 s, then acknowledge it (ACK); one in three
//	                    commands works (HYDO_SEED), so that a backlog builds up
//	fkc drain           take every job left, then read back each pushed id's final state
//	fkc ready           exit 0 when Faktory answers HELLO
//	fkc info            print Faktory's INFO
package main

import (
	"bufio"
	"crypto/sha256"
	"encoding/json"
	"fmt"
	"net"
	"os"
	"strconv"
	"strings"
	"time"
)

var addr = envDef("FKC_ADDR", "faktory:7419")

const (
	password = "hydo-faktory-pass"
	queue    = "hydo"
	hist     = "jobs"
)

var (
	journal = envDef("FKC_DIR", "/data/fkc") + "/outcomes"
	doneLog = envDef("FKC_DIR", "/data/fkc") + "/done"
	// the jobs whose ACK got no answer: Faktory may have taken it
	ackUnknown = envDef("FKC_DIR", "/data/fkc") + "/ack-unknown"
)

func main() {
	if len(os.Args) < 2 {
		fmt.Fprintln(os.Stderr, "usage: fkc push <id> | work <proc> | drain | ready | info")
		os.Exit(2)
	}
	switch os.Args[1] {
	case "push":
		os.Exit(push(os.Args[2]))
	case "work":
		os.Exit(work(atoiDef(os.Args[2], 0)))
	case "drain":
		os.Exit(drain())
	case "ready":
		c, err := dial("ready", 2*time.Second)
		if err != nil {
			fmt.Println(err)
			os.Exit(1)
		}
		c.close()
	case "info":
		c, err := dial("", 3*time.Second)
		if err != nil {
			fmt.Println(err)
			os.Exit(1)
		}
		s, err := c.bulk("INFO")
		fmt.Println(s, err)
	default:
		os.Exit(2)
	}
}

// conn is one connection of the work protocol.
type conn struct {
	c net.Conn
	r *bufio.Reader
}

func hash(pwd, salt string, n int) string {
	h := sha256.Sum256([]byte(pwd + salt))
	for i := 1; i < n; i++ {
		h = sha256.Sum256(h[:])
	}
	return fmt.Sprintf("%x", h)
}

// dial connects and says HELLO; a worker (wid != "") names itself.
func dial(wid string, timeout time.Duration) (*conn, error) {
	nc, err := net.DialTimeout("tcp", addr, timeout)
	if err != nil {
		return nil, err
	}
	c := &conn{c: nc, r: bufio.NewReader(nc)}
	c.c.SetDeadline(time.Now().Add(timeout))
	hi, err := c.line()
	if err != nil {
		c.close()
		return nil, fmt.Errorf("HI: %w", err)
	}
	if !strings.HasPrefix(hi, "+HI ") {
		c.close()
		return nil, fmt.Errorf("HI: %q", hi)
	}
	var h struct {
		V int    `json:"v"`
		I int    `json:"i"`
		S string `json:"s"`
	}
	json.Unmarshal([]byte(hi[4:]), &h)
	hello := map[string]any{"v": 2, "hostname": "hydo", "pid": os.Getpid()}
	if wid != "" {
		hello["wid"] = wid
		hello["labels"] = []string{"hydo"}
	}
	if h.S != "" {
		hello["pwdhash"] = hash(password, h.S, max(h.I, 1))
	}
	b, _ := json.Marshal(hello)
	if err := c.ok("HELLO " + string(b)); err != nil {
		c.close()
		return nil, fmt.Errorf("HELLO: %w", err)
	}
	return c, nil
}

func (c *conn) close() { c.c.Close() }

func (c *conn) line() (string, error) {
	s, err := c.r.ReadString('\n')
	return strings.TrimRight(s, "\r\n"), err
}

func (c *conn) send(cmd string) error {
	_, err := c.c.Write([]byte(cmd + "\r\n"))
	return err
}

// errAnswer is an -ERR answer: Faktory refused the command.
type errAnswer struct{ msg string }

func (e errAnswer) Error() string { return "-ERR " + e.msg }

// ok sends a command whose answer is +OK.
func (c *conn) ok(cmd string) error {
	if err := c.send(cmd); err != nil {
		return err
	}
	s, err := c.line()
	if err != nil {
		return err
	}
	if strings.HasPrefix(s, "-") {
		return errAnswer{strings.TrimPrefix(strings.TrimPrefix(s, "-"), "ERR ")}
	}
	if s != "+OK" {
		return fmt.Errorf("answer %q", s)
	}
	return nil
}

// bulk sends a command whose answer is a bulk string ($-1: none).
func (c *conn) bulk(cmd string) (string, error) {
	if err := c.send(cmd); err != nil {
		return "", err
	}
	s, err := c.line()
	if err != nil {
		return "", err
	}
	if strings.HasPrefix(s, "-") {
		return "", errAnswer{strings.TrimPrefix(strings.TrimPrefix(s, "-"), "ERR ")}
	}
	if strings.HasPrefix(s, "+") {
		return s[1:], nil
	}
	if !strings.HasPrefix(s, "$") {
		return "", fmt.Errorf("answer %q", s)
	}
	n, _ := strconv.Atoi(s[1:])
	if n < 0 {
		return "", nil
	}
	buf := make([]byte, n+2)
	if _, err := ioReadFull(c.r, buf); err != nil {
		return "", err
	}
	return string(buf[:n]), nil
}

func ioReadFull(r *bufio.Reader, b []byte) (int, error) {
	n := 0
	for n < len(b) {
		m, err := r.Read(b[n:])
		n += m
		if err != nil {
			return n, err
		}
	}
	return n, nil
}

func jid(id string) string { return "hydo-job-" + id }

func idOf(j string) string { return strings.TrimPrefix(j, "hydo-job-") }

func push(id string) int {
	proc := cmdID()
	hrec(hist, proc, "invoke", "send", queue, id)
	appendLine(os.Getenv("HYDO_OUTCOMES"), id+" unknown")
	c, err := dial("", 5*time.Second)
	if err != nil {
		// no connection: the push was not sent
		hrec(hist, proc, "fail", "send", queue, id)
		record(journal, id, "failed", "")
		fmt.Println("push", id, err)
		return 1
	}
	defer c.close()
	job, _ := json.Marshal(map[string]any{
		"jid": jid(id), "jobtype": "hydo", "queue": queue, "args": []string{id},
		"reserve_for": 60, "retry": 25,
	})
	c.c.SetDeadline(time.Now().Add(5 * time.Second))
	err = c.ok("PUSH " + string(job))
	switch {
	case err == nil:
		hrec(hist, proc, "ok", "send", queue, id+";o="+enc(jid(id)))
		record(journal, id, "ack", jid(id))
		event("fk.push_acked")
		return 0
	case isErrAnswer(err):
		hrec(hist, proc, "fail", "send", queue, id)
		record(journal, id, "failed", "")
	default:
		hrec(hist, proc, "info", "send", queue, id)
		record(journal, id, "unknown", "")
	}
	fmt.Println("push", id, err)
	return 1
}

func isErrAnswer(err error) bool { _, ok := err.(errAnswer); return ok }

type job struct {
	Jid     string   `json:"jid"`
	Args    []string `json:"args"`
	Failure *struct {
		RetryCount int `json:"retry_count"`
	} `json:"failure"`
}

func (j job) item() string {
	n := 1
	if j.Failure != nil {
		n = j.Failure.RetryCount + 2
	}
	return fmt.Sprintf("%s;h=%s;n=%d", idOf(j.Jid), enc(j.Jid), n)
}

// fetch takes one job of the queue: nil when the queue is empty.
func (c *conn) fetch() (*job, error) {
	s, err := c.bulk("FETCH " + queue)
	if err != nil || s == "" {
		return nil, err
	}
	var j job
	if err := json.Unmarshal([]byte(s), &j); err != nil {
		return nil, fmt.Errorf("job %q: %w", s, err)
	}
	return &j, nil
}

func work(p int) int {
	// Two in three work commands take nothing: the workers are slower than the pushes, so jobs
	// wait in the queue, as they do when a queue has a backlog.
	if n := atoiDef(os.Getenv("HYDO_SEED"), 0); n%3 != 0 && os.Getenv("FKC_EVERY") == "" {
		return 0
	}
	proc := 50000 + p
	wid := fmt.Sprintf("hydo-w%d", p)
	hrec(hist, proc, "invoke", "recv", queue, "-")
	c, err := dial(wid, 5*time.Second)
	if err != nil {
		hrec(hist, proc, "info", "recv", queue, "-")
		return 1
	}
	defer c.close()
	c.c.SetDeadline(time.Now().Add(5 * time.Second))
	j, err := c.fetch()
	if err != nil {
		hrec(hist, proc, "info", "recv", queue, "-")
		return 1
	}
	if j == nil {
		hrec(hist, proc, "ok", "recv", queue, "-")
		return 0
	}
	hrec(hist, proc, "ok", "recv", queue, "-", j.item())
	event("fk.job_fetched")
	time.Sleep(2 * time.Second) // the work
	return ack(c, proc, j)
}

func ack(c *conn, proc int, j *job) int {
	hrec(hist, proc, "invoke", "ack", queue, "-", j.item())
	b, _ := json.Marshal(map[string]string{"jid": j.Jid})
	c.c.SetDeadline(time.Now().Add(5 * time.Second))
	err := c.ok("ACK " + string(b))
	switch {
	case err == nil:
		hrec(hist, proc, "ok", "ack", queue, "-", j.item())
		appendSynced(doneLog, idOf(j.Jid))
		return 0
	case isErrAnswer(err):
		hrec(hist, proc, "fail", "ack", queue, "-", j.item())
	default:
		hrec(hist, proc, "info", "ack", queue, "-", j.item())
		appendSynced(ackUnknown, idOf(j.Jid))
	}
	fmt.Println("ack", j.Jid, err)
	return 1
}

// pending reads INFO: the jobs in the queue, the retries, the scheduled jobs and the reservations
// (-1 when INFO cannot be read).
func pending(c *conn) int {
	s, err := c.bulk("INFO")
	if err != nil {
		return -1
	}
	var info struct {
		Faktory struct {
			Queues map[string]int `json:"queues"`
			Tasks  map[string]struct {
				Size int `json:"size"`
			} `json:"tasks"`
		} `json:"faktory"`
	}
	if json.Unmarshal([]byte(s), &info) != nil {
		return -1
	}
	n := info.Faktory.Queues[queue]
	for k, t := range info.Faktory.Tasks {
		switch strings.ToLower(k) {
		case "retries", "scheduled", "busy", "working":
			n += t.Size
		}
	}
	return n
}

func drain() int {
	const proc = 100000
	// The queue is the jobs' only queue and exists before the first push: the group "-".
	hrec(hist, proc, "invoke", "sub", queue, "-", "from=start")
	hrec(hist, proc, "ok", "sub", queue, "-", "from=start")
	deadline := uptime() + 240
	last := uptime()
	var c *conn
	for uptime() < deadline {
		if c == nil {
			nc, err := dial("hydo-drain", 5*time.Second)
			if err != nil {
				last = uptime()
				time.Sleep(time.Second)
				continue
			}
			c = nc
		}
		c.c.SetDeadline(time.Now().Add(10 * time.Second))
		// a job that failed (an expired reservation) waits in the retry set: take it now
		c.ok(`MUTATE {"cmd":"requeue","target":"retry","filter":{"jobtype":"hydo"}}`)
		hrec(hist, proc, "invoke", "recv", queue, "-")
		j, err := c.fetch()
		if err != nil {
			hrec(hist, proc, "info", "recv", queue, "-")
			c.close()
			c = nil
			last = uptime()
			continue
		}
		if j == nil {
			hrec(hist, proc, "ok", "recv", queue, "-")
			n := pending(c)
			quiet := uptime() - last
			if (n == 0 && quiet >= 5) || quiet >= 90 {
				hrec(hist, proc, "ok", "drained", queue, "-")
				break
			}
			time.Sleep(2 * time.Second)
			continue
		}
		last = uptime()
		hrec(hist, proc, "ok", "recv", queue, "-", j.item())
		ack(c, proc, j)
	}
	if c != nil {
		c.close()
	}
	if uptime() >= deadline {
		fmt.Println("drain: the queue did not empty within the deadline")
		return 1
	}
	readBack()
	return 0
}

// readBack writes one status record per pushed id: s=ok and f=1 when a worker acknowledged the
// job, s=info and f=0 when none did. A job whose ACK got no answer and that no worker finished
// later is left out: Faktory may have taken that ACK, so its final state is unknown.
func readBack() {
	ids, _, _ := outcomes(journal)
	done, unknown := lineSet(doneLog), lineSet(ackUnknown)
	var inv, items []string
	for _, id := range ids {
		if unknown[id] && !done[id] {
			continue
		}
		inv = append(inv, id)
		if done[id] {
			items = append(items, id+";s=ok;f=1")
		} else {
			items = append(items, id+";s=info;f=0")
		}
	}
	const proc = 100001
	for i := 0; i < len(inv); i += 20 {
		j := min(i+20, len(inv))
		hrec(hist, proc, "invoke", append([]string{"status", queue}, inv[i:j]...)...)
		hrec(hist, proc, "ok", append([]string{"status", queue}, items[i:j]...)...)
	}
}
