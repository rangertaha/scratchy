// Package client is how other services use the downloader.
package client

import (
	"context"
	"encoding/json"
	"fmt"
	"time"

	"github.com/rangertaha/scratchy/internal/bus"
	"github.com/rangertaha/scratchy/internal/extract"
	"github.com/rangertaha/scratchy/internal/files"
	"github.com/rangertaha/scratchy/internal/model"
	"github.com/rangertaha/scratchy/internal/tune"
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

// MethodProbe looks at the start of a page.
const MethodProbe = "probe"

// Probe asks what is at a URL.
type Probe struct {
	URL string `json:"url"`
	// Bytes is how much to read at most; 0 is ProbeBytes.
	Bytes int64 `json:"bytes,omitempty"`
}

// ProbeBytes is enough for the head of nearly every page.
const ProbeBytes = 64 << 10

// Probed is what a URL has.
type Probed struct {
	URL string `json:"url"`
	// Final is where redirects lead.
	Final       string `json:"final,omitempty"`
	Status      int    `json:"status"`
	ContentType string `json:"content_type,omitempty"`
	// Size is the whole page's as the site gives it, which may be compressed.
	Size int64 `json:"size,omitempty"`
	Read int   `json:"read"`
	// Cut is set when the page goes on after what was read.
	Cut    bool  `json:"cut,omitempty"`
	Millis int64 `json:"millis"`
	extract.Head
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

// Probe looks at the start of a page.
func (c *Client) Probe(ctx context.Context, p Probe) (Probed, error) {
	return bus.CallSlow[Probe, Probed](ctx, c.b, Service, MethodProbe, p)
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
	// Cut is set when the page was longer than the job wanted.
	Cut  bool   `json:"cut,omitempty"`
	Body []byte `json:"body"` // compressed
}

// CacheKey is the name of the file for a page's fingerprint.
func CacheKey(fp string) string { return fp[:2] + "/" + fp + ".json" }

// Rendered is the fingerprint of a page as a browser shows it, by that of the page as it
// was sent.
func Rendered(fp string) string { return weburl.Fingerprint("rendered\n" + fp) }

// FromCache reads up to most pages that the cache still has, as a job with this render
// setting saw them. One that expired, or that another server keeps, is left out.
func FromCache(ctx context.Context, cache *files.Store, render string, urls []string, most int) (out []tune.Sample) {
	have := map[string]bool{}
	for _, u := range urls {
		if len(out) == most {
			break
		}
		fp := weburl.Fingerprint(u)
		if have[fp] {
			continue
		}
		have[fp] = true
		names := []string{Rendered(fp), fp}
		if render == model.RenderNever {
			names = names[1:]
		}
		for _, name := range names {
			data, err := cache.Read(ctx, CacheKey(name))
			var p Cached
			if err != nil || json.Unmarshal(data, &p) != nil {
				continue
			}
			if s := (tune.Sample{URL: u, ContentType: p.ContentType, Body: p.Body}); s.Unpack() {
				out = append(out, s)
				break
			}
		}
	}
	return out
}
