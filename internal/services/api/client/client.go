// Package client is the client of the HTTP API. The command line and the
// MCP server use it.
package client

import (
	"bytes"
	"context"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"strconv"
	"strings"
	"time"

	"github.com/rangertaha/scratchy/internal/bus"
	"github.com/rangertaha/scratchy/internal/metrics"
	"github.com/rangertaha/scratchy/internal/model"
	downloaderclient "github.com/rangertaha/scratchy/internal/services/downloader/client"
	jobclient "github.com/rangertaha/scratchy/internal/services/job/client"
	managerclient "github.com/rangertaha/scratchy/internal/services/manager/client"
	operatorclient "github.com/rangertaha/scratchy/internal/services/operator/client"
	storeclient "github.com/rangertaha/scratchy/internal/services/store/client"
)

// Service is the API server's name.
const Service = "api"

// HCL is the content type of a job spec.
const HCL = "application/hcl"

// Client calls the API.
type Client struct {
	// By is sent with what is saved: "agent" for an AI agent.
	By          string
	base, token string
	http        *http.Client
}

// New returns a client of the server at base.
func New(base, token string) *Client {
	return &Client{base: strings.TrimSuffix(base, "/"), token: token, http: &http.Client{Timeout: time.Minute}}
}

func (c *Client) do(ctx context.Context, method, path, contentType string, body io.Reader, out any) error {
	req, err := http.NewRequestWithContext(ctx, method, c.base+path, body)
	if err != nil {
		return err
	}
	if contentType != "" {
		req.Header.Set("Content-Type", contentType)
	}
	if c.token != "" {
		req.Header.Set("Authorization", "Bearer "+c.token)
	}
	resp, err := c.http.Do(req)
	if err != nil {
		return fmt.Errorf("is the scratchy server running? %w", err)
	}
	defer func() { _ = resp.Body.Close() }()
	data, err := io.ReadAll(resp.Body)
	if err != nil {
		return err
	}
	if resp.StatusCode/100 != 2 {
		e := &model.Error{}
		if json.Unmarshal(data, e) != nil || e.Message == "" {
			return fmt.Errorf("the server answered %s", resp.Status)
		}
		return e
	}
	if out == nil {
		return nil
	}
	if w, ok := out.(io.Writer); ok {
		_, err := w.Write(data)
		return err
	}
	return json.Unmarshal(data, out)
}

// Submit starts a job from a spec in HCL. file names it in error messages.
func (c *Client) Submit(ctx context.Context, file, source string) (j model.Job, err error) {
	return j, c.do(ctx, http.MethodPost, "/v1/jobs?file="+url.QueryEscape(file), HCL, strings.NewReader(source), &j)
}

// Try applies a spec to one page, its first start URL when page is empty.
func (c *Client) Try(ctx context.Context, file, source, page string) (t downloaderclient.Tried, err error) {
	q := url.Values{"file": {file}, "url": {page}}
	return t, c.do(ctx, http.MethodPost, "/v1/try?"+q.Encode(), HCL, strings.NewReader(source), &t)
}

// ImportDomains adds the domains in text, one to a line, to a list, or
// replaces what it held.
func (c *Client) ImportDomains(ctx context.Context, list, text string, replace bool) (out jobclient.Imported, err error) {
	method := http.MethodPost
	if replace {
		method = http.MethodPut
	}
	return out, c.do(ctx, method, "/v1/domains/"+url.PathEscape(list), "text/plain", strings.NewReader(text), &out)
}

// DomainLists lists the imported lists.
func (c *Client) DomainLists(ctx context.Context) (out []jobclient.List, err error) {
	return out, c.do(ctx, http.MethodGet, "/v1/domains", "", nil, &out)
}

// Domains returns a list with its domains.
func (c *Client) Domains(ctx context.Context, list string) (out jobclient.List, err error) {
	return out, c.do(ctx, http.MethodGet, "/v1/domains/"+url.PathEscape(list), "", nil, &out)
}

// DeleteDomains removes a list. Jobs already started keep its domains.
func (c *Client) DeleteDomains(ctx context.Context, list string) error {
	return c.do(ctx, http.MethodDelete, "/v1/domains/"+url.PathEscape(list), "", nil, nil)
}

// Jobs lists jobs, newest first, older than the id before when it is set.
func (c *Client) Jobs(ctx context.Context, before string, limit int) (out []model.JobView, err error) {
	q := url.Values{"before": {before}, "limit": {strconv.Itoa(limit)}}
	return out, c.do(ctx, http.MethodGet, "/v1/jobs?"+q.Encode(), "", nil, &out)
}

// Job returns a job and its progress.
func (c *Client) Job(ctx context.Context, id string) (j model.JobView, err error) {
	return j, c.do(ctx, http.MethodGet, "/v1/jobs/"+url.PathEscape(id), "", nil, &j)
}

// Control pauses, resumes or cancels a job.
func (c *Client) Control(ctx context.Context, id, action string) (j model.Job, err error) {
	return j, c.do(ctx, http.MethodPost, "/v1/jobs/"+url.PathEscape(id)+"/"+url.PathEscape(action), "", nil, &j)
}

// Delete removes a finished job and its items.
func (c *Client) Delete(ctx context.Context, id string) error {
	return c.do(ctx, http.MethodDelete, "/v1/jobs/"+url.PathEscape(id), "", nil, nil)
}

// Items lists a job's items after a sequence number.
func (c *Client) Items(ctx context.Context, id, item string, after uint64, limit int) (out []model.Record, err error) {
	q := url.Values{"item": {item}, "after": {strconv.FormatUint(after, 10)}, "limit": {strconv.Itoa(limit)}}
	return out, c.do(ctx, http.MethodGet, "/v1/jobs/"+url.PathEscape(id)+"/items?"+q.Encode(), "", nil, &out)
}

// Save keeps a job under its name without running it.
func (c *Client) Save(ctx context.Context, file, source string) (j model.SavedJob, err error) {
	return c.Change(ctx, file, source, 0)
}

// Change saves a job that was read at a revision, and fails if someone else
// has changed it since.
func (c *Client) Change(ctx context.Context, file, source string, revision int64) (j model.SavedJob, err error) {
	q := url.Values{"file": {file}, "revision": {strconv.FormatInt(revision, 10)}, "by": {c.By}}
	return j, c.do(ctx, http.MethodPost, "/v1/saved?"+q.Encode(), HCL, strings.NewReader(source), &j)
}

// File is a job file.
type File struct {
	Name   string `json:"name"`
	Source string `json:"source"`
}

// SavedMany is what became of many files. Errors holds those not saved.
type SavedMany struct {
	Saved  int               `json:"saved"`
	Errors map[string]string `json:"errors,omitempty"`
}

// SaveMany keeps many jobs without running them. All the files together may
// have MaxBatch bytes.
func (c *Client) SaveMany(ctx context.Context, files []File) (out SavedMany, err error) {
	data, err := json.Marshal(files)
	if err != nil {
		return out, err
	}
	return out, c.do(ctx, http.MethodPost, "/v1/saved/batch", "application/json", bytes.NewReader(data), &out)
}

// MaxBatch is the most bytes of job files to send at once.
const MaxBatch = 400 << 10

// SavedJobs lists saved jobs by name. The query may hold q, country, topic,
// status, enabled, after and limit.
func (c *Client) SavedJobs(ctx context.Context, q url.Values) (out []model.SavedJob, err error) {
	return out, c.do(ctx, http.MethodGet, "/v1/saved?"+q.Encode(), "", nil, &out)
}

// SavedJob returns a saved job with its spec, its file and its latest runs.
func (c *Client) SavedJob(ctx context.Context, name string) (j model.SavedSpec, err error) {
	return j, c.do(ctx, http.MethodGet, "/v1/saved/"+url.PathEscape(name), "", nil, &j)
}

// Run starts a saved job now.
func (c *Client) Run(ctx context.Context, name string) (j model.Job, err error) {
	return j, c.do(ctx, http.MethodPost, "/v1/saved/"+url.PathEscape(name)+"/run", "", nil, &j)
}

// Enable switches a saved job's schedule on or off.
func (c *Client) Enable(ctx context.Context, name string, on bool) (j model.SavedJob, err error) {
	verb := "disable"
	if on {
		verb = "enable"
	}
	return j, c.do(ctx, http.MethodPost, "/v1/saved/"+url.PathEscape(name)+"/"+verb, "", nil, &j)
}

// DeleteSaved forgets a saved job; its past runs stay.
func (c *Client) DeleteSaved(ctx context.Context, name string) error {
	return c.do(ctx, http.MethodDelete, "/v1/saved/"+url.PathEscape(name), "", nil, nil)
}

// Services lists the running services.
func (c *Client) Services(ctx context.Context) (o managerclient.Overview, err error) {
	return o, c.do(ctx, http.MethodGet, "/v1/services", "", nil, &o)
}

// Metrics lists the metrics of all services, or of the one named.
func (c *Client) Metrics(ctx context.Context, service string) (out []metrics.Value, err error) {
	return out, c.do(ctx, http.MethodGet, "/v1/metrics?service="+url.QueryEscape(service), "", nil, &out)
}

// Dead lists messages that kept failing.
func (c *Client) Dead(ctx context.Context) (out []bus.Letter, err error) {
	return out, c.do(ctx, http.MethodGet, "/v1/dead", "", nil, &out)
}

// Redrive tries failed messages again, of one job or of all.
func (c *Client) Redrive(ctx context.Context, job string) (out operatorclient.Redriven, err error) {
	return out, c.do(ctx, http.MethodPost, "/v1/dead/redrive?job="+url.QueryEscape(job), "", nil, &out)
}

// RunMany queues every enabled saved job that matches q, country and topic in
// the query, and says how many.
func (c *Client) RunMany(ctx context.Context, q url.Values) (int, error) {
	var out struct{ Queued int }
	err := c.do(ctx, http.MethodPost, "/v1/saved/run?"+q.Encode(), "", nil, &out)
	return out.Queued, err
}

// Crawled is what became of a list, which has a saved job for each domain.
// Those not queued are disabled or under way already.
type Crawled struct {
	List string `json:"list"`
	Jobs int    `json:"jobs"`
	// Saved is how many were made now; the others were there.
	Saved  int `json:"saved"`
	Queued int `json:"queued"`
}

// CrawlDomains sees that each domain in a list has a job, and queues them.
// pattern is a job spec without start_urls for the new ones, or empty. With
// replace it takes the place of the jobs there are too.
func (c *Client) CrawlDomains(ctx context.Context, list, file, pattern string, replace bool) (out Crawled, err error) {
	q := url.Values{"file": {file}, "replace": {strconv.FormatBool(replace)}}
	return out, c.do(ctx, http.MethodPost, "/v1/domains/"+url.PathEscape(list)+"/crawl?"+q.Encode(), HCL, strings.NewReader(pattern), &out)
}

// Revert goes back to an earlier revision of a saved job; 0 is the last but one.
func (c *Client) Revert(ctx context.Context, name string, revision int64) (j model.SavedJob, err error) {
	return j, c.do(ctx, http.MethodPost, "/v1/saved/"+url.PathEscape(name)+"/revert?revision="+strconv.FormatInt(revision, 10), "", nil, &j)
}

// Shared lists the pattern sets, selectors and extractors that jobs share.
func (c *Client) Shared(ctx context.Context) (out []model.Shared, err error) {
	return out, c.do(ctx, http.MethodGet, "/v1/shared", "", nil, &out)
}

// Share adds the patterns, selectors and extractor blocks of a file to the library, over
// those of the same names.
func (c *Client) Share(ctx context.Context, file, source string) (saved int, err error) {
	var out struct{ Saved int }
	err = c.do(ctx, http.MethodPost, "/v1/shared?file="+url.QueryEscape(file), HCL, strings.NewReader(source), &out)
	return out.Saved, err
}

// DeleteShared removes something from the library that no job uses.
func (c *Client) DeleteShared(ctx context.Context, kind, name string) error {
	return c.do(ctx, http.MethodDelete, "/v1/shared/"+url.PathEscape(kind)+"/"+url.PathEscape(name), "", nil, nil)
}

// Evidence returns what there is to improve a saved job by.
func (c *Client) Evidence(ctx context.Context, name string) (e model.Evidence, err error) {
	return e, c.do(ctx, http.MethodGet, "/v1/saved/"+url.PathEscape(name)+"/evidence", "", nil, &e)
}

// Compare says what a changed spec would do with the job's cached pages.
func (c *Client) Compare(ctx context.Context, name, file, source string) (out model.Comparison, err error) {
	return out, c.do(ctx, http.MethodPost, "/v1/saved/"+url.PathEscape(name)+"/compare?file="+url.QueryEscape(file), HCL, strings.NewReader(source), &out)
}

// Search finds items by what they say. q has item, domain and limit.
func (c *Client) Search(ctx context.Context, text string, q url.Values) (l []model.Hit, err error) {
	if q == nil {
		q = url.Values{}
	}
	q.Set("q", text)
	return l, c.do(ctx, http.MethodGet, "/v1/search?"+q.Encode(), "", nil, &l)
}

// Sites lists sites; q has q, after and limit.
func (c *Client) Sites(ctx context.Context, q url.Values) (l []model.Site, err error) {
	return l, c.do(ctx, http.MethodGet, "/v1/sites?"+q.Encode(), "", nil, &l)
}

// Site returns a site with its kinds of URL and the sites like it.
func (c *Client) Site(ctx context.Context, name string) (s model.Site, err error) {
	return s, c.do(ctx, http.MethodGet, "/v1/sites/"+url.PathEscape(name), "", nil, &s)
}

// SiteDays returns the numbers of a site for each of the last days.
func (c *Client) SiteDays(ctx context.Context, name string, days int) (l []model.SiteMetrics, err error) {
	return l, c.do(ctx, http.MethodGet, "/v1/sites/"+url.PathEscape(name)+"/metrics?days="+strconv.Itoa(days), "", nil, &l)
}

// SiteTotals returns the numbers of sites over the last days, sorted by fetches,
// bytes, items, errors, throttled or slow.
func (c *Client) SiteTotals(ctx context.Context, days int, by string, limit int) (l []model.SiteMetrics, err error) {
	q := url.Values{"days": {strconv.Itoa(days)}, "sort": {by}, "limit": {strconv.Itoa(limit)}}
	return l, c.do(ctx, http.MethodGet, "/v1/site-metrics?"+q.Encode(), "", nil, &l)
}

// URLPatterns finds the kinds of URL on other sites that are like one.
func (c *Client) URLPatterns(ctx context.Context, like string) (l []model.URLPattern, err error) {
	return l, c.do(ctx, http.MethodGet, "/v1/url-patterns?url="+url.QueryEscape(like), "", nil, &l)
}

// ToReview lists items nobody has reviewed; q has job, domain, item, odd,
// before and limit.
func (c *Client) ToReview(ctx context.Context, q url.Values) (l []model.Hit, err error) {
	return l, c.do(ctx, http.MethodGet, "/v1/review?"+q.Encode(), "", nil, &l)
}

// Item returns an item by its number, with its corrections.
func (c *Client) Item(ctx context.Context, seq uint64) (i model.Reviewed, err error) {
	return i, c.do(ctx, http.MethodGet, fmt.Sprintf("/v1/items/%d", seq), "", nil, &i)
}

// Review says whether an item is right and corrects it.
func (c *Client) Review(ctx context.Context, seq uint64, in model.Review) (i model.Reviewed, err error) {
	data, err := json.Marshal(in)
	if err != nil {
		return i, err
	}
	return i, c.do(ctx, http.MethodPost, fmt.Sprintf("/v1/items/%d/review?by=%s", seq, url.QueryEscape(c.By)), "application/json", strings.NewReader(string(data)), &i)
}

// Types lists the kinds of item.
func (c *Client) Types(ctx context.Context) (l []model.SavedType, err error) {
	return l, c.do(ctx, http.MethodGet, "/v1/types", "", nil, &l)
}

// SaveTypes adds the types in a file, or changes them, and returns them all.
func (c *Client) SaveTypes(ctx context.Context, file, source string) (l []model.SavedType, err error) {
	q := url.Values{"file": {file}, "by": {c.By}}
	return l, c.do(ctx, http.MethodPost, "/v1/types?"+q.Encode(), HCL, strings.NewReader(source), &l)
}

// Schema returns a type as a JSON Schema, to make a form of.
func (c *Client) Schema(ctx context.Context, name string) (s map[string]any, err error) {
	return s, c.do(ctx, http.MethodGet, "/v1/types/"+url.PathEscape(name)+"/schema", "", nil, &s)
}

// Topics lists the IPTC topics under one, or at the top, or those with a text in
// their name.
func (c *Client) Topics(ctx context.Context, parent, search string, limit int) (l []model.Topic, err error) {
	q := url.Values{"parent": {parent}, "q": {search}, "limit": {strconv.Itoa(limit)}}
	return l, c.do(ctx, http.MethodGet, "/v1/topics?"+q.Encode(), "", nil, &l)
}

// TagSite says which topics a site is about, and which not. by is agent, or
// empty for a person.
func (c *Client) TagSite(ctx context.Context, site string, add, remove []string, by string) (s model.Site, err error) {
	data, err := json.Marshal(map[string][]string{"add": add, "remove": remove})
	if err != nil {
		return s, err
	}
	return s, c.do(ctx, http.MethodPost, "/v1/sites/"+url.PathEscape(site)+"/topics?by="+url.QueryEscape(by), "application/json", bytes.NewReader(data), &s)
}

// Standards lists the metadata standards, such as schema.org.
func (c *Client) Standards(ctx context.Context) (l []model.Standard, err error) {
	return l, c.do(ctx, http.MethodGet, "/v1/standards", "", nil, &l)
}

// StandardTypes lists types of one standard or of all, those with a text in
// their name or in that of a prop.
func (c *Client) StandardTypes(ctx context.Context, standard, search string, limit int) (l []model.StandardType, err error) {
	q := url.Values{"standard": {standard}, "q": {search}, "limit": {strconv.Itoa(limit)}}
	return l, c.do(ctx, http.MethodGet, "/v1/standard-types?"+q.Encode(), "", nil, &l)
}

// StandardType is a type of a standard, and the item type made of it.
type StandardType struct {
	model.StandardType
	ItemType model.ItemType `json:"item_type"`
	// Source is the item type as HCL, for SaveTypes.
	Source string `json:"source"`
}

// StandardType returns a type such as schema:Recipe. With all, the item type has
// every prop it can have.
func (c *Client) StandardType(ctx context.Context, name string, all bool) (t StandardType, err error) {
	std, of, _ := strings.Cut(name, ":")
	path := "/v1/standard-types/" + url.PathEscape(std) + "/" + url.PathEscape(of)
	if all {
		path += "?all=1"
	}
	return t, c.do(ctx, http.MethodGet, path, "", nil, &t)
}

// File returns a file and some of the items that have it.
func (c *Client) File(ctx context.Context, id string) (f storeclient.FileOf, err error) {
	return f, c.do(ctx, http.MethodGet, "/v1/files/"+url.PathEscape(id), "", nil, &f)
}

// Content writes what a file holds, or its thumbnail, to out.
func (c *Client) Content(ctx context.Context, id string, thumbnail bool, out io.Writer) error {
	path := "/v1/files/" + url.PathEscape(id) + "/content"
	if thumbnail {
		path += "?thumbnail=1"
	}
	return c.do(ctx, http.MethodGet, path, "", nil, out)
}

// Models lists the models that decisions are made by.
func (c *Client) Models(ctx context.Context) (l []model.Statistical, err error) {
	return l, c.do(ctx, http.MethodGet, "/v1/models", "", nil, &l)
}

// Model returns one model.
func (c *Client) Model(ctx context.Context, name string) (m model.Statistical, err error) {
	return m, c.do(ctx, http.MethodGet, "/v1/models/"+url.PathEscape(name), "", nil, &m)
}

// SaveModel changes a model and returns it as it is now.
func (c *Client) SaveModel(ctx context.Context, m model.Statistical) (now model.Statistical, err error) {
	data, err := json.Marshal(m)
	if err != nil {
		return now, err
	}
	return now, c.do(ctx, http.MethodPut, "/v1/models/"+url.PathEscape(m.Name), "application/json", bytes.NewReader(data), &now)
}

// ResetModel goes back to a model's built-in values.
func (c *Client) ResetModel(ctx context.Context, name string) error {
	return c.do(ctx, http.MethodDelete, "/v1/models/"+url.PathEscape(name), "", nil, nil)
}

// Draft makes a job that looks for items of some types, without saving it.
func (c *Client) Draft(ctx context.Context, name string, urls, types []string) (d model.Drafted, err error) {
	q := url.Values{"name": {name}, "url": urls, "type": types}
	return d, c.do(ctx, http.MethodGet, "/v1/draft?"+q.Encode(), "", nil, &d)
}

// DeleteType removes a type; its items stay.
func (c *Client) DeleteType(ctx context.Context, name string) error {
	return c.do(ctx, http.MethodDelete, "/v1/types/"+url.PathEscape(name), "", nil, nil)
}

// Check says how the latest run of a saved job went and what is wrong with it.
func (c *Client) Check(ctx context.Context, name string) (out model.Check, err error) {
	return out, c.do(ctx, http.MethodGet, "/v1/saved/"+url.PathEscape(name)+"/check", "", nil, &out)
}

// RunAndCheck runs a saved job and checks what it found. After wait it returns
// what there is to say so far.
func (c *Client) RunAndCheck(ctx context.Context, name string, wait time.Duration) (model.Check, error) {
	run, err := c.Run(ctx, name)
	if err != nil {
		return model.Check{}, err
	}
	return c.WaitAndCheck(ctx, name, run.ID, wait)
}

// WaitAndCheck checks a job once its run, or the latest one, is over.
func (c *Client) WaitAndCheck(ctx context.Context, name, run string, wait time.Duration) (model.Check, error) {
	over, final := time.Now().Add(wait), false
	for {
		out, err := c.Check(ctx, name)
		// The report may come a moment after the run is over.
		if err != nil || (final && out.Final) || time.Now().After(over) {
			return out, err
		}
		final = out.Final && (run == "" || out.Run == run)
		if out.State == model.Paused {
			return out, nil
		}
		select {
		case <-ctx.Done():
			return out, ctx.Err()
		case <-time.After(700 * time.Millisecond):
		}
	}
}
