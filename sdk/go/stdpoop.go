// Package stdpoop provides a writer for the stdpoop tagged log format.
//
// Usage:
//
//	w := stdpoop.New("/dev/stdpoop")
//	defer w.Close()
//	w.Write("connection pool acquired", "svc", "api", "lv", "trace")
//
//	// Or write to fd 3:
//	w := stdpoop.NewFd(3)
//	w.Write("noisy debug info", "req", "abc123")
package stdpoop

import (
	"fmt"
	"os"
	"sort"
	"strings"
	"sync"
	"time"
)

// Writer writes tagged messages to a stdpoop target.
type Writer struct {
	mu       sync.Mutex
	file     *os.File
	autoTags bool
	host     string
	pid      int
	owns     bool
}

// New creates a Writer that writes to the given file path.
// If path is empty, writes to /dev/stdpoop (or stderr if unavailable).
func New(path string) *Writer {
	w := &Writer{autoTags: true}
	w.host, _ = os.Hostname()
	w.pid = os.Getpid()

	if path == "" {
		path = "/dev/stdpoop"
	}

	f, err := os.OpenFile(path, os.O_WRONLY|os.O_APPEND|os.O_CREATE, 0o644)
	if err != nil {
		w.file = os.Stderr
		w.owns = false
	} else {
		w.file = f
		w.owns = true
	}
	return w
}

// NewFd creates a Writer that writes to the given file descriptor.
func NewFd(fd int) *Writer {
	w := &Writer{autoTags: true}
	w.host, _ = os.Hostname()
	w.pid = os.Getpid()
	w.file = os.NewFile(uintptr(fd), fmt.Sprintf("fd/%d", fd))
	w.owns = false // caller owns the fd
	return w
}

// SetAutoTags enables or disables automatic host/pid/ts injection.
func (w *Writer) SetAutoTags(on bool) {
	w.autoTags = on
}

// Write sends a tagged message. Tags are key-value pairs: "svc", "api", "lv", "trace".
func (w *Writer) Write(message string, tags ...string) error {
	if len(tags)%2 != 0 {
		return fmt.Errorf("stdpoop: tags must be key-value pairs, got %d args", len(tags))
	}

	m := make(map[string]string, len(tags)/2+3)
	for i := 0; i < len(tags); i += 2 {
		m[tags[i]] = tags[i+1]
	}

	if w.autoTags {
		if _, ok := m["host"]; !ok {
			m["host"] = w.host
		}
		if _, ok := m["pid"]; !ok {
			m["pid"] = fmt.Sprintf("%d", w.pid)
		}
		if _, ok := m["ts"]; !ok {
			m["ts"] = time.Now().UTC().Format("2006-01-02T15:04:05.000Z")
		}
	}

	line := FormatLine(m, message)

	w.mu.Lock()
	defer w.mu.Unlock()
	_, err := fmt.Fprintln(w.file, line)
	return err
}

// Close closes the underlying file if owned by this Writer.
func (w *Writer) Close() error {
	if w.owns && w.file != nil {
		return w.file.Close()
	}
	return nil
}

// FormatLine formats a tagged message line (without trailing newline).
func FormatLine(tags map[string]string, payload string) string {
	if len(tags) == 0 {
		return payload
	}

	keys := make([]string, 0, len(tags))
	for k := range tags {
		keys = append(keys, k)
	}
	sort.Strings(keys)

	var b strings.Builder
	b.WriteString("#[")
	for i, k := range keys {
		if i > 0 {
			b.WriteByte(',')
		}
		b.WriteString(k)
		b.WriteByte('=')
		b.WriteString(escapeValue(tags[k]))
	}
	b.WriteString("] ")
	b.WriteString(payload)
	return b.String()
}

func escapeValue(s string) string {
	s = strings.ReplaceAll(s, `\`, `\\`)
	s = strings.ReplaceAll(s, `,`, `\,`)
	s = strings.ReplaceAll(s, `]`, `\]`)
	return s
}
