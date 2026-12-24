// The helpers that every command of the client shares: the history records, the outcome files and
// a journal on the data disk that survives a power cut.
package main

import (
	"fmt"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"syscall"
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

// appendSynced appends a line and syncs the file and its folder: a read-back after a power cut
// needs it.
func appendSynced(path, line string) {
	os.MkdirAll(filepath.Dir(path), 0o755)
	f, err := os.OpenFile(path, os.O_WRONLY|os.O_APPEND|os.O_CREATE, 0o644)
	if err != nil {
		return
	}
	f.WriteString(line + "\n")
	f.Sync()
	f.Close()
	if d, err := os.Open(filepath.Dir(path)); err == nil {
		syscall.Fsync(int(d.Fd()))
		d.Close()
	}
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

func lineSet(path string) map[string]bool {
	m := map[string]bool{}
	for _, l := range readLines(path) {
		m[l] = true
	}
	return m
}

func uptimeNs() string {
	var ts syscall.Timespec
	// CLOCK_MONOTONIC (1): the history's times
	if _, _, e := syscall.Syscall(syscall.SYS_CLOCK_GETTIME, 1, uintptr(ptr(&ts)), 0); e != 0 {
		return "-"
	}
	return strconv.FormatInt(ts.Nano(), 10)
}

func uptime() float64 {
	b, _ := os.ReadFile("/proc/uptime")
	var u float64
	fmt.Sscanf(string(b), "%f", &u)
	return u
}

// hrec writes one HYDO-HIST record to the console.
func hrec(hist string, proc any, typ string, args ...string) {
	f, err := os.OpenFile("/dev/console", os.O_WRONLY|os.O_APPEND, 0o644)
	if err != nil {
		return
	}
	defer f.Close()
	fmt.Fprintf(f, "HYDO-HIST %s %v %s %s %s\n", hist, proc, typ, uptimeNs(), strings.Join(args, " "))
}

// event writes an SDK assertion record of the type sometimes: the event of a reaction.
func event(id string) {
	f, err := os.OpenFile("/dev/console", os.O_WRONLY, 0)
	if err != nil {
		return
	}
	defer f.Close()
	fmt.Fprintf(f, "HYDO-ASSERT {\"t\":\"sometimes\",\"id\":%q,\"ok\":true}\n", id)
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

// outcomes reads the last outcome of each id: the carried $HYDO_OUTCOMES, then the client's synced
// journal; a certain outcome is never replaced by unknown. It keeps the ids in their first order.
func outcomes(journal string) ([]string, map[string]string, map[string]string) {
	var ids []string
	oc, sid := map[string]string{}, map[string]string{}
	for _, l := range append(readLines(os.Getenv("HYDO_OUTCOMES")), readLines(journal)...) {
		f := strings.Fields(l)
		if len(f) < 2 || strings.HasPrefix(f[0], "@") {
			continue
		}
		prev, seen := oc[f[0]]
		if !seen {
			ids = append(ids, f[0])
		}
		if len(f) >= 3 {
			sid[f[0]] = f[2]
		}
		if f[1] == "unknown" && seen && prev != "unknown" {
			continue
		}
		oc[f[0]] = f[1]
	}
	return ids, oc, sid
}

// record keeps one outcome: in the client's journal (synced first, so that a write answered just
// before a power cut is judged), $HYDO_OUTCOMES and $HYDO_ACKED.
func record(journal, id, oc, sysID string) {
	appendSynced(journal, strings.TrimSpace(id+" "+oc+" "+sysID))
	appendLine(os.Getenv("HYDO_OUTCOMES"), id+" "+oc)
	if oc == "ack" {
		appendLine(os.Getenv("HYDO_ACKED"), id)
	}
}
