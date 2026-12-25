package spider

import (
	"time"

	downloaderclient "github.com/rangertaha/scratchy/internal/services/downloader/client"
)

// Page is a downloaded page. Body is compressed with gzip.
type Page struct {
	downloaderclient.Fetch
	ContentType string        `json:"content_type"`
	FetchedAt   time.Time     `json:"fetched_at"`
	CrawlDelay  time.Duration `json:"crawl_delay,omitempty"`
	Pace        time.Duration `json:"pace,omitempty"`
	// Cached is set when no request was made for the page.
	Cached bool   `json:"cached,omitempty"`
	Body   []byte `json:"body"`
}
