package service

import (
	"context"
	"encoding/json"
	"errors"
	"io/fs"
	"os"
	"path/filepath"
	"time"

	"github.com/rangertaha/scratchy/internal/bus"
	"github.com/rangertaha/scratchy/internal/extract"
	"github.com/rangertaha/scratchy/internal/model"
	"github.com/rangertaha/scratchy/internal/weburl"
)

// loaded is what is remembered of a file, so that a restart neither crawls a job
// again nor undoes what was changed in the database since.
type loaded struct {
	Hash string `json:"hash"`
	// Started is false until what it holds is in the database.
	Started bool `json:"started"`
}

// watchFiles imports the files, now and on every reload.
func (s jobs) watchFiles(ctx context.Context) {
	for {
		var again <-chan time.Time
		// Types first, as the jobs may use them.
		types := s.loadDir(ctx, s.Config.TypesDir, s.loadTypes)
		if jobs := s.loadDir(ctx, s.Config.JobsDir, s.loadJob); !types || !jobs {
			again = time.After(10 * time.Second)
		}
		select {
		case <-ctx.Done():
			return
		case <-again:
		case <-s.Reload:
		}
	}
}

// loadDir is false when the database was not there for some of the files.
func (s jobs) loadDir(ctx context.Context, dir string, load func(context.Context, string) error) bool {
	paths, err := filepath.Glob(filepath.Join(dir, "*.hcl"))
	if err == nil {
		if _, serr := os.Stat(dir); serr != nil && !errors.Is(serr, fs.ErrNotExist) {
			err = serr
		}
	}
	if err != nil {
		s.Log.Error("read a folder of files", "dir", dir, "error", err)
		return true
	}
	ok := true
	for _, p := range paths {
		fctx, cancel := context.WithTimeout(ctx, 30*time.Second)
		if err := load(fctx, p); err != nil && ctx.Err() == nil {
			s.Log.Error("load a file", "file", p, "error", err)
			ok = ok && kindOf(err) != model.KindUnavailable
		}
		cancel()
	}
	return ok
}

// loadJob saves the job in a file and makes it due.
func (s jobs) loadJob(ctx context.Context, path string) error {
	return s.once(ctx, "", path, func(src []byte) (func() error, error) {
		spec, err := extract.Check(path, src, s.shared(ctx))
		return func() error {
			if _, err := s.db.SaveJob(ctx, spec, 0, ""); err != nil {
				return err
			}
			due, err := s.db.MakeDue(ctx, spec.Name)
			if err == nil && !due {
				s.Log.Info("the job in a file is disabled", "file", path, "name", spec.Name)
			}
			return err
		}, err
	})
}

// loadTypes saves the item types in a file.
func (s jobs) loadTypes(ctx context.Context, path string) error {
	return s.once(ctx, "type-", path, func(src []byte) (func() error, error) {
		types, err := model.DecodeTypes(path, src)
		return func() error { return s.db.SaveTypes(ctx, types, "") }, err
	})
}

// once reads a file that is new or has changed, and has what read returns save
// it. kind keeps files of the same name apart.
func (s jobs) once(ctx context.Context, kind, path string, read func(src []byte) (save func() error, err error)) error {
	src, err := os.ReadFile(path)
	if err != nil {
		return err
	}
	kv := s.Bus.KV(bus.JobFilesBucket)
	key, hash := kind+weburl.Fingerprint(filepath.Base(path)), weburl.Fingerprint(string(src))
	var was loaded
	var rev uint64
	e, err := kv.Get(ctx, key)
	if err == nil {
		rev = e.Revision()
		err = json.Unmarshal(e.Value(), &was)
	}
	if err != nil && !bus.NotFound(err) {
		return err
	}
	if was.Hash == hash && was.Started {
		return nil
	}
	save, err := read(src)
	if err != nil {
		return err
	}
	// Revision 0 means the key must not exist yet.
	data, _ := json.Marshal(loaded{Hash: hash})
	if rev, err = kv.Update(ctx, key, data, rev); bus.Conflict(err) {
		return nil // another instance is loading it
	} else if err != nil {
		return err
	}
	if err := save(); err != nil {
		return err
	}
	data, _ = json.Marshal(loaded{Hash: hash, Started: true})
	if _, err = kv.Update(ctx, key, data, rev); bus.Conflict(err) {
		return nil
	}
	return err
}
