package service

import (
	"context"
	"time"

	"github.com/rangertaha/scratchy/internal/model"
	jobclient "github.com/rangertaha/scratchy/internal/services/job/client"
)

// cron loads the saved jobs whose time has come from the database and has them
// started, while fewer than concurrent_jobs are under way. Every instance does;
// the database hands each job to one of them.
func (s scheduler) cron(ctx context.Context) {
	t := time.NewTicker(time.Second)
	defer t.Stop()
	for {
		select {
		case <-ctx.Done():
			return
		case <-t.C:
		}
		claims, err := s.db.ClaimDue(ctx, s.Config.Scheduler.ConcurrentJobs)
		if err != nil && ctx.Err() == nil {
			s.Log.Error("look for jobs that are due", "error", err)
		}
		for _, c := range claims {
			_, err := s.client.Create(ctx, jobclient.Create{Run: c.Run, Spec: &c.Spec, Trigger: model.Scheduled})
			if err == nil || ctx.Err() != nil {
				continue
			}
			s.Log.Error("start a job that is due", "name", c.Spec.Name, "error", err)
			switch model.AsError(err).Kind {
			case model.KindInvalid, model.KindConflict, model.KindNotFound:
			default:
				continue // not the job's fault: it is claimed again in a minute
			}
			if err := s.db.Refuse(ctx, c, err); err != nil {
				s.Log.Error("save to the database", "name", c.Spec.Name, "error", err)
			}
		}
	}
}
