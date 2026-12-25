package service

import (
	"context"
	"encoding/json"
	"time"

	"github.com/rangertaha/scratchy/pkg/bus"
	"github.com/rangertaha/scratchy/pkg/model"
	jobclient "github.com/rangertaha/scratchy/services/job/client"
)

// keepFinished is how long NATS holds a run that is over. Every service has
// all of them in memory; the database keeps them for good.
const keepFinished = 24 * time.Hour

// tidy brings NATS and the database back in line now and then.
func (s jobs) tidy(ctx context.Context) {
	missing := map[string]bool{}
	var pruned time.Time
	for t := time.NewTicker(5 * time.Second); ; {
		select {
		case <-ctx.Done():
			t.Stop()
			return
		case <-t.C:
		}
		var err error
		if missing, err = s.endLost(ctx, missing); err != nil && ctx.Err() == nil {
			s.Log.Error("look for lost runs", "error", err)
		}
		if time.Since(pruned) > 10*time.Minute {
			pruned = time.Now()
			if err := s.prune(ctx, pruned.Add(-keepFinished)); err != nil && ctx.Err() == nil {
				s.Log.Error("forget old runs", "error", err)
			}
		}
	}
}

// endLost ends the runs the database believes are going on but NATS does not
// know, as after its data was lost. Their saved jobs could not run again
// otherwise. A run has to be missing twice, as a replica may lag behind.
func (s jobs) endLost(ctx context.Context, before map[string]bool) (map[string]bool, error) {
	ids, err := s.Store.Unfinished(ctx)
	if err != nil {
		return before, err
	}
	missing := map[string]bool{}
	for _, id := range ids {
		if _, err := jobclient.Load(ctx, s.Bus, id); kindOf(err) != model.KindNotFound {
			if err != nil {
				return before, err
			}
			continue
		}
		if !before[id] {
			missing[id] = true
			continue
		}
		s.Log.Warn("a run was lost", "job", id)
		if err := s.Store.Lose(ctx, id, "NATS lost the run"); err != nil {
			return before, err
		}
	}
	return missing, nil
}

// prune removes from NATS the runs that ended before a time and are in the
// database.
func (s jobs) prune(ctx context.Context, before time.Time) error {
	var old []model.Job
	err := s.Bus.Each(ctx, bus.JobsBucket, func(data []byte) {
		var j model.Job
		if json.Unmarshal(data, &j) == nil && j.State.Terminal() && len(j.Cleanup) == 0 && j.Finished != nil && j.Finished.Before(before) {
			old = append(old, j)
		}
	})
	if err != nil {
		return err
	}
	for _, j := range old {
		v, err := s.Store.Job(ctx, j.ID)
		if kindOf(err) == model.KindNotFound || (err == nil && !v.State.Terminal()) {
			continue // not copied yet
		}
		if err != nil {
			return err
		}
		if _, err := s.delete(ctx, j.ID); err != nil && kindOf(err) != model.KindNotFound {
			return err
		}
	}
	return nil
}
