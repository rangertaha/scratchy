// Package service is the operator service: it does what a person watching the
// crawls would, pausing a job that mostly fails and trying failed work again.
package service

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"

	"github.com/rangertaha/scratchy/internal/bus"
	"github.com/rangertaha/scratchy/internal/micro"
	"github.com/rangertaha/scratchy/internal/model"
	downloaderclient "github.com/rangertaha/scratchy/internal/services/downloader/client"
	htmlclient "github.com/rangertaha/scratchy/internal/services/htmlspider/client"
	jobclient "github.com/rangertaha/scratchy/internal/services/job/client"
	operatorclient "github.com/rangertaha/scratchy/internal/services/operator/client"
	schedulerclient "github.com/rangertaha/scratchy/internal/services/scheduler/client"
	xmlclient "github.com/rangertaha/scratchy/internal/services/xmlspider/client"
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
		bus.Serve(ctx, b, m, operatorclient.Service, operatorclient.MethodRedrive, func(ctx context.Context, job string) (operatorclient.Redriven, error) {
			var out operatorclient.Redriven
			seen := map[string]model.Job{}
			err := b.Letters(ctx, func(l bus.Letter) (bool, error) {
				if job != "" && l.Job != job {
					return true, nil
				}
				j, ok := seen[l.Job]
				if !ok {
					var err error
					if j, err = jobclient.Load(ctx, b, l.Job); err != nil && model.AsError(err).Kind != model.KindNotFound {
						return false, err
					}
					seen[l.Job] = j
				}
				// The end of a job clears its queues, so nothing is added until
				// that is done.
				if j.ID == "" || j.State == model.Cancelled || (j.State.Terminal() && len(j.Cleanup) > 0) {
					out.Kept++
					return true, nil
				}
				if err := redrive(ctx, b, j, l); err != nil {
					return false, err
				}
				out.Redriven++
				redriven.WithLabelValues().Inc()
				return out.Redriven < 1000, nil
			})
			return out, err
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

// redrive tries a letter's work again. A page goes through the scheduler while
// its job is going on, and is only read once more after that.
func redrive(ctx context.Context, b *bus.Bus, j model.Job, l bus.Letter) error {
	switch l.Kind {
	case downloaderclient.KindFetch, htmlclient.Kind, xmlclient.Kind:
	default:
		return b.Resend(ctx, l)
	}
	var f downloaderclient.Fetch // a spider's page starts with one too
	if err := json.Unmarshal(l.Data, &f); err != nil {
		return err
	}
	if !j.State.Terminal() {
		return schedulerclient.New(b).Reopen(ctx, f, l.Seq)
	}
	f.Redrive = l.Seq
	if err := downloaderclient.New(b).Fetch(ctx, f); err != nil {
		return err
	}
	return b.DropLetter(ctx, l.Seq)
}
