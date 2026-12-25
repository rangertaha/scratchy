package files

import (
	"context"
	"errors"
	"io"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/hashicorp/hcl/v2/hclsimple"

	"github.com/rangertaha/scratchy/pkg/config"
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
	files, _ := os.ReadDir(filepath.Join(dir, "files", "a"))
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
