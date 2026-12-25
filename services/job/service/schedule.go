package service

import (
	"context"
	"time"

	"github.com/rangertaha/scratchy/pkg/bus"
	"github.com/rangertaha/scratchy/pkg/model"
	jobclient "github.com/rangertaha/scratchy/services/job/client"
)

// maxScheduled is how many saved jobs may be under way before the schedule
// waits to start more.
const maxScheduled = 50

// schedule starts the saved jobs that are due. Every instance does; the
// database hands each job to one of them.
func (s jobs) schedule(ctx context.Context) {
	for t := time.NewTicker(time.Second); ; {
		select {
		case <-ctx.Done():
			t.Stop()
			return
		case <-t.C:
		}
		claims, err := s.Store.ClaimDue(ctx, maxScheduled)
		if err != nil && ctx.Err() == nil {
			s.Log.Error("look for jobs that are due", "error", err)
		}
		for _, c := range claims {
			_, err := s.start(ctx, c.Run, jobclient.Create{Spec: &c.Spec, Trigger: model.Scheduled})
			if err == nil || bus.Conflict(err) || ctx.Err() != nil {
				continue
			}
			s.Log.Error("start a scheduled job", "name", c.Spec.Name, "error", err)
			if err := s.Store.Refuse(ctx, c, err); err != nil {
				s.Log.Error("save to the database", "name", c.Spec.Name, "error", err)
			}
		}
	}
}
