// Package client is how other services reach the database: the store service is
// the only one that opens it.
package client

import (
	"context"
	"encoding/json"
	"time"

	"github.com/rangertaha/scratchy/internal/bus"
	"github.com/rangertaha/scratchy/internal/learn"
	"github.com/rangertaha/scratchy/internal/model"
)

// Service is the store's name.
const Service = "store"

// Methods.
const (
	MethodUnfinished         = "unfinished"
	MethodLose               = "lose"
	MethodSavedJob           = "saved_job"
	MethodLibrary            = "library"
	MethodSaveJob            = "save_job"
	MethodMakeDue            = "make_due"
	MethodClaimDue           = "claim_due"
	MethodRefuse             = "refuse"
	MethodAddItems           = "add_items"
	MethodItems              = "items"
	MethodSpecOf             = "spec_of"
	MethodItemsOfJob         = "items_of_job"
	MethodCorrections        = "corrections"
	MethodLessons            = "lessons"
	MethodLearned            = "learned"
	MethodClassify           = "classify"
	MethodSaw                = "saw"
	MethodBeliefs            = "beliefs"
	MethodModels             = "models"
	MethodFileAt             = "file_at"
	MethodTopics             = "topics"
	MethodOwnTopics          = "own_topics"
	MethodFeed               = "feed"
	MethodMeasure            = "measure"
	MethodSiteDays           = "site_days"
	MethodSiteTotals         = "site_totals"
	MethodStandards          = "standards"
	MethodStandardTypes      = "standard_types"
	MethodLast               = "last"
	MethodTagSite            = "tag_site"
	MethodTagByItems         = "tag_by_items"
	MethodAttach             = "attach"
	MethodSetImage           = "set_image"
	MethodFile               = "file"
	MethodForgetFiles        = "forget_files"
	MethodModel              = "model"
	MethodSaveModel          = "save_model"
	MethodResetModel         = "reset_model"
	MethodEmbedded           = "embedded"
	MethodUnembedded         = "unembedded"
	MethodSetVectors         = "set_vectors"
	MethodTypes              = "types"
	MethodType               = "type"
	MethodSaveTypes          = "save_types"
	MethodDeleteType         = "delete_type"
	MethodSites              = "sites"
	MethodSite               = "site"
	MethodSearchItems        = "search_items"
	MethodSimilarPatterns    = "similar_patterns"
	MethodToReview           = "to_review"
	MethodItem               = "item"
	MethodReview             = "review"
	MethodShared             = "shared"
	MethodDeleteShared       = "delete_shared"
	MethodSaveLibrary        = "save_library"
	MethodDeleteSaved        = "delete_saved"
	MethodPutJob             = "put_job"
	MethodJob                = "job"
	MethodJobs               = "jobs"
	MethodDeleteJob          = "delete_job"
	MethodRuns               = "runs"
	MethodRevisions          = "revisions"
	MethodSaveJobs           = "save_jobs"
	MethodSavedJobs          = "saved_jobs"
	MethodQueueSaved         = "queue_saved"
	MethodEnableJob          = "enable_job"
	MethodMissing            = "missing"
	MethodRevert             = "revert"
	MethodItemsOfSaved       = "items_of_saved"
	MethodCorrectionsOfSaved = "corrections_of_saved"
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

// Items asks for the items of a run after one of them.
type Items struct {
	Run string `json:"run"`
	// Item is an extractor's name, or empty for all.
	Item  string `json:"item,omitempty"`
	After uint64 `json:"after"`
	Limit int    `json:"limit"`
}

// Latest asks for the latest of something of the job that a run is of.
type Latest struct {
	Run   string `json:"run"`
	Limit int    `json:"limit"`
}

// Lessons asks for what was learned about at least so many jobs.
type Lessons struct {
	Jobs  int `json:"jobs"`
	Limit int `json:"limit"`
}

// Saved is a job's spec as it is saved. It is not Found when the job was
// changed or deleted since the run.
type Saved struct {
	Spec     model.Spec `json:"spec"`
	Revision int64      `json:"revision"`
	Found    bool       `json:"found"`
}

// Learned is what the analyzer made of a job.
type Learned struct {
	Spec    model.Spec     `json:"spec"`
	Based   int64          `json:"based"`
	Changed bool           `json:"changed"`
	Lessons []learn.Lesson `json:"lessons,omitempty"`
	Why     string         `json:"why,omitempty"`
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

// AddItems stores records, each once, or none of them if one cannot be.
func (c *Client) AddItems(ctx context.Context, l []model.Record) error {
	return tell(ctx, c, MethodAddItems, l)
}

// Items lists items of a run after one of them, fewer than limit when they are
// large. There are no more when there is none.
func (c *Client) Items(ctx context.Context, run, item string, after uint64, limit int) ([]model.Record, error) {
	return ask[[]model.Record](ctx, c, MethodItems, Items{run, item, after, limit})
}

// SpecOf returns the saved spec that a run was started from.
func (c *Client) SpecOf(ctx context.Context, run string) (Saved, error) {
	return bus.CallPatiently[string, Saved](ctx, c.b, Service, MethodSpecOf, run)
}

// ItemsOfJob returns the latest items of the job that a run is of.
func (c *Client) ItemsOfJob(ctx context.Context, run string, limit int) ([]learn.Item, error) {
	return ask[[]learn.Item](ctx, c, MethodItemsOfJob, Latest{run, limit})
}

// CorrectionsOf returns the latest corrections of the job that a run is of.
func (c *Client) CorrectionsOf(ctx context.Context, run string, limit int) ([]learn.Correction, error) {
	return ask[[]learn.Correction](ctx, c, MethodCorrections, Latest{run, limit})
}

// Lessons lists what was learned about at least so many jobs.
func (c *Client) Lessons(ctx context.Context, jobs, limit int) ([]learn.Lesson, error) {
	return ask[[]learn.Lesson](ctx, c, MethodLessons, Lessons{jobs, limit})
}

// Learned saves what the analyzer made of a job.
func (c *Client) Learned(ctx context.Context, l Learned) error {
	_, err := bus.CallPatiently[Learned, None](ctx, c.b, Service, MethodLearned, l)
	return err
}

// ClassifyItems gives items their type, and says how many.
func (c *Client) ClassifyItems(ctx context.Context, limit int) (int, error) {
	return ask[int](ctx, c, MethodClassify, limit)
}

// Embedded says that vectors are now made by a model.
func (c *Client) Embedded(ctx context.Context, name string) error {
	_, err := bus.CallPatiently[string, None](ctx, c.b, Service, MethodEmbedded, name)
	return err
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

// Review is what someone says of an item.
type Review struct {
	Seq    uint64       `json:"seq"`
	Review model.Review `json:"review"`
	By     string       `json:"by,omitempty"`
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

// Revert goes back to a revision of a saved job.
type Revert struct {
	Name string `json:"name"`
	To   int64  `json:"to"`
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

// SearchItems returns the items most like a vector.
func (c *Client) SearchItems(ctx context.Context, n Near) ([]model.Hit, error) {
	return slowly[[]model.Hit](ctx, c, MethodSearchItems, n)
}

// SimilarPatterns returns the URL patterns most like a vector, of other sites
// than the one in n.
func (c *Client) SimilarPatterns(ctx context.Context, n Near) ([]model.URLPattern, error) {
	return slowly[[]model.URLPattern](ctx, c, MethodSimilarPatterns, n)
}

// ToReview lists items for people or agents to look at.
func (c *Client) ToReview(ctx context.Context, f model.ReviewFilter) ([]model.Hit, error) {
	return slowly[[]model.Hit](ctx, c, MethodToReview, f)
}

// Item returns an item with what is known of it.
func (c *Client) Item(ctx context.Context, seq uint64) (model.Reviewed, error) {
	return ask[model.Reviewed](ctx, c, MethodItem, seq)
}

// Review stores what someone says of an item.
func (c *Client) Review(ctx context.Context, seq uint64, r model.Review, by string) (model.Reviewed, error) {
	return ask[model.Reviewed](ctx, c, MethodReview, Review{seq, r, by})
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

// Revisions lists the latest revisions of a saved job by its id.
func (c *Client) Revisions(ctx context.Context, job string, limit int) ([]model.Revision, error) {
	return ask[[]model.Revision](ctx, c, MethodRevisions, Page{Text: job, Limit: limit})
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

// Revert goes back to an earlier revision of a saved job.
func (c *Client) Revert(ctx context.Context, name string, to int64) (model.SavedJob, error) {
	return ask[model.SavedJob](ctx, c, MethodRevert, Revert{name, to})
}

// DeleteSaved forgets a saved job.
func (c *Client) DeleteSaved(ctx context.Context, name string) error {
	return tell(ctx, c, MethodDeleteSaved, name)
}

// ItemsOfSaved returns the latest items of a saved job by its name.
func (c *Client) ItemsOfSaved(ctx context.Context, name string, limit int) ([]learn.Item, error) {
	return ask[[]learn.Item](ctx, c, MethodItemsOfSaved, Page{Text: name, Limit: limit})
}

// Corrections returns the latest corrections of a saved job by its id.
func (c *Client) Corrections(ctx context.Context, job string, limit int) ([]learn.Correction, error) {
	return ask[[]learn.Correction](ctx, c, MethodCorrectionsOfSaved, Page{Text: job, Limit: limit})
}

// Sites asks about some sites.
type Sites struct {
	Sites []string `json:"sites"`
	Limit int      `json:"limit"`
}

// Saw adds how selectors did on the pages of a run.
func (c *Client) Saw(ctx context.Context, l []learn.Sighting) error {
	_, err := bus.CallPatiently[[]learn.Sighting, None](ctx, c.b, Service, MethodSaw, l)
	return err
}

// Beliefs lists what is known of the selectors tried on some sites.
func (c *Client) Beliefs(ctx context.Context, sites []string, limit int) ([]model.Belief, error) {
	return bus.Call[Sites, []model.Belief](ctx, c.b, Service, MethodBeliefs, Sites{sites, limit})
}

// SaveModel saves a model.
type SaveModel struct {
	Model model.Statistical `json:"model"`
	By    string            `json:"by,omitempty"`
}

// Models lists the models that decisions are made by.
func (c *Client) Models(ctx context.Context) ([]model.Statistical, error) {
	return ask[[]model.Statistical](ctx, c, MethodModels, None{})
}

// Model returns one model.
func (c *Client) Model(ctx context.Context, name string) (model.Statistical, error) {
	return ask[model.Statistical](ctx, c, MethodModel, name)
}

// SaveModel changes a model.
func (c *Client) SaveModel(ctx context.Context, m model.Statistical, by string) error {
	return tell(ctx, c, MethodSaveModel, SaveModel{m, by})
}

// ResetModel goes back to a model's built-in values.
func (c *Client) ResetModel(ctx context.Context, name string) error {
	return tell(ctx, c, MethodResetModel, name)
}

// FileAt asks for the file at a URL.
type FileAt struct {
	URL   string    `json:"url"`
	Since time.Time `json:"since"`
}

// Attach links an item to a file.
type Attach struct {
	Item  string `json:"item"`
	Job   string `json:"job"`
	Fresh bool   `json:"fresh,omitempty"`
	model.Attached
}

// FileOf is a file and some of the items that have it.
type FileOf struct {
	File  *model.File    `json:"file"`
	Items []model.Record `json:"items"`
}

// Forget asks to remove files that no item has.
type Forget struct {
	Before time.Time `json:"before"`
	Limit  int       `json:"limit"`
}

// FileAt returns the file that a URL held, if that was seen since a time.
func (c *Client) FileAt(ctx context.Context, url string, since time.Time) (*model.File, error) {
	return ask[*model.File](ctx, c, MethodFileAt, FileAt{url, since})
}

// Attach links an item to a file, or says why it has none.
func (c *Client) Attach(ctx context.Context, a model.Attached, fresh bool) error {
	_, err := bus.CallPatiently[Attach, None](ctx, c.b, Service, MethodAttach, Attach{a.Item, a.Job, fresh, a})
	return err
}

// SetImage saves what was found out about an image.
func (c *Client) SetImage(ctx context.Context, f model.File) error {
	_, err := bus.CallPatiently[model.File, None](ctx, c.b, Service, MethodSetImage, f)
	return err
}

// File returns a file and some of the items that have it.
func (c *Client) File(ctx context.Context, id string) (FileOf, error) {
	return ask[FileOf](ctx, c, MethodFile, id)
}

// ForgetFiles removes files that no item has, and returns their ids.
func (c *Client) ForgetFiles(ctx context.Context, before time.Time, limit int) ([]string, error) {
	return ask[[]string](ctx, c, MethodForgetFiles, Forget{before, limit})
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

// TagSite says what a site is about, and what not.
type TagSite struct {
	Site   string   `json:"site"`
	Add    []string `json:"add,omitempty"`
	Remove []string `json:"remove,omitempty"`
	By     string   `json:"by,omitempty"`
}

// Topics lists the topics under one, or at the top, or those with a text in
// their name.
func (c *Client) Topics(ctx context.Context, parent, search string, limit int) ([]model.Topic, error) {
	return ask[[]model.Topic](ctx, c, MethodTopics, FindTopics{parent, search, limit})
}

// OwnTopics lists the topics that are not from IPTC.
func (c *Client) OwnTopics(ctx context.Context) ([]model.Topic, error) {
	return ask[[]model.Topic](ctx, c, MethodOwnTopics, None{})
}

// TagSite says which topics a site is about, and which not.
func (c *Client) TagSite(ctx context.Context, t TagSite) error { return tell(ctx, c, MethodTagSite, t) }

// TagByItems replaces the topics that sites have because their items name them.
func (c *Client) TagByItems(ctx context.Context, sites map[string][]model.SiteTopic) error {
	return tell(ctx, c, MethodTagByItems, sites)
}

// Feed returns items in the order they were stored; see the store.
func (c *Client) Feed(ctx context.Context, f model.Feed) ([]model.FeedItem, error) {
	return ask[[]model.FeedItem](ctx, c, MethodFeed, f)
}

// Last returns the seq of the newest item.
func (c *Client) Last(ctx context.Context) (uint64, error) {
	return ask[uint64](ctx, c, MethodLast, None{})
}

// Standards lists the metadata standards.
func (c *Client) Standards(ctx context.Context) ([]model.Standard, error) {
	return ask[[]model.Standard](ctx, c, MethodStandards, None{})
}

// StandardTypes lists types of one standard or of all, those with a text in
// their name or in that of a prop.
func (c *Client) StandardTypes(ctx context.Context, standard, search string, limit int) ([]model.StandardType, error) {
	return ask[[]model.StandardType](ctx, c, MethodStandardTypes, FindTopics{Parent: standard, Search: search, Limit: limit})
}

// FindMetrics asks for the numbers of a site by day, or for the totals of sites.
type FindMetrics struct {
	Site  string `json:"site,omitempty"`
	Days  int    `json:"days"`
	Sort  string `json:"sort,omitempty"`
	Limit int    `json:"limit,omitempty"`
}

// Measure adds to the numbers of sites today.
func (c *Client) Measure(ctx context.Context, sites map[string]model.SiteCounts) error {
	return tell(ctx, c, MethodMeasure, sites)
}

// SiteDays returns the numbers of a site by day, the newest first.
func (c *Client) SiteDays(ctx context.Context, site string, days int) ([]model.SiteMetrics, error) {
	return ask[[]model.SiteMetrics](ctx, c, MethodSiteDays, FindMetrics{Site: site, Days: days})
}

// SiteTotals returns the numbers of sites over some days, sorted by one of them.
func (c *Client) SiteTotals(ctx context.Context, days int, by string, limit int) ([]model.SiteMetrics, error) {
	return ask[[]model.SiteMetrics](ctx, c, MethodSiteTotals, FindMetrics{Days: days, Sort: by, Limit: limit})
}
