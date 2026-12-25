package service

import (
	"context"
	"time"

	"github.com/rangertaha/scratchy/internal/config"
	"github.com/rangertaha/scratchy/internal/middleware"
	"github.com/rangertaha/scratchy/internal/model"
)

// Submission is a run about to start, whoever asked for it.
type Submission struct {
	Spec    *model.Spec
	Trigger string

	id, source string
}

// JobName is the name of the job.
func (s *Submission) JobName() string { return s.Spec.Name }

// Handler starts a run.
type Handler = middleware.Handler[*Submission, model.Job]

// Middleware runs around the start of each run. It may change the spec, or
// refuse the run with middleware.Ignore.
var Middleware = middleware.For[*Submission, model.Job]("job")

func init() { Middleware.Register("limits", limits) }

// limits holds jobs to the server's own limits, whatever their specs say.
func limits(b *config.Middleware) (func(Handler) Handler, error) {
	var cfg struct {
		PageLimit  int    `hcl:"page_limit,optional"`
		DepthLimit int    `hcl:"depth_limit,optional"`
		ByteLimit  string `hcl:"byte_limit,optional"`
		Delay      string `hcl:"delay,optional"`
		ObeyRobots bool   `hcl:"obey_robots,optional"`
	}
	if err := b.Decode(&cfg); err != nil {
		return nil, err
	}
	bytes, err := model.ParseSize(cfg.ByteLimit)
	if err != nil {
		return nil, err
	}
	var delay time.Duration
	if cfg.Delay != "" {
		var err error
		if delay, err = time.ParseDuration(cfg.Delay); err != nil {
			return nil, err
		}
	}
	atMost := func(have *int, most int) *int {
		if most > 0 && (*have == 0 || *have > most) {
			return &most
		}
		return have
	}
	return func(next Handler) Handler {
		return func(ctx context.Context, sub *Submission) (model.Job, error) {
			s := *sub.Spec.Settings
			s.PageLimit = atMost(s.PageLimit, cfg.PageLimit)
			s.DepthLimit = atMost(s.DepthLimit, cfg.DepthLimit)
			if n := s.Bytes(); bytes > 0 && (n == 0 || n > bytes) {
				s.ByteLimit = cfg.ByteLimit
			}
			if s.DelayTime() < delay {
				s.Delay = cfg.Delay
			}
			if cfg.ObeyRobots {
				s.ObeyRobots = new(true)
			}
			sub.Spec.Settings = &s
			return next(ctx, sub)
		}
	}, nil
}
