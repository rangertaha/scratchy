package model

// SiteCounts is what happened on a site in some time.
type SiteCounts struct {
	// Fetches are the pages that were answered, those from the cache too.
	Fetches   int64 `json:"fetches"`
	CacheHits int64 `json:"cache_hits"`
	Files     int64 `json:"files"`
	// Rendered are pages that were opened in a browser.
	Rendered int64 `json:"rendered"`
	// Bytes is what was downloaded, pages and files.
	Bytes int64 `json:"bytes"`
	// Millis is how long the site took for its answers, all together.
	Millis    int64 `json:"millis"`
	MaxMillis int64 `json:"max_millis"`
	// Answers by HTTP status. Throttled are 429 and 503, which count in their
	// class too.
	OK           int64 `json:"ok"`
	Redirects    int64 `json:"redirects"`
	ClientErrors int64 `json:"client_errors"`
	ServerErrors int64 `json:"server_errors"`
	Throttled    int64 `json:"throttled"`
	// Failed and Skipped are pages that were given up or left out.
	Failed  int64 `json:"failed"`
	Skipped int64 `json:"skipped"`
	// Items were kept, and Rejected lacked something.
	Items    int64 `json:"items"`
	Rejected int64 `json:"rejected"`
}

// Add adds o to c.
func (c *SiteCounts) Add(o SiteCounts) {
	c.Fetches += o.Fetches
	c.CacheHits += o.CacheHits
	c.Files += o.Files
	c.Rendered += o.Rendered
	c.Bytes += o.Bytes
	c.Millis += o.Millis
	c.MaxMillis = max(c.MaxMillis, o.MaxMillis)
	c.OK += o.OK
	c.Redirects += o.Redirects
	c.ClientErrors += o.ClientErrors
	c.ServerErrors += o.ServerErrors
	c.Throttled += o.Throttled
	c.Failed += o.Failed
	c.Skipped += o.Skipped
	c.Items += o.Items
	c.Rejected += o.Rejected
}

// SiteMetrics are the counts of a site with what follows from them.
type SiteMetrics struct {
	Site string `json:"site"`
	// Day is a date in UTC, or empty for a total.
	Day string `json:"day,omitempty"`
	SiteCounts
	AvgMillis float64 `json:"avg_millis"`
	// ErrorRate is the share of pages that failed or were answered with an error.
	ErrorRate float64 `json:"error_rate"`
}

// Measured works out the averages.
func Measured(site, day string, c SiteCounts) SiteMetrics {
	m := SiteMetrics{Site: site, Day: day, SiteCounts: c}
	if asked := c.Fetches - c.CacheHits; asked > 0 {
		m.AvgMillis = float64(c.Millis) / float64(asked)
	}
	if c.Fetches > 0 || c.Failed > 0 {
		m.ErrorRate = min(1, float64(max(c.ClientErrors+c.ServerErrors, c.Failed))/float64(max(c.Fetches, c.Failed)))
	}
	return m
}
