package client

import "context"

// Event kinds.
const (
	Fetched     = "fetched"
	PageLost    = "failed"
	PageSkipped = "skipped"
	Accepted    = "accepted"
	Rejected    = "rejected"
	// Rendered is a page that was opened in a browser, after it was fetched.
	Rendered = "rendered"
	// Read is a page as a spider found it.
	Read = "read"
)

// Event is one thing that happened in a job.
type Event struct {
	Kind string `json:"kind"`
	Host string `json:"host,omitempty"`
	// Depth is how many links the page is from a start URL.
	Depth  int      `json:"depth,omitempty"`
	Status int      `json:"status,omitempty"`
	Bytes  int      `json:"bytes,omitempty"`
	Millis int64    `json:"millis,omitempty"`
	Cached bool     `json:"cached,omitempty"`
	Error  string   `json:"error,omitempty"`
	Item   string   `json:"item,omitempty"`
	Props  []string `json:"props,omitempty"`
	// FP is the page's fingerprint. URL comes with Read.
	FP  string `json:"fp,omitempty"`
	URL string `json:"url,omitempty"`
}

// Record records an event. The id makes a repeat of the same event count once.
func (c *Client) Record(ctx context.Context, job, id string, e Event) error {
	return c.b.Emit(ctx, job, e.Kind+"."+id, e)
}
