// Package client is how other services use the downloader.
package client

import (
	"context"
	"encoding/json"
	"fmt"
	"time"

	"github.com/rangertaha/scratchy/internal/bus"
	"github.com/rangertaha/scratchy/internal/files"
	"github.com/rangertaha/scratchy/internal/learn"
	"github.com/rangertaha/scratchy/internal/model"
	"github.com/rangertaha/scratchy/internal/weburl"
)

// Service is the downloader's name.
const Service = "downloader"

// KindFetch is the work of downloading a page.
const KindFetch = "fetch"

// Fetch asks for one page.
type Fetch struct {
	Job     string `json:"job"`
	URL     string `json:"url"`
	FP      string `json:"fp"`
	Depth   int    `json:"depth"`
	Attempt int    `json:"attempt"`
	// Redrive is the dead letter this comes from when its run has finished.
	// The page's items are stored then, but its links are not followed.
	Redrive uint64 `json:"redrive,omitempty"`
}

// MethodTry applies a spec to one page.
const MethodTry = "try"

// Try asks what a job spec makes of one page.
type Try struct {
	File   string `json:"file,omitempty"`
	Source string `json:"source"`
	// URL is the page; empty means the spec's first start URL.
	URL string `json:"url,omitempty"`
}

// Record is a record of a page that was tried.
type Record struct {
	Extractor string         `json:"extractor"`
	Values    map[string]any `json:"values"`
	// Missing are the required props it lacks. A job drops such a record.
	Missing []string `json:"missing,omitempty"`
}

// Tried is what the spec made of it.
type Tried struct {
	URL         string   `json:"url"`
	Status      int      `json:"status"`
	ContentType string   `json:"content_type,omitempty"`
	Location    string   `json:"location,omitempty"`
	RuleApplies bool     `json:"rule_applies"`
	Records     []Record `json:"records,omitempty"`
	Links       []string `json:"links,omitempty"`
}

// MethodSave downloads a file.
const MethodSave = "save"

// Save asks for a file by the rules of a job.
type Save struct {
	Job string `json:"job"`
	URL string `json:"url"`
	// Most is how many bytes it may have.
	Most int64 `json:"most"`
}

// ID names one attempt at one page.
func (f Fetch) ID() string {
	if f.Redrive != 0 {
		return fmt.Sprintf("%s.%d.redrive.%d", f.FP, f.Attempt, f.Redrive)
	}
	return fmt.Sprintf("%s.%d", f.FP, f.Attempt)
}

// For reports whether a job still has a use for the page.
func (f Fetch) For(j model.Job) bool {
	return !j.State.Terminal() || (f.Redrive != 0 && j.State != model.Cancelled)
}

// Client queues work for the downloader.
type Client struct{ b *bus.Bus }

// New returns a client.
func New(b *bus.Bus) *Client { return &Client{b} }

// Try applies a spec to one page without starting a job.
func (c *Client) Try(ctx context.Context, t Try) (Tried, error) {
	return bus.CallSlow[Try, Tried](ctx, c.b, Service, MethodTry, t)
}

// Save downloads a file into the file store. An error of kind invalid or not
// found means that trying again will not help.
func (c *Client) Save(ctx context.Context, s Save) (model.File, error) {
	return bus.CallSlow[Save, model.File](ctx, c.b, Service, MethodSave, s)
}

// Fetch queues a page for download.
func (c *Client) Fetch(ctx context.Context, f Fetch) error {
	return c.b.Send(ctx, KindFetch, f.Job, f.ID(), f)
}

// Cached is a page as the downloader keeps it.
type Cached struct {
	URL         string    `json:"url"`
	ContentType string    `json:"content_type"`
	FetchedAt   time.Time `json:"fetched_at"`
	Size        int       `json:"size"`
	Body        []byte    `json:"body"` // compressed
}

// CacheKey is the name of the file for a page's fingerprint.
func CacheKey(fp string) string { return fp[:2] + "/" + fp + ".json" }

// AddCached adds up to most pages that the cache still has to samples. One that
// expired, or that another server keeps, is left out.
func AddCached(ctx context.Context, cache *files.Store, samples []learn.Sample, urls []string, most int) []learn.Sample {
	have := map[string]bool{}
	for _, s := range samples {
		have[weburl.Fingerprint(s.URL)] = true
	}
	for _, u := range urls {
		fp := weburl.Fingerprint(u)
		if most == 0 {
			break
		}
		if have[fp] {
			continue
		}
		have[fp] = true
		data, err := cache.Read(ctx, CacheKey(fp))
		if err != nil {
			continue
		}
		var p Cached
		if json.Unmarshal(data, &p) != nil {
			continue
		}
		if s := (learn.Sample{URL: u, ContentType: p.ContentType, Body: p.Body}); s.Unpack() {
			samples = append(samples, s)
			most--
		}
	}
	return samples
}
