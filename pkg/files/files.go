// Package files is the file store, for cached pages and exported files. Each
// backend is a storage block of its own; Register adds another.
package files

import (
	"context"
	"fmt"
	"io"
	"maps"
	"slices"
	"strings"

	"gocloud.dev/blob"

	"github.com/rangertaha/scratchy/pkg/config"
)

// Opener opens a backend from its block. dataDir is the daemon's own
// directory, for backends that need no setting to work.
type Opener func(ctx context.Context, block *config.Backend, dataDir string) (*blob.Bucket, error)

var backends = map[string]Opener{}

// Register adds a backend under the label of its storage block. Call it
// before Open, as from an init function.
func Register(name string, open Opener) { backends[name] = open }

// Store holds files by name.
type Store struct{ b *blob.Bucket }

// Open opens the backend that cfg names.
func Open(ctx context.Context, cfg *config.Backend, dataDir string) (*Store, error) {
	open := backends[cfg.Type]
	if open == nil {
		return nil, fmt.Errorf("storage %q: the backends are %s", cfg.Type, strings.Join(slices.Sorted(maps.Keys(backends)), ", "))
	}
	b, err := open(ctx, cfg, dataDir)
	if err != nil {
		return nil, fmt.Errorf("storage %q: %w", cfg.Type, err)
	}
	return &Store{b}, nil
}

func prefixed(b *blob.Bucket, prefix string) *blob.Bucket {
	if prefix = strings.Trim(prefix, "/"); prefix == "" {
		return b
	}
	return blob.PrefixedBucket(b, prefix+"/")
}

// Read returns a whole file.
func (s *Store) Read(ctx context.Context, name string) ([]byte, error) { return s.b.ReadAll(ctx, name) }

// Write stores a file. It appears whole or not at all.
func (s *Store) Write(ctx context.Context, name, contentType string, r io.Reader) error {
	ctx, cancel := context.WithCancel(ctx)
	defer cancel()
	w, err := s.b.NewWriter(ctx, name, &blob.WriterOptions{ContentType: contentType})
	if err != nil {
		return err
	}
	if _, err := io.Copy(w, r); err != nil {
		cancel() // closing a cancelled writer drops what was written
		_ = w.Close()
		return err
	}
	return w.Close()
}

// Delete removes a file.
func (s *Store) Delete(ctx context.Context, name string) error { return s.b.Delete(ctx, name) }

// Close closes the store.
func (s *Store) Close() error { return s.b.Close() }
