// Package service is the operator service: it does what a person watching the
// crawls would, pausing a job that mostly fails and trying failed work again.
package service

import (
	"context"
	"errors"
	"fmt"

	"github.com/rangertaha/scratchy/pkg/bus"
	"github.com/rangertaha/scratchy/pkg/micro"
	"github.com/rangertaha/scratchy/pkg/model"
	jobclient "github.com/rangertaha/scratchy/services/job/client"
	operatorclient "github.com/rangertaha/scratchy/services/operator/client"
)

// Run runs the service.
func Run(ctx context.Context, env *micro.Env, ready func()) error {
	b, m := env.Bus, env.Meter
	jobs := jobclient.New(b)
	paused := env.Metrics.Counter("jobs_paused_total", "Jobs paused because too many of their pages failed.")
	redriven := env.Metrics.Counter("redriven_total", "Messages set aside that were queued again.")
	err := errors.Join(
		bus.OnSignal(ctx, b, m, operatorclient.Service, operatorclient.SignalProgress, func(ctx context.Context, s model.Stats) error {
			j, err := jobclient.Load(ctx, b, s.Job)
			if err != nil {
				if model.AsError(err).Kind == model.KindNotFound {
					return nil
				}
				return err
			}
			if j.State != model.Running {
				return nil
			}
			reason := failing(s.Counts, j.Baseline, env.Config.Operator.MinPages, env.Config.Operator.MaxErrorRate)
			if reason == "" {
				return nil
			}
			_, err = jobs.Control(ctx, jobclient.Control{Job: s.Job, Action: jobclient.Pause, Reason: reason, Baseline: &s.Counts})
			if err != nil && model.AsError(err).Kind == model.KindConflict {
				return nil // it ended, or another instance paused it
			}
			if err == nil {
				paused.WithLabelValues().Inc()
			}
			return err
		}),
		bus.Serve(ctx, b, m, operatorclient.Service, operatorclient.MethodDead, func(ctx context.Context, _ struct{}) ([]bus.Letter, error) {
			out := []bus.Letter{}
			err := b.Letters(ctx, func(l bus.Letter) (bool, error) {
				l.Data = nil
				out = append(out, l)
				return len(out) < 100, nil
			})
			return out, err
		}),
		bus.Serve(ctx, b, m, operatorclient.Service, operatorclient.MethodRedrive, func(ctx context.Context, job string) (int, error) {
			n := 0
			err := b.Letters(ctx, func(l bus.Letter) (bool, error) {
				if job != "" && l.Job != job {
					return true, nil
				}
				n++
				redriven.WithLabelValues().Inc()
				return n < 1000, b.Resend(ctx, l)
			})
			return n, err
		}),
	)
	if err != nil {
		return err
	}
	ready()
	<-ctx.Done()
	return nil
}

// failing says why a job should be paused, counting only what happened since
// it was last paused.
func failing(now, since model.Counts, minPages int, maxRate float64) string {
	failed := now.Failed - since.Failed
	total := failed + now.Done - since.Done
	if total < minPages || total == 0 {
		return ""
	}
	if rate := float64(failed) / float64(total); rate > maxRate {
		return fmt.Sprintf("%d of the last %d pages failed", failed, total)
	}
	return ""
}
