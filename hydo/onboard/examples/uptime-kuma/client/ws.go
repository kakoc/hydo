// A Socket.IO client of version 4 over a WebSocket (RFC 6455) without dependencies: enough for
// Uptime Kuma's events with an acknowledgement and the events that the server sends by itself.
//
// Engine.IO packets are text frames: "0{...}" opens, "2" is the server's ping (answered "3"),
// "4..." carries a Socket.IO packet. Socket.IO packets: "40" connects to the namespace /,
// "42<id>[name, args...]" is an event (with an acknowledgement id), "43<id>[args...]" the answer.
package main

import (
	"bufio"
	"crypto/rand"
	"encoding/base64"
	"encoding/binary"
	"encoding/json"
	"fmt"
	"io"
	"net"
	"strconv"
	"strings"
	"time"
)

type sio struct {
	c      net.Conn
	r      *bufio.Reader
	next   int
	events map[string]any // the last payload of each event that the server sent
	dead   time.Duration
}

func dialSIO(addr string, timeout time.Duration) (*sio, error) {
	c, err := net.DialTimeout("tcp", addr, 10*time.Second)
	if err != nil {
		return nil, err
	}
	s := &sio{c: c, r: bufio.NewReader(c), events: map[string]any{}, dead: timeout}
	c.SetDeadline(time.Now().Add(timeout))
	k := make([]byte, 16)
	rand.Read(k)
	req := "GET /socket.io/?EIO=4&transport=websocket HTTP/1.1\r\nHost: " + addr +
		"\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: " +
		base64.StdEncoding.EncodeToString(k) + "\r\nSec-WebSocket-Version: 13\r\n\r\n"
	if _, err := c.Write([]byte(req)); err != nil {
		c.Close()
		return nil, err
	}
	status, err := s.r.ReadString('\n')
	if err != nil {
		c.Close()
		return nil, err
	}
	if !strings.Contains(status, " 101 ") {
		c.Close()
		return nil, fmt.Errorf("websocket: %s", strings.TrimSpace(status))
	}
	for {
		l, err := s.r.ReadString('\n')
		if err != nil {
			c.Close()
			return nil, err
		}
		if strings.TrimSpace(l) == "" {
			break
		}
	}
	// the Engine.IO open packet, then the namespace's connect
	p, err := s.readPacket()
	if err != nil || !strings.HasPrefix(p, "0") {
		c.Close()
		return nil, fmt.Errorf("engine.io open: %q %v", p, err)
	}
	if err := s.writeText("40"); err != nil {
		c.Close()
		return nil, err
	}
	for {
		p, err := s.readPacket()
		if err != nil {
			c.Close()
			return nil, err
		}
		if strings.HasPrefix(p, "40") {
			// Uptime Kuma registers its event handlers only after it sent the event info
			// (server.js, io.on("connection"): await sendInfo, then socket.on(...)); an event
			// sent before that is dropped
			if _, err := s.waitEvent("info", timeout); err != nil {
				c.Close()
				return nil, err
			}
			return s, nil
		}
		if strings.HasPrefix(p, "44") {
			c.Close()
			return nil, fmt.Errorf("socket.io connect refused: %s", p)
		}
		s.note(p)
	}
}

func (s *sio) close() { s.c.Close() }

func (s *sio) writeText(t string) error {
	p := []byte(t)
	h := []byte{0x81}
	switch n := len(p); {
	case n < 126:
		h = append(h, 0x80|byte(n))
	case n < 65536:
		h = append(h, 0x80|126, byte(n>>8), byte(n))
	default:
		h = append(h, 0x80|127)
		h = binary.BigEndian.AppendUint64(h, uint64(n))
	}
	m := make([]byte, 4)
	rand.Read(m)
	h = append(h, m...)
	for i := range p {
		p[i] ^= m[i%4]
	}
	_, err := s.c.Write(append(h, p...))
	return err
}

// readFrame reads one message (continuation frames joined); it answers pings and stops at a close.
func (s *sio) readFrame() (string, error) {
	var msg []byte
	for {
		var h [2]byte
		if _, err := io.ReadFull(s.r, h[:]); err != nil {
			return "", err
		}
		fin, opcode := h[0]&0x80 != 0, h[0]&0x0f
		n := uint64(h[1] & 0x7f)
		switch n {
		case 126:
			var b [2]byte
			if _, err := io.ReadFull(s.r, b[:]); err != nil {
				return "", err
			}
			n = uint64(binary.BigEndian.Uint16(b[:]))
		case 127:
			var b [8]byte
			if _, err := io.ReadFull(s.r, b[:]); err != nil {
				return "", err
			}
			n = binary.BigEndian.Uint64(b[:])
		}
		var mask [4]byte
		if h[1]&0x80 != 0 {
			if _, err := io.ReadFull(s.r, mask[:]); err != nil {
				return "", err
			}
		}
		p := make([]byte, n)
		if _, err := io.ReadFull(s.r, p); err != nil {
			return "", err
		}
		if h[1]&0x80 != 0 {
			for i := range p {
				p[i] ^= mask[i%4]
			}
		}
		switch opcode {
		case 8:
			return "", fmt.Errorf("websocket closed by the server")
		case 9:
			s.c.Write(append([]byte{0x8a, 0x80 | byte(len(p)), 0, 0, 0, 0}, p...))
			continue
		case 10:
			continue
		}
		msg = append(msg, p...)
		if fin {
			return string(msg), nil
		}
	}
}

// readPacket returns the next Engine.IO packet that is not a ping (a ping is answered): "0..."
// opens, "4..." carries a Socket.IO packet.
func (s *sio) readPacket() (string, error) {
	for {
		f, err := s.readFrame()
		if err != nil {
			return "", err
		}
		if f == "2" {
			if err := s.writeText("3"); err != nil {
				return "", err
			}
			continue
		}
		if f == "1" {
			return "", fmt.Errorf("engine.io closed by the server")
		}
		if strings.HasPrefix(f, "4") || strings.HasPrefix(f, "0") {
			return f, nil
		}
	}
}

// note keeps an event that the server sent by itself: "42[name, payload]".
func (s *sio) note(p string) {
	if !strings.HasPrefix(p, "42[") {
		return
	}
	var a []json.RawMessage
	if json.Unmarshal([]byte(p[2:]), &a) != nil || len(a) == 0 {
		return
	}
	var name string
	json.Unmarshal(a[0], &name)
	var v any
	if len(a) > 1 {
		json.Unmarshal(a[1], &v)
	}
	s.events[name] = v
}

// call emits an event with an acknowledgement and returns the answer's first argument as an
// object.
func (s *sio) call(name string, args ...any) (map[string]any, error) {
	s.next++
	id := s.next
	b, _ := json.Marshal(append([]any{name}, args...))
	s.c.SetDeadline(time.Now().Add(s.dead))
	if err := s.writeText("42" + strconv.Itoa(id) + string(b)); err != nil {
		return nil, err
	}
	want := "43" + strconv.Itoa(id) + "["
	for {
		p, err := s.readPacket()
		if err != nil {
			return nil, err
		}
		if strings.HasPrefix(p, want) {
			var a []any
			if err := json.Unmarshal([]byte(p[len(want)-1:]), &a); err != nil || len(a) == 0 {
				return nil, fmt.Errorf("answer to %s: %q", name, p)
			}
			m, _ := a[0].(map[string]any)
			if m == nil {
				return nil, fmt.Errorf("answer to %s: %q", name, p)
			}
			return m, nil
		}
		s.note(p)
	}
}

// waitEvent waits for an event that the server sends by itself, such as monitorList after the
// sign-in.
func (s *sio) waitEvent(name string, timeout time.Duration) (any, error) {
	s.c.SetDeadline(time.Now().Add(timeout))
	for {
		if v, ok := s.events[name]; ok {
			return v, nil
		}
		p, err := s.readPacket()
		if err != nil {
			return nil, fmt.Errorf("waiting for %s: %v", name, err)
		}
		s.note(p)
	}
}
