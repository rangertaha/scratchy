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
	"github.com/rangertaha/scratchy/pkg/model"
	"github.com/rangertaha/scratchy/pkg/weburl"
	jobclient "github.com/rangertaha/scratchy/services/job/client"
)

// loaded is what is remembered of a job file, so that a restart does not
// crawl it again.
type loaded struct {
	Hash string `json:"hash"`
	Job  string `json:"job"`
	// Started is false between choosing the job's id and creating the job.
	Started bool `json:"started"`
}

// watchFiles submits the job files, now and on every reload.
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

// loadFile starts a job for a file that is new or has changed. A changed
// file's earlier job is cancelled if it still runs.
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
	now := was
	if was.Hash != hash {
		// Refuse a broken file before anything is written or cancelled.
		spec, err := model.ParseSpec(path, src)
		if err != nil {
			return err
		}
		if !spec.On() {
			return nil
		}
		if err := s.allowed(ctx, jobclient.Create{File: path, Source: string(src)}); err != nil {
			return err
		}
		now = loaded{Hash: hash, Job: model.NewID()}
		data, _ := json.Marshal(now)
		// Revision 0 means the key must not exist yet.
		if rev, err = kv.Update(ctx, key, data, rev); bus.Conflict(err) {
			return nil // another instance is loading it
		} else if err != nil {
			return err
		}
		if was.Job != "" {
			_, err := s.control(ctx, jobclient.Control{Job: was.Job, Action: jobclient.Cancel, Reason: "its job file changed"})
			if k := kindOf(err); err != nil && k != model.KindConflict && k != model.KindNotFound {
				return err
			}
		}
	}
	if _, err := s.start(ctx, now.Job, jobclient.Create{File: path, Source: string(src)}); err != nil && !bus.Conflict(err) {
		return err
	}
	now.Started = true
	data, _ := json.Marshal(now)
	if _, err = kv.Update(ctx, key, data, rev); bus.Conflict(err) {
		return nil
	}
	return err
}

func kindOf(err error) string {
	if err == nil {
		return ""
	}
	return model.AsError(err).Kind
}
