// Package service is the job service: it creates crawls and moves them through
// their states. Jobs live in a NATS bucket and every change is a
// compare-and-swap, so any instance can take any request.
package service

import (
	"context"
	"encoding/json"
	"errors"
	"slices"
	"sync"
	"time"

	"github.com/prometheus/client_golang/prometheus"

	"github.com/rangertaha/scratchy/internal/bus"
	"github.com/rangertaha/scratchy/internal/extract"
	"github.com/rangertaha/scratchy/internal/learn"
	"github.com/rangertaha/scratchy/internal/micro"
	"github.com/rangertaha/scratchy/internal/middleware"
	"github.com/rangertaha/scratchy/internal/model"
	analyzerclient "github.com/rangertaha/scratchy/internal/services/analyzer/client"
	exporterclient "github.com/rangertaha/scratchy/internal/services/exporter/client"
	filesclient "github.com/rangertaha/scratchy/internal/services/files/client"
	imagesclient "github.com/rangertaha/scratchy/internal/services/images/client"
	jobclient "github.com/rangertaha/scratchy/internal/services/job/client"
	pipelineclient "github.com/rangertaha/scratchy/internal/services/pipeline/client"
	schedulerclient "github.com/rangertaha/scratchy/internal/services/scheduler/client"
	storeclient "github.com/rangertaha/scratchy/internal/services/store/client"
	"github.com/rangertaha/scratchy/internal/weburl"
)

type jobs struct {
	*micro.Env
	started, finished *prometheus.CounterVec
	// submit starts a run once the middlewares have seen it.
	submit Handler
	db     *storeclient.Client
}

// Run runs the service.
func Run(ctx context.Context, env *micro.Env, ready func()) error {
	var loops sync.WaitGroup
	defer loops.Wait()
	s := jobs{
		env, env.Metrics.Counter("started_total", "Jobs started.", "trigger"),
		env.Metrics.Counter("finished_total", "Jobs that ended.", "state"),
		nil, storeclient.New(env.Bus),
	}
	var err error
	if s.submit, err = Middleware.Wrap(env.Config.Middleware, func(ctx context.Context, sub *Submission) (model.Job, error) {
		return s.open(ctx, sub)
	}); err != nil {
		return err
	}
	b, m := env.Bus, env.Meter
	if err := errors.Join(
		bus.Serve(ctx, b, m, jobclient.Service, jobclient.MethodCreate, s.create),
		bus.Serve(ctx, b, m, jobclient.Service, jobclient.MethodControl, s.control),
		bus.Serve(ctx, b, m, jobclient.Service, jobclient.MethodRelease, s.release),
		bus.Serve(ctx, b, m, jobclient.Service, jobclient.MethodDelete, s.delete),
		bus.Serve(ctx, b, m, jobclient.Service, jobclient.MethodImport, s.importList),
		bus.Serve(ctx, b, m, jobclient.Service, jobclient.MethodLists, s.lists),
		bus.Serve(ctx, b, m, jobclient.Service, jobclient.MethodForget, s.forget),
	); err != nil {
		return err
	}
	loops.Go(func() { s.watchFiles(ctx) })
	loops.Go(func() { s.tidy(ctx) })
	return bus.Work(ctx, b, bus.Worker[model.Stats]{
		Kind: jobclient.KindDrained, Workers: 8, Timeout: time.Minute, Meter: m, Handle: s.drained,
	}, ready)
}

func (s jobs) create(ctx context.Context, req jobclient.Create) (model.Job, error) {
	if req.File == "" {
		req.File = "job.hcl"
	}
	if req.Run != "" { // the database gave it out, so the job is enabled
		j, err := s.start(ctx, req.Run, req)
		if bus.Conflict(err) {
			return jobclient.Load(ctx, s.Bus, req.Run)
		}
		return j, err
	}
	if err := s.allowed(ctx, req); err != nil {
		return model.Job{}, err
	}
	return s.start(ctx, model.NewID(), req)
}

// allowed refuses to run a disabled job. A spec that says it is enabled
// enables the job, as saving it would.
func (s jobs) allowed(ctx context.Context, req jobclient.Create) error {
	var name string
	if req.Spec != nil {
		name = req.Spec.Name
	} else {
		spec, err := model.DecodeSpec(req.File, []byte(req.Source))
		if err != nil {
			return err
		}
		if name = spec.Name; spec.Enabled != nil {
			if *spec.Enabled {
				return nil
			}
			return model.Errorf(model.KindConflict, "job %q is disabled: its spec says enabled = false", name)
		}
	}
	j, err := s.db.SavedJob(ctx, name)
	if err != nil {
		if model.AsError(err).Kind == model.KindNotFound {
			return nil
		}
		return err
	}
	if j.Enabled {
		return nil
	}
	why := ""
	if j.DisabledReason != "" {
		why = " (" + j.DisabledReason + ")"
	}
	return model.Errorf(model.KindConflict, "job %q is disabled%s; enable it first with: scratchy saved enable %s", name, why, name)
}

// shared looks up what a spec uses of the library.
func (s jobs) shared(ctx context.Context) func(*model.Spec) (model.Library, error) {
	return func(spec *model.Spec) (model.Library, error) { return s.db.Library(ctx, spec) }
}

func (s jobs) start(ctx context.Context, id string, req jobclient.Create) (model.Job, error) {
	var spec model.Spec
	var err error
	if req.Spec != nil {
		spec = *req.Spec
	} else if spec, err = model.DecodeSpec(req.File, []byte(req.Source)); err != nil {
		return model.Job{}, err
	}
	if err := extract.Complete(&spec, s.shared(ctx)); err != nil {
		return model.Job{}, err
	}
	if req.Trigger == "" {
		req.Trigger = model.Manual
	}
	for _, name := range spec.DomainLists {
		l, err := s.list(ctx, name)
		if err != nil {
			return model.Job{}, err
		}
		spec.AddDomains(l.Domains)
	}
	j, err := s.submit(ctx, &Submission{Spec: &spec, Trigger: req.Trigger, id: id, source: req.Source})
	if why, ok := middleware.Reason(err); ok {
		return j, model.Errorf(model.KindConflict, "job %q was refused: %s", spec.Name, why)
	}
	return j, err
}

// open is the end of the middlewares.
func (s jobs) open(ctx context.Context, sub *Submission) (model.Job, error) {
	if err := sub.Spec.Normalize(); err != nil { // a middleware may have changed it
		return model.Job{}, err
	}
	if err := sub.Spec.CheckSize(); err != nil {
		return model.Job{}, err
	}
	if _, err := extract.Compile(sub.Spec); err != nil {
		return model.Job{}, err
	}
	j := model.Job{ID: sub.id, Spec: *sub.Spec, Source: sub.source, State: model.Running, Trigger: sub.Trigger, Created: time.Now().UTC()}
	j.Ranks = s.ranks(ctx, sub.Spec)
	data, err := json.Marshal(j)
	if err != nil {
		return j, err
	}
	if j.Revision, err = s.Bus.KV(bus.JobsBucket).Create(ctx, j.ID, data); err != nil {
		return j, err
	}
	s.started.WithLabelValues(sub.Trigger).Inc()
	s.Log.Info("job created", "job", j.ID, "name", j.Spec.Name)
	return j, nil
}

const (
	maxSites   = 50 // of a job whose selectors are ranked
	maxBeliefs = 5000
	maxRanks   = 500
)

// ranks orders the job's selectors by what earlier runs showed. The order stays
// the same for the whole run. A run does without when it cannot be had.
func (s jobs) ranks(ctx context.Context, spec *model.Spec) []model.Ranking {
	if !analyzerclient.Learns(s.Config, spec) {
		return nil
	}
	var sites []string
	for _, d := range spec.Domains {
		sites = append(sites, weburl.Site(d))
	}
	for _, u := range spec.StartURLs {
		sites = append(sites, weburl.Site(weburl.Host(u)))
	}
	slices.Sort(sites)
	if sites = slices.Compact(sites); len(sites) == 0 || len(sites) > maxSites {
		return nil
	}
	known, err := s.db.Beliefs(ctx, sites, maxBeliefs)
	if err != nil {
		s.Log.Warn("rank the selectors of a job", "name", spec.Name, "error", err)
		return nil
	}
	fit, err := s.db.Model(ctx, learn.FitModel)
	if err != nil {
		s.Log.Warn("rank the selectors of a job", "name", spec.Name, "error", err)
		return nil
	}
	ranks := learn.Order(*spec, known, fit)
	return ranks[:min(len(ranks), maxRanks)]
}

// update changes a job, starting over when another instance changed it first.
func (s jobs) update(ctx context.Context, id string, change func(*model.Job) error) (model.Job, error) {
	for {
		j, err := jobclient.Load(ctx, s.Bus, id)
		if err != nil {
			return j, err
		}
		if err := change(&j); err != nil {
			return j, err
		}
		data, err := json.Marshal(j)
		if err != nil {
			return j, err
		}
		var rev uint64
		if j.State.Terminal() {
			rev, err = s.Bus.UpdateFor(ctx, bus.JobsBucket, id, data, j.Revision, keepFinished)
		} else {
			rev, err = s.Bus.KV(bus.JobsBucket).Update(ctx, id, data, j.Revision)
		}
		if bus.Conflict(err) {
			continue
		}
		j.Revision = rev
		return j, err
	}
}

func finish(j *model.Job, state model.State, reason string) {
	j.State, j.Reason, j.Finished = state, reason, new(time.Now().UTC())
	j.Cleanup = []string{schedulerclient.Service, analyzerclient.Service}
	if j.Spec.Settings.ExportFile {
		j.Cleanup = append(j.Cleanup, exporterclient.Service)
	}
}

func (s jobs) control(ctx context.Context, req jobclient.Control) (model.Job, error) {
	j, err := s.update(ctx, req.Job, func(j *model.Job) error {
		if j.State.Terminal() {
			return model.Errorf(model.KindConflict, "job %s is already %s", j.ID, j.State)
		}
		switch req.Action {
		case jobclient.Pause:
			if j.State == model.Paused {
				return model.Errorf(model.KindConflict, "job %s is already paused", j.ID)
			}
			j.State, j.Reason = model.Paused, req.Reason
			if req.Baseline != nil {
				j.Baseline = *req.Baseline
			}
		case jobclient.Resume:
			if j.State == model.Running {
				return model.Errorf(model.KindConflict, "job %s is already running", j.ID)
			}
			j.State, j.Reason = model.Running, ""
		case jobclient.Cancel:
			finish(j, model.Cancelled, req.Reason)
		default:
			return model.Invalid("unknown action %q", req.Action)
		}
		return nil
	})
	if err == nil {
		if j.State.Terminal() {
			s.finished.WithLabelValues(string(j.State)).Inc()
		}
		s.Log.Info("job changed", "job", j.ID, "state", j.State, "reason", j.Reason)
	}
	return j, err
}

func (s jobs) release(ctx context.Context, req jobclient.Release) (bool, error) {
	_, err := s.update(ctx, req.Job, func(j *model.Job) error {
		j.Cleanup = slices.DeleteFunc(j.Cleanup, func(n string) bool { return n == req.Service })
		return nil
	})
	return err == nil, err
}

func (s jobs) delete(ctx context.Context, id string) (bool, error) {
	j, err := jobclient.Load(ctx, s.Bus, id)
	if err != nil {
		return false, err
	}
	if !j.State.Terminal() {
		return false, model.Errorf(model.KindConflict, "job %s is %s; cancel it first", id, j.State)
	}
	if len(j.Cleanup) > 0 {
		return false, model.Errorf(model.KindConflict, "job %s is still being cleaned up; try again in a moment", id)
	}
	for _, name := range []string{bus.StatsBucket, bus.ReportsBucket, bus.JobsBucket} {
		if err := s.Bus.KV(name).Purge(ctx, id); err != nil {
			return false, err
		}
	}
	return true, nil
}

// drained finishes a job once the items it found, and their files, are stored. An
// item is always queued for the next service before it leaves the queue of the
// one before, so counting in that order misses none.
func (s jobs) drained(ctx context.Context, st model.Stats) error {
	for _, kind := range []string{pipelineclient.KindItem, exporterclient.KindExport, filesclient.KindFile, imagesclient.KindImage} {
		for {
			n, err := s.Bus.PendingWork(ctx, kind, st.Job)
			if err != nil {
				return err
			}
			if n == 0 {
				break
			}
			select {
			case <-ctx.Done():
				return ctx.Err()
			case <-time.After(100 * time.Millisecond):
			}
		}
	}
	j, err := s.update(ctx, st.Job, func(j *model.Job) error {
		if j.State.Terminal() {
			return errDone
		}
		if st.Done == 0 && st.Failed > 0 {
			finish(j, model.Failed, "no page could be crawled")
		} else {
			finish(j, model.Completed, "")
		}
		return nil
	})
	if errors.Is(err, errDone) || (err != nil && model.AsError(err).Kind == model.KindNotFound) {
		return nil
	}
	if err == nil {
		s.finished.WithLabelValues(string(j.State)).Inc()
		s.Log.Info("job finished", "job", j.ID, "state", j.State, "done", st.Done, "failed", st.Failed)
	}
	return err
}

var errDone = errors.New("the job is over")
