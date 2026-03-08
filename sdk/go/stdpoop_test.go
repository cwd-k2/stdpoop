package stdpoop

import (
	"os"
	"strings"
	"testing"
)

func TestFormatLine(t *testing.T) {
	tests := []struct {
		tags    map[string]string
		payload string
		want    string
	}{
		{nil, "plain message", "plain message"},
		{map[string]string{"svc": "api"}, "hello", "#[svc=api] hello"},
		{map[string]string{"lv": "trace", "svc": "api"}, "msg", "#[lv=trace,svc=api] msg"},
	}
	for _, tt := range tests {
		got := FormatLine(tt.tags, tt.payload)
		if got != tt.want {
			t.Errorf("FormatLine(%v, %q) = %q, want %q", tt.tags, tt.payload, got, tt.want)
		}
	}
}

func TestEscapeValue(t *testing.T) {
	tests := []struct {
		in, want string
	}{
		{"hello", "hello"},
		{"a,b", `a\,b`},
		{"a]b", `a\]b`},
		{`a\b`, `a\\b`},
	}
	for _, tt := range tests {
		got := escapeValue(tt.in)
		if got != tt.want {
			t.Errorf("escapeValue(%q) = %q, want %q", tt.in, got, tt.want)
		}
	}
}

func TestWriteToFile(t *testing.T) {
	f, err := os.CreateTemp("", "stdpoop-test-*.poop")
	if err != nil {
		t.Fatal(err)
	}
	path := f.Name()
	f.Close()
	defer os.Remove(path)

	w := New(path)
	w.SetAutoTags(false)
	if err := w.Write("test message", "svc", "api", "lv", "info"); err != nil {
		t.Fatal(err)
	}
	w.Close()

	data, err := os.ReadFile(path)
	if err != nil {
		t.Fatal(err)
	}
	line := strings.TrimSpace(string(data))
	want := "#[lv=info,svc=api] test message"
	if line != want {
		t.Errorf("got %q, want %q", line, want)
	}
}

func TestWriteWithAutoTags(t *testing.T) {
	f, err := os.CreateTemp("", "stdpoop-test-*.poop")
	if err != nil {
		t.Fatal(err)
	}
	path := f.Name()
	f.Close()
	defer os.Remove(path)

	w := New(path)
	if err := w.Write("hello", "svc", "test"); err != nil {
		t.Fatal(err)
	}
	w.Close()

	data, err := os.ReadFile(path)
	if err != nil {
		t.Fatal(err)
	}
	line := string(data)
	for _, tag := range []string{"svc=test", "host=", "pid=", "ts="} {
		if !strings.Contains(line, tag) {
			t.Errorf("line missing %q: %s", tag, line)
		}
	}
	if !strings.Contains(line, "hello") {
		t.Errorf("line missing payload: %s", line)
	}
}

func TestWriteOddTagsError(t *testing.T) {
	w := New("")
	w.SetAutoTags(false)
	err := w.Write("msg", "key") // odd number of tag args
	if err == nil {
		t.Error("expected error for odd tag args")
	}
}
