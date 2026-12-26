// Package client is how other services reach the database: the store service is
// the only one that opens it.
package client

import (
	"context"
	"encoding/json"

	"github.com/rangertaha/scratchy/internal/bus"
	"github.com/rangertaha/scratchy/internal/model"
)

// Service is the store's name.
const Service = "store"

// Methods.
const (
	MethodUnfinished      = "unfinished"
	MethodLose            = "lose"
	MethodSavedJob        = "saved_job"
	MethodLibrary         = "library"
	MethodSaveJob         = "save_job"
	MethodMakeDue         = "make_due"
	MethodClaimDue        = "claim_due"
	MethodRefuse          = "refuse"
	MethodCorrections     = "corrections"
	MethodTopics          = "topics"
	MethodMeasure         = "measure"
	MethodSiteMetrics     = "site_metrics"
	MethodEmbedded        = "embedded"
	MethodUnembedded      = "unembedded"
	MethodSetVectors      = "set_vectors"
	MethodTypes           = "types"
	MethodType            = "type"
	MethodSaveTypes       = "save_types"
	MethodDeleteType      = "delete_type"
	MethodSites           = "sites"
	MethodSite            = "site"
	MethodSimilarPatterns = "similar_patterns"
	MethodShared          = "shared"
	MethodDeleteShared    = "delete_shared"
	MethodSaveLibrary     = "save_library"
	MethodDeleteSaved     = "delete_saved"
	MethodPutJob          = "put_job"
	MethodJob             = "job"
	MethodJobs            = "jobs"
	MethodDeleteJob       = "delete_job"
	MethodRuns            = "runs"
	MethodSaveJobs        = "save_jobs"
	MethodSavedJobs       = "saved_jobs"
	MethodQueueSaved      = "queue_saved"
	MethodEnableJob       = "enable_job"
	MethodMissing         = "missing"
	MethodRevert          = "revert"
)

// Client asks the store.
type Client struct{ b *bus.Bus }

// New returns a client.
func New(b *bus.Bus) *Client { return &Client{b} }

// None is an empty request or answer.
type None struct{}

// Lose ends a run that is lost.
type Lose struct {
	Run string `json:"run"`
	Why string `json:"why"`
}

// Refuse ends a claim whose run could not be started.
type Refuse struct {
	Claim model.Claim `json:"claim"`
	Why   string      `json:"why"`
}

// Unembedded asks for what waits for a vector by a model.
type Unembedded struct {
	Of    string `json:"of"`
	Model string `json:"model"`
	Limit int    `json:"limit"`
}

// Vectors are for what Unembedded listed. One is nil when the model refused
// the text.
type Vectors struct {
	Of      string             `json:"of"`
	Model   string             `json:"model"`
	Rows    []model.Unembedded `json:"rows"`
	Vectors [][]float32        `json:"vectors"`
}

func ask[Resp, Req any](ctx context.Context, c *Client, method string, req Req) (Resp, error) {
	return bus.Call[Req, Resp](ctx, c.b, Service, method, req)
}

func tell[Req any](ctx context.Context, c *Client, method string, req Req) error {
	_, err := ask[None](ctx, c, method, req)
	return err
}

// Unfinished lists the runs that the database believes are going on.
func (c *Client) Unfinished(ctx context.Context) ([]string, error) {
	return ask[[]string](ctx, c, MethodUnfinished, None{})
}

// Lose ends a run that NATS no longer knows.
func (c *Client) Lose(ctx context.Context, run, why string) error {
	return tell(ctx, c, MethodLose, Lose{run, why})
}

// SavedJob returns a saved job.
func (c *Client) SavedJob(ctx context.Context, name string) (model.SavedSpec, error) {
	return ask[model.SavedSpec](ctx, c, MethodSavedJob, name)
}

// Library returns what a spec uses of what jobs share.
func (c *Client) Library(ctx context.Context, spec *model.Spec) (model.Library, error) {
	if patterns, selectors, extractors := spec.Uses(); len(patterns)+len(selectors)+len(extractors)+len(spec.ItemTypes()) == 0 {
		return model.Library{}, nil
	}
	return ask[model.Library](ctx, c, MethodLibrary, spec)
}

// SaveJob saves a job, if its revision still is based or that is 0. by is who
// does it, or empty for a person.
func (c *Client) SaveJob(ctx context.Context, spec model.Spec, based int64, by string) (model.SavedJob, error) {
	return ask[model.SavedJob](ctx, c, MethodSaveJob, SaveJob{spec, based, by})
}

// MakeDue has a saved job run as soon as there is room. It is false for one
// that is disabled.
func (c *Client) MakeDue(ctx context.Context, name string) (bool, error) {
	return ask[bool](ctx, c, MethodMakeDue, name)
}

// ClaimDue takes jobs whose time has come, while fewer than most are under way.
func (c *Client) ClaimDue(ctx context.Context, most int) ([]model.Claim, error) {
	return ask[[]model.Claim](ctx, c, MethodClaimDue, most)
}

// Refuse ends a claim whose run could not be started.
func (c *Client) Refuse(ctx context.Context, claim model.Claim, why error) error {
	return tell(ctx, c, MethodRefuse, Refuse{claim, why.Error()})
}

// Unembedded lists items, patterns, domains or types that wait for a vector.
func (c *Client) Unembedded(ctx context.Context, of, name string, limit int) ([]model.Unembedded, error) {
	return ask[[]model.Unembedded](ctx, c, MethodUnembedded, Unembedded{of, name, limit})
}

// SetVectors stores vectors for what Unembedded listed.
func (c *Client) SetVectors(ctx context.Context, v Vectors) error {
	return tell(ctx, c, MethodSetVectors, v)
}

// SaveJob saves a job.
type SaveJob struct {
	Spec  model.Spec `json:"spec"`
	Based int64      `json:"based,omitempty"`
	By    string     `json:"by,omitempty"`
}

// SaveTypes saves types of items.
type SaveTypes struct {
	Types []model.ItemType `json:"types"`
	By    string           `json:"by,omitempty"`
}

// Page asks for part of a list that goes on after, or before, a key.
type Page struct {
	Text  string `json:"text,omitempty"`
	From  string `json:"from,omitempty"`
	Limit int    `json:"limit"`
}

// Near asks for what is most like a vector.
type Near struct {
	Model  string    `json:"model"`
	Vector []float32 `json:"vector"`
	Item   string    `json:"item,omitempty"`
	Domain string    `json:"domain,omitempty"`
	Limit  int       `json:"limit"`
}

// Shared names something that jobs share.
type Shared struct {
	Kind string `json:"kind"`
	Name string `json:"name"`
}

// Enable enables or disables a saved job.
type Enable struct {
	Name string `json:"name"`
	On   bool   `json:"on"`
}

// slowly is ask for what may go through the whole database.
func slowly[Resp, Req any](ctx context.Context, c *Client, method string, req Req) (Resp, error) {
	return bus.CallSlow[Req, Resp](ctx, c.b, Service, method, req)
}

// Types lists the types of items.
func (c *Client) Types(ctx context.Context) ([]model.SavedType, error) {
	return ask[[]model.SavedType](ctx, c, MethodTypes, None{})
}

// Type returns one type.
func (c *Client) Type(ctx context.Context, name string) (model.ItemType, error) {
	return ask[model.ItemType](ctx, c, MethodType, name)
}

// SaveTypes adds or changes types.
func (c *Client) SaveTypes(ctx context.Context, l []model.ItemType, by string) error {
	return tell(ctx, c, MethodSaveTypes, SaveTypes{l, by})
}

// DeleteType forgets a type.
func (c *Client) DeleteType(ctx context.Context, name string) error {
	return tell(ctx, c, MethodDeleteType, name)
}

// Sites lists sites by name.
func (c *Client) Sites(ctx context.Context, search, after, topic string, limit int) ([]model.Site, error) {
	return ask[[]model.Site](ctx, c, MethodSites, FindSites{Page{search, after, limit}, topic})
}

// Site returns a site with those most like it.
func (c *Client) Site(ctx context.Context, name string, limit int) (model.Site, error) {
	return slowly[model.Site](ctx, c, MethodSite, Page{Text: name, Limit: limit})
}

// SimilarPatterns returns the URL patterns most like a vector, of other sites
// than the one in n.
func (c *Client) SimilarPatterns(ctx context.Context, n Near) ([]model.URLPattern, error) {
	return slowly[[]model.URLPattern](ctx, c, MethodSimilarPatterns, n)
}

// Shared lists what jobs share.
func (c *Client) Shared(ctx context.Context) ([]model.Shared, error) {
	return ask[[]model.Shared](ctx, c, MethodShared, None{})
}

// SaveLibrary adds to what jobs share.
func (c *Client) SaveLibrary(ctx context.Context, l model.Library) error {
	return tell(ctx, c, MethodSaveLibrary, l)
}

// DeleteShared deletes something that jobs share.
func (c *Client) DeleteShared(ctx context.Context, kind, name string) error {
	return tell(ctx, c, MethodDeleteShared, Shared{kind, name})
}

// PutJob stores a run, unless a newer copy is there.
func (c *Client) PutJob(ctx context.Context, j model.Job) error {
	return tell(ctx, c, MethodPutJob, j)
}

// Job returns a run.
func (c *Client) Job(ctx context.Context, id string) (model.JobView, error) {
	return ask[model.JobView](ctx, c, MethodJob, id)
}

// Jobs lists runs, the latest first, without their specs.
func (c *Client) Jobs(ctx context.Context, before string, limit int) ([]model.JobView, error) {
	return ask[[]model.JobView](ctx, c, MethodJobs, Page{From: before, Limit: limit})
}

// DeleteJob deletes a run and its items.
func (c *Client) DeleteJob(ctx context.Context, id string) error {
	_, err := slowly[None](ctx, c, MethodDeleteJob, id)
	return err
}

// Runs lists the latest runs of a saved job by its id, without their specs.
func (c *Client) Runs(ctx context.Context, job string, limit int) ([]model.JobView, error) {
	return ask[[]model.JobView](ctx, c, MethodRuns, Page{Text: job, Limit: limit})
}

// maxSpecs is how many bytes of specs go in one message.
const maxSpecs = 4 << 20

// SaveJobs saves many jobs, in several goes when they do not fit in a message.
func (c *Client) SaveJobs(ctx context.Context, specs []model.Spec) error {
	from, size := 0, 0
	for i, x := range specs {
		data, err := json.Marshal(x)
		if err != nil {
			return err
		}
		if size += len(data); size > maxSpecs && i > from {
			if _, err := slowly[None](ctx, c, MethodSaveJobs, specs[from:i]); err != nil {
				return err
			}
			from, size = i, len(data)
		}
	}
	if from == len(specs) {
		return nil
	}
	_, err := slowly[None](ctx, c, MethodSaveJobs, specs[from:])
	return err
}

// SavedJobs lists saved jobs by name, without their specs.
func (c *Client) SavedJobs(ctx context.Context, q model.SavedQuery) ([]model.SavedJob, error) {
	return ask[[]model.SavedJob](ctx, c, MethodSavedJobs, q)
}

// QueueSaved makes the jobs that match due, and says how many.
func (c *Client) QueueSaved(ctx context.Context, q model.SavedQuery) (int64, error) {
	return slowly[int64](ctx, c, MethodQueueSaved, q)
}

// EnableJob enables or disables a saved job.
func (c *Client) EnableJob(ctx context.Context, name string, on bool) (model.SavedJob, error) {
	return ask[model.SavedJob](ctx, c, MethodEnableJob, Enable{name, on})
}

// Missing returns those of the names that no saved job has.
func (c *Client) Missing(ctx context.Context, names []string) ([]string, error) {
	return ask[[]string](ctx, c, MethodMissing, names)
}

// DeleteSaved forgets a saved job.
func (c *Client) DeleteSaved(ctx context.Context, name string) error {
	return tell(ctx, c, MethodDeleteSaved, name)
}

// Corrections returns the latest corrections of a saved job by its id.
func (c *Client) Corrections(ctx context.Context, job string, limit int) ([]model.Correction, error) {
	return ask[[]model.Correction](ctx, c, MethodCorrections, Page{Text: job, Limit: limit})
}

// FindSites asks for sites, those about a topic if one is given.
type FindSites struct {
	Page
	Topic string `json:"topic,omitempty"`
}

// FindTopics asks for topics.
type FindTopics struct {
	Parent string `json:"parent,omitempty"`
	Search string `json:"search,omitempty"`
	Limit  int    `json:"limit"`
}

// Topics lists the topics under one, or at the top, or those with a text in
// their name.
func (c *Client) Topics(ctx context.Context, parent, search string, limit int) ([]model.Topic, error) {
	return ask[[]model.Topic](ctx, c, MethodTopics, FindTopics{parent, search, limit})
}

// FindMetrics asks for the numbers of sites.
type FindMetrics struct {
	Sort  string `json:"sort"`
	Limit int    `json:"limit"`
}

// Measure keeps the numbers of a run with its sites.
func (c *Client) Measure(ctx context.Context, sites map[string]model.SiteCounts) error {
	return tell(ctx, c, MethodMeasure, sites)
}

// SiteMetrics returns the numbers of the sites with the most of one of them.
func (c *Client) SiteMetrics(ctx context.Context, by string, limit int) ([]model.SiteMetrics, error) {
	return ask[[]model.SiteMetrics](ctx, c, MethodSiteMetrics, FindMetrics{Sort: by, Limit: limit})
}

// Revert undoes the last change of a saved job.
func (c *Client) Revert(ctx context.Context, name string) (model.SavedJob, error) {
	return ask[model.SavedJob](ctx, c, MethodRevert, name)
}

// Embedded says that vectors are now made by a model.
func (c *Client) Embedded(ctx context.Context, name string) error {
	_, err := bus.CallPatiently[string, None](ctx, c.b, Service, MethodEmbedded, name)
	return err
}
