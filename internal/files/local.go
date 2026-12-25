package files

import (
	"context"
	"errors"
	"io"
	"io/fs"
	"os"
	"path/filepath"
	"regexp"
	"time"

	"gocloud.dev/blob"
	"gocloud.dev/blob/fileblob"

	"github.com/rangertaha/scratchy/internal/config"
)

const local = "local"

func init() { Register(local, openLocal) }

func localPath(block *config.Backend, dir string) (string, error) {
	var c struct {
		Path string `hcl:"path,optional"`
	}
	if err := block.Decode(&c); err != nil {
		return "", err
	}
	if c.Path == "" {
		return dir, nil
	}
	return c.Path, nil
}

func openLocal(_ context.Context, block *config.Backend, dir string) (*blob.Bucket, error) {
	dir, err := localPath(block, dir)
	if err != nil {
		return nil, err
	}
	if err := os.MkdirAll(dir, 0o750); err != nil {
		return nil, err
	}
	// NoTempDir writes beside the target, so the rename never crosses disks.
	return fileblob.OpenBucket(dir, &fileblob.Options{NoTempDir: true, Metadata: fileblob.MetadataDontWrite, DirFileMode: 0o750})
}

// WriteFor stores a file that is of no use after ttl. A local file's time of
// change is set to when that is, for Sweep to go by; other backends have rules
// of their own for old files.
func (s *Store) WriteFor(ctx context.Context, name, contentType string, r io.Reader, ttl time.Duration) error {
	if err := s.Write(ctx, name, contentType, r); err != nil || s.local == "" {
		return err
	}
	return os.Chtimes(filepath.Join(s.local, filepath.FromSlash(name)), time.Time{}, time.Now().Add(ttl))
}

// Sweep deletes the local files that match and whose time has passed, and
// says how many. Anything else in the directory is left alone.
func (s *Store) Sweep(ctx context.Context, match *regexp.Regexp) (n int, err error) {
	if s.local == "" {
		return 0, nil
	}
	// A file written just now may not have its time yet.
	before := time.Now().Add(-time.Minute)
	err = filepath.WalkDir(s.local, func(path string, d fs.DirEntry, err error) error {
		if err != nil || !d.Type().IsRegular() {
			if errors.Is(err, fs.ErrNotExist) {
				return nil // another process was first
			}
			return err
		}
		name, err := filepath.Rel(s.local, path)
		if err != nil || !match.MatchString(filepath.ToSlash(name)) {
			return err
		}
		if info, err := d.Info(); err != nil || info.ModTime().After(before) {
			return nil
		}
		if os.Remove(path) == nil {
			n++
		}
		return ctx.Err()
	})
	return n, err
}
