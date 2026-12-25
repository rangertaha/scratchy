package files

import (
	"context"
	"errors"
	"io"
	"os"
	"path/filepath"
	"regexp"
	"strings"
	"testing"
	"time"

	"github.com/hashicorp/hcl/v2/hclsimple"

	"github.com/rangertaha/scratchy/internal/config"
)

func block(t *testing.T, src string) *config.Backend {
	t.Helper()
	var c struct {
		Storage *config.Backend `hcl:"storage,block"`
	}
	if err := hclsimple.Decode("t.hcl", []byte(src), nil, &c); err != nil {
		t.Fatal(err)
	}
	return c.Storage
}

func TestLocal(t *testing.T) {
	dir := t.TempDir()
	ctx := context.Background()
	s, err := Open(ctx, block(t, `storage "local" {}`), dir)
	if err != nil {
		t.Fatal(err)
	}
	defer func() { _ = s.Close() }()
	if err := s.Write(ctx, "a/b.txt", "text/plain", strings.NewReader("hello")); err != nil {
		t.Fatal(err)
	}
	if b, err := s.Read(ctx, "a/b.txt"); err != nil || string(b) != "hello" {
		t.Errorf("read %q, %v", b, err)
	}
	broken := io.MultiReader(strings.NewReader("half"), errReader{})
	if err := s.Write(ctx, "a/c.txt", "text/plain", broken); err == nil {
		t.Error("a failed write reported success")
	}
	files, _ := os.ReadDir(filepath.Join(dir, "a"))
	if len(files) != 1 {
		t.Errorf("a failed write left something behind: %v", files)
	}
}

type errReader struct{}

func (errReader) Read([]byte) (int, error) { return 0, errors.New("broken") }

func TestBadBlocks(t *testing.T) {
	for src, want := range map[string]string{
		`storage "floppy" {}`:                                "the backends are azure, gcs, local, s3",
		`storage "gcs" {}`:                                   "bucket",
		"storage \"s3\" {\nbucket = \"\"\n}":                 "bucket is required",
		"storage \"local\" {\npath = \"x\"\nbucket=\"y\"\n}": "bucket",
	} {
		if _, err := Open(context.Background(), block(t, src), t.TempDir()); err == nil || !strings.Contains(err.Error(), want) {
			t.Errorf("%s: %v, want it to mention %q", src, err, want)
		}
	}
}

func TestSweep(t *testing.T) {
	dir, ctx := t.TempDir(), t.Context()
	s, err := Open(ctx, block(t, `storage "local" {}`), dir)
	if err != nil {
		t.Fatal(err)
	}
	defer func() { _ = s.Close() }()
	for name, ttl := range map[string]time.Duration{"a/old.json": -time.Hour, "a/new.json": time.Hour, "a/just.json": 0, "a/mine.txt": -time.Hour} {
		if err := s.WriteFor(ctx, name, "text/plain", strings.NewReader("x"), ttl); err != nil {
			t.Fatal(err)
		}
	}
	if n, err := s.Sweep(ctx, regexp.MustCompile(`^a/.*\.json$`)); n != 1 || err != nil {
		t.Errorf("swept %d, %v", n, err)
	}
	for name, want := range map[string]bool{"old.json": false, "new.json": true, "just.json": true, "mine.txt": true} {
		if _, err := os.Stat(filepath.Join(dir, "a", name)); (err == nil) != want {
			t.Errorf("%s is there: %v, want %v", name, err == nil, want)
		}
	}
}
