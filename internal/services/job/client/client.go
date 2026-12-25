// Package client is how other services use the job service.
package client

import (
	"context"
	"encoding/json"
	"sort"
	"sync"
	"time"

	"github.com/nats-io/nats.go/jetstream"

	"github.com/rangertaha/scratchy/internal/bus"
	"github.com/rangertaha/scratchy/internal/model"
)

// Service is the job service's name.
const Service = "job"

// KindDrained is the work of finishing a job whose frontier is empty.
const KindDrained = "drained"

// Methods.
const (
	MethodCreate  = "create"
	MethodControl = "control"
	MethodRelease = "release"
	MethodDelete  = "delete"
	MethodImport  = "import"
	MethodLists   = "lists"
	MethodForget  = "forget"
)

// Actions of a Control.
const (
	Pause  = "pause"
	Resume = "resume"
	Cancel = "cancel"
)

// Create asks for a new job.
type Create struct {
	// File names the source in error messages.
	File string `json:"file"`
	// Source is the job spec, in HCL.
	Source string `json:"source,omitempty"`
	// Spec is used instead of Source to run a saved job.
	Spec    *model.Spec `json:"spec,omitempty"`
	Trigger string      `json:"trigger,omitempty"`
	// Run is the id for the run, when the caller chose one. Asking twice with
	// the same id starts one run.
	Run string `json:"run,omitempty"`
}

// Control changes a job's state.
type Control struct {
	Job      string        `json:"job"`
	Action   string        `json:"action"`
	Reason   string        `json:"reason,omitempty"`
	Baseline *model.Counts `json:"baseline,omitempty"`
}

// Release says a service holds nothing more for a finished job.
type Release struct {
	Job     string `json:"job"`
	Service string `json:"service"`
}

// Import adds domains to a named list.
type Import struct {
	List string `json:"list"`
	// Text holds the domains, one to a line. Of a line of CSV the first
	// column counts; empty lines and those starting with # do not.
	Text string `json:"text"`
	// Replace drops what the list held before.
	Replace bool `json:"replace,omitempty"`
}

// Imported is what an import did.
type Imported struct {
	List  string `json:"list"`
	Added int    `json:"added"`
	Total int    `json:"total"`
	// Invalid are the first entries that are not domains.
	Invalid      []string `json:"invalid,omitempty"`
	InvalidCount int      `json:"invalid_count,omitempty"`
}

// List is a named list of domains.
type List struct {
	Name    string    `json:"name"`
	Updated time.Time `json:"updated"`
	Count   int       `json:"count"`
	Domains []string  `json:"domains,omitempty"`
}

// Client calls the job service.
type Client struct{ b *bus.Bus }

// New returns a client.
func New(b *bus.Bus) *Client { return &Client{b} }

// Create starts a job from a spec in HCL.
func (c *Client) Create(ctx context.Context, req Create) (model.Job, error) {
	return bus.Call[Create, model.Job](ctx, c.b, Service, MethodCreate, req)
}

// Control pauses, resumes or cancels a job.
func (c *Client) Control(ctx context.Context, req Control) (model.Job, error) {
	return bus.Call[Control, model.Job](ctx, c.b, Service, MethodControl, req)
}

// Delete forgets a finished job.
func (c *Client) Delete(ctx context.Context, id string) error {
	_, err := bus.Call[string, bool](ctx, c.b, Service, MethodDelete, id)
	return err
}

// Import adds domains to a list that job specs can name.
func (c *Client) Import(ctx context.Context, req Import) (Imported, error) {
	return bus.Call[Import, Imported](ctx, c.b, Service, MethodImport, req)
}

// Lists returns every list without its domains, or the named one with them.
func (c *Client) Lists(ctx context.Context, name string) ([]List, error) {
	return bus.Call[string, []List](ctx, c.b, Service, MethodLists, name)
}

// Forget removes a list.
func (c *Client) Forget(ctx context.Context, name string) error {
	_, err := bus.Call[string, bool](ctx, c.b, Service, MethodForget, name)
	return err
}

// Release reports that service has cleaned up after a finished job.
func (c *Client) Release(ctx context.Context, id, service string) error {
	_, err := bus.Call[Release, bool](ctx, c.b, Service, MethodRelease, Release{id, service})
	return err
}

// Drained reports that a job has no pages left to crawl.
func (c *Client) Drained(ctx context.Context, s model.Stats) error {
	return c.b.Send(ctx, KindDrained, s.Job, "drained", s)
}

// View is a live copy of all jobs.
type View struct {
	c    *Client
	mu   sync.RWMutex
	jobs map[string]model.Job
}

// Watch returns a view that follows the jobs until ctx ends. It holds every
// job when Watch returns.
func (c *Client) Watch(ctx context.Context) (*View, error) {
	w, err := c.b.KV(bus.JobsBucket).WatchAll(ctx)
	if err != nil {
		return nil, err
	}
	v := &View{c: c, jobs: map[string]model.Job{}}
	loaded := make(chan struct{})
	go func() {
		for e := range w.Updates() {
			if e == nil {
				close(loaded)
				continue
			}
			v.apply(e)
		}
	}()
	select {
	case <-loaded:
		return v, nil
	case <-ctx.Done():
		return nil, ctx.Err()
	case <-time.After(30 * time.Second):
		return nil, model.Errorf(model.KindUnavailable, "loading the jobs timed out")
	}
}

// Len is how many jobs the view holds.
func (v *View) Len() int {
	v.mu.RLock()
	defer v.mu.RUnlock()
	return len(v.jobs)
}

func (v *View) apply(e jetstream.KeyValueEntry) {
	v.mu.Lock()
	defer v.mu.Unlock()
	if e.Operation() != jetstream.KeyValuePut {
		delete(v.jobs, e.Key())
		return
	}
	var j model.Job
	if json.Unmarshal(e.Value(), &j) != nil {
		return
	}
	j.Revision = e.Revision()
	if j.Revision >= v.jobs[j.ID].Revision {
		v.jobs[j.ID] = j
	}
}

// Get returns a job, asking NATS when the view has not caught up with it.
func (v *View) Get(ctx context.Context, id string) (model.Job, bool, error) {
	v.mu.RLock()
	j, ok := v.jobs[id]
	v.mu.RUnlock()
	if ok {
		return j, true, nil
	}
	j, err := Load(ctx, v.c.b, id)
	if err != nil && model.AsError(err).Kind == model.KindNotFound {
		return j, false, nil
	}
	return j, err == nil, err
}

// Wanted lists the jobs a service has work to do for, oldest first.
//
// Of the jobs that are running, only the oldest most count: the rest wait.
// Every instance sees the same jobs, so all come to the same answer.
func (v *View) Wanted(service string, most int) []string {
	v.mu.RLock()
	defer v.mu.RUnlock()
	var ids, running []string
	for id, j := range v.jobs {
		if j.NeedsOwner(service) {
			if j.State == model.Running {
				running = append(running, id)
			} else {
				ids = append(ids, id)
			}
		}
	}
	sort.Strings(running) // an id starts with the time
	ids = append(ids, running[:min(len(running), most)]...)
	sort.Strings(ids)
	return ids
}

// Finished lists the jobs that are over and wait for a service to clean up.
func (v *View) Finished(service string) []string {
	v.mu.RLock()
	defer v.mu.RUnlock()
	var ids []string
	for id, j := range v.jobs {
		if j.State.Terminal() && j.NeedsOwner(service) {
			ids = append(ids, id)
		}
	}
	sort.Strings(ids)
	return ids
}

// Load reads a job from the bucket.
func Load(ctx context.Context, b *bus.Bus, id string) (model.Job, error) {
	var j model.Job
	if id == "" {
		return j, model.Invalid("a job id is required")
	}
	e, err := b.KV(bus.JobsBucket).Get(ctx, id)
	if err != nil {
		if bus.NotFound(err) {
			return j, model.Errorf(model.KindNotFound, "no job %q", id)
		}
		return j, err
	}
	if err := json.Unmarshal(e.Value(), &j); err != nil {
		return j, err
	}
	j.Revision = e.Revision()
	return j, nil
}
