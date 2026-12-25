package service

import (
	"context"
	"time"

	"github.com/rangertaha/scratchy/internal/model"
	jobclient "github.com/rangertaha/scratchy/internal/services/job/client"
)

// keepFinished is how long NATS holds a run that is over, for the services to look
// up. The database keeps it for good.
const keepFinished = 24 * time.Hour

// tidy ends runs that NATS has lost.
func (s jobs) tidy(ctx context.Context) {
	missing := map[string]bool{}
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
	}
}

// endLost ends the runs the database believes are going on but NATS does not
// know, as after its data was lost. Their saved jobs could not run again
// otherwise. A run has to be missing twice, as a replica may lag behind.
func (s jobs) endLost(ctx context.Context, before map[string]bool) (map[string]bool, error) {
	ids, err := s.db.Unfinished(ctx)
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
		if err := s.db.Lose(ctx, id, "NATS lost the run"); err != nil {
			return before, err
		}
	}
	return missing, nil
}

func kindOf(err error) string {
	if err == nil {
		return ""
	}
	return model.AsError(err).Kind
}
