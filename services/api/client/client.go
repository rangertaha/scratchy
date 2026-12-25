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

	"github.com/rangertaha/scratchy/pkg/bus"
	"github.com/rangertaha/scratchy/pkg/metrics"
	"github.com/rangertaha/scratchy/pkg/model"
	downloaderclient "github.com/rangertaha/scratchy/services/downloader/client"
	jobclient "github.com/rangertaha/scratchy/services/job/client"
	managerclient "github.com/rangertaha/scratchy/services/manager/client"
	operatorclient "github.com/rangertaha/scratchy/services/operator/client"
)

// Service is the API server's name.
const Service = "api"

// HCL is the content type of a job spec.
const HCL = "application/hcl"

// Client calls the API.
type Client struct {
	base, token string
	http        *http.Client
}

// New returns a client of the server at base.
func New(base, token string) *Client {
	return &Client{strings.TrimSuffix(base, "/"), token, &http.Client{Timeout: time.Minute}}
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
	q := url.Values{"file": {file}, "revision": {strconv.FormatInt(revision, 10)}}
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

// Shared lists the pattern sets and extractors that jobs share.
func (c *Client) Shared(ctx context.Context) (out []model.Shared, err error) {
	return out, c.do(ctx, http.MethodGet, "/v1/shared", "", nil, &out)
}

// Share adds the patterns and extractor blocks of a file to the library, over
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
