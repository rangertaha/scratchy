package service

import (
	"context"
	"encoding/json"
	"errors"
	"io/fs"
	"os"
	"path/filepath"
	"time"

	"github.com/rangertaha/scratchy/pkg/bus"
	"github.com/rangertaha/scratchy/pkg/extract"
	"github.com/rangertaha/scratchy/pkg/weburl"
)

// loaded is what is remembered of a job file, so that a restart neither crawls
// it again nor undoes what was changed in the database since.
type loaded struct {
	Hash string `json:"hash"`
	// Started is false until the job is in the database.
	Started bool `json:"started"`
}

// watchFiles imports the job files, now and on every reload.
func (s jobs) watchFiles(ctx context.Context) {
	for {
		s.loadFiles(ctx)
		select {
		case <-ctx.Done():
			return
		case <-s.Reload:
		}
	}
}

func (s jobs) loadFiles(ctx context.Context) {
	dir := s.Config.JobsDir
	paths, err := filepath.Glob(filepath.Join(dir, "*.hcl"))
	if err == nil {
		if _, serr := os.Stat(dir); serr != nil && !errors.Is(serr, fs.ErrNotExist) {
			err = serr
		}
	}
	if err != nil {
		s.Log.Error("read the job files", "dir", dir, "error", err)
		return
	}
	for _, p := range paths {
		fctx, cancel := context.WithTimeout(ctx, 30*time.Second)
		if err := s.loadFile(fctx, p); err != nil && ctx.Err() == nil {
			s.Log.Error("load a job file", "file", p, "error", err)
		}
		cancel()
	}
}

// loadFile saves the job in a file that is new or has changed, and makes it
// due.
func (s jobs) loadFile(ctx context.Context, path string) error {
	src, err := os.ReadFile(path)
	if err != nil {
		return err
	}
	kv := s.Bus.KV(bus.JobFilesBucket)
	key, hash := weburl.Fingerprint(filepath.Base(path)), weburl.Fingerprint(string(src))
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
	spec, err := extract.Check(path, src, s.shared(ctx))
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
	if _, err := s.Store.SaveJob(ctx, spec, 0); err != nil {
		return err
	}
	if due, err := s.Store.MakeDue(ctx, spec.Name); err != nil {
		return err
	} else if !due {
		s.Log.Info("the job in a file is disabled", "file", path, "name", spec.Name)
	}
	data, _ = json.Marshal(loaded{Hash: hash, Started: true})
	if _, err = kv.Update(ctx, key, data, rev); bus.Conflict(err) {
		return nil
	}
	return err
}
