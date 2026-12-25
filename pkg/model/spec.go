// Package model holds the types every microservice shares.
package model

import (
	"bytes"
	"encoding/json"
	"net/url"
	"path"
	"path/filepath"
	"slices"
	"strings"
	"time"

	"github.com/hashicorp/hcl/v2/hclsimple"
	"github.com/robfig/cron/v3"

	"github.com/rangertaha/scratchy/pkg/weburl"
)

// Spec says where to crawl, which pages to read and what to extract from
// them. Clients submit it as HCL: one job block, its label the job's name.
type Spec struct {
	Name        string `json:"name" hcl:"name,label"`
	Title       string `json:"title,omitempty" hcl:"title,optional"`
	Description string `json:"description,omitempty" hcl:"description,optional"`
	// Lang is the language of the site.
	Lang string `json:"lang,omitempty" hcl:"lang,optional"`
	// Enabled false keeps a saved job from running on its schedule.
	Enabled *bool `json:"enabled,omitempty" hcl:"enabled,optional"`
	// Priority orders the saved jobs that are due, the highest first.
	Priority int `json:"priority,omitempty" hcl:"priority,optional"`
	// Schedule is a cron expression in UTC, or like "@every 6h".
	Schedule string   `json:"schedule,omitempty" hcl:"schedule,optional"`
	Topics   []string `json:"topics,omitempty" hcl:"topics,optional"`
	Place    *Place   `json:"place,omitempty" hcl:"place,block"`
	// Domains are the hosts the crawl stays on, each with its subdomains.
	Domains []string `json:"domains" hcl:"domains,optional"`
	// DomainLists names imported lists whose domains are crawled too, each
	// from its home page.
	DomainLists []string    `json:"domain_lists,omitempty" hcl:"domain_lists,optional"`
	StartURLs   []string    `json:"start_urls,omitempty" hcl:"start_urls,optional"`
	Rules       []Rule      `json:"rules" hcl:"rule,block"`
	Extractors  []Extractor `json:"extractors,omitempty" hcl:"extractor,block"`
	Settings    *Settings   `json:"settings" hcl:"settings,block"`
}

// Place is where the publisher of a site is.
type Place struct {
	// Country is an ISO 3166-1 alpha-2 code.
	Country string `json:"country" hcl:"country"`
	City    string `json:"city,omitempty" hcl:"city,optional"`
	// Wikidata is the city's id there.
	Wikidata string `json:"wikidata,omitempty" hcl:"wikidata,optional"`
}

// On reports whether the job is enabled, as it is unless it says otherwise.
func (s *Spec) On() bool { return s.Enabled == nil || *s.Enabled }

// Next is when the schedule fires after t; zero without a schedule.
func (s *Spec) Next(t time.Time) time.Time {
	if s.Schedule == "" {
		return time.Time{}
	}
	c, err := cron.ParseStandard(s.Schedule)
	if err != nil {
		return time.Time{}
	}
	return c.Next(t.UTC())
}

// Rule applies to the pages on Hosts (empty: every domain of the job) whose
// path and query match one of Allow (empty: all) and none of Deny, and whose
// content type is one of ContentTypes (empty: any).
type Rule struct {
	ID           string   `json:"id,omitempty" hcl:"id,optional"`
	Hosts        []string `json:"hosts,omitempty" hcl:"hosts,optional"`
	Allow        []string `json:"allow,omitempty" hcl:"allow,optional"`
	Deny         []string `json:"deny,omitempty" hcl:"deny,optional"`
	ContentTypes []string `json:"content_types,omitempty" hcl:"content_types,optional"`
	// Follow queues the links on the page that some rule applies to.
	Follow    *bool  `json:"follow,omitempty" hcl:"follow,optional"`
	Extractor string `json:"extractor,omitempty" hcl:"extractor,optional"`
	// Origin is who wrote the rule: "manual", or "learned" once the analyzer
	// has changed it. Reason is what it changed last.
	Origin string `json:"origin,omitempty" hcl:"origin,optional"`
	Reason string `json:"reason,omitempty" hcl:"reason,optional"`
	// Status is "active", or "proposed" or "rejected" for a rule that is kept
	// but not used.
	Status string `json:"status,omitempty" hcl:"status,optional"`
}

// Extractor finds the records on a page.
type Extractor struct {
	Name string `json:"name" hcl:"name,label"`
	// Extends names a built-in extractor. Its props are taken over, each with
	// this extractor's selectors tried before its own.
	Extends string `json:"extends,omitempty" hcl:"extends,optional"`
	// Root is where the records are; without one the page is one record.
	Root *Root `json:"root,omitempty" hcl:"root,block"`
	// Unique names the props that tell two records apart. Records that agree
	// on them are stored once.
	Unique []string `json:"unique,omitempty" hcl:"unique,optional"`
	Props  []Prop   `json:"props" hcl:"prop,block"`
}

// Root finds the records. Many makes every match a record, not only the first.
type Root struct {
	Many      bool       `json:"many,omitempty" hcl:"many,optional"`
	Selectors []Selector `json:"selectors" hcl:"selector,block"`
}

// Prop is one named, typed value of a record.
type Prop struct {
	Name string `json:"name" hcl:"name,label"`
	Type string `json:"type,omitempty" hcl:"type,optional"`
	// Page reads the prop from the whole page rather than the record's root.
	Page      bool       `json:"page,omitempty" hcl:"page,optional"`
	Required  bool       `json:"required,omitempty" hcl:"required,optional"`
	Selectors []Selector `json:"selectors" hcl:"selector,block"`
}

// Selector is one stage of finding a value. Of a prop's selectors, the one
// with the highest priority that yields a value of the prop's type wins.
type Selector struct {
	Kind       string      `json:"kind" hcl:"kind"`
	Value      string      `json:"value" hcl:"value"`
	Priority   int         `json:"priority,omitempty" hcl:"priority,optional"`
	Then       []Selector  `json:"then,omitempty" hcl:"then,block"`
	Transforms []Transform `json:"transforms,omitempty" hcl:"transform,block"`
}

// Transform changes the text a selector found.
type Transform struct {
	Name      string `json:"name" hcl:"name,label"`
	Pattern   string `json:"pattern,omitempty" hcl:"pattern,optional"`
	With      string `json:"with,omitempty" hcl:"with,optional"`
	On        string `json:"on,omitempty" hcl:"on,optional"`
	Format    string `json:"format,omitempty" hcl:"format,optional"`
	Timezone  string `json:"timezone,omitempty" hcl:"timezone,optional"`
	Decimal   string `json:"decimal,omitempty" hcl:"decimal,optional"`
	Thousands string `json:"thousands,omitempty" hcl:"thousands,optional"`
}

// Settings bound a crawl and say how polite it is. A limit of 0 is none.
type Settings struct {
	PageLimit   *int `json:"page_limit" hcl:"page_limit,optional"`
	DepthLimit  *int `json:"depth_limit" hcl:"depth_limit,optional"`
	Concurrency int  `json:"concurrency" hcl:"concurrency,optional"`
	PerHost     int  `json:"per_host" hcl:"per_host,optional"`
	// ConcurrentDomains is how many of the job's domains are crawled at once;
	// 0 is all.
	ConcurrentDomains int    `json:"concurrent_domains,omitempty" hcl:"concurrent_domains,optional"`
	Delay             string `json:"delay,omitempty" hcl:"delay,optional"`
	Retries           *int   `json:"retries" hcl:"retries,optional"`
	ObeyRobots        *bool  `json:"obey_robots" hcl:"obey_robots,optional"`
	CacheTTL          string `json:"cache_ttl,omitempty" hcl:"cache_ttl,optional"`
	// Learn lets the analyzer improve the rules after a run; the server's
	// settings decide when it is not set.
	Learn      *bool `json:"learn,omitempty" hcl:"learn,optional"`
	ExportFile bool  `json:"export_file,omitempty" hcl:"export_file,optional"`
}

// DelayTime is Delay parsed; Normalize has checked it.
func (s *Settings) DelayTime() time.Duration { d, _ := time.ParseDuration(s.Delay); return d }

// CacheTime is CacheTTL parsed; Normalize has checked it.
func (s *Settings) CacheTime() time.Duration { d, _ := time.ParseDuration(s.CacheTTL); return d }

// ParseSpec reads a job spec written in HCL. name is used in error messages,
// which give the line of the mistake.
func ParseSpec(name string, src []byte) (Spec, error) {
	s, err := DecodeSpec(name, src)
	if err != nil {
		return s, err
	}
	return s, s.Normalize()
}

// DecodeSpec reads a job spec as it is written, without the defaults: in HCL,
// or in JSON as the database keeps it.
func DecodeSpec(name string, src []byte) (Spec, error) {
	if name == "" {
		name = "job"
	}
	if text := bytes.TrimSpace(src); len(text) > 0 && text[0] == '{' {
		var s Spec
		d := json.NewDecoder(bytes.NewReader(text))
		d.DisallowUnknownFields()
		if err := d.Decode(&s); err != nil {
			return s, Invalid("%s: %s", name, err)
		}
		if d.More() {
			return s, Invalid("%s: there is more after the job", name)
		}
		return s, nil
	}
	var f struct {
		Job Spec `hcl:"job,block"`
	}
	if filepath.Ext(name) != ".hcl" {
		name += ".hcl"
	}
	if err := hclsimple.Decode(name, src, nil, &f); err != nil {
		return f.Job, Invalid("%s", err)
	}
	return f.Job, nil
}

// Origins of a rule, besides Manual, and its statuses.
const (
	Learned  = "learned"
	Active   = "active"
	Proposed = "proposed"
	Rejected = "rejected"
)

// Active reports whether the rule is used.
func (r *Rule) Active() bool { return r.Status == "" || r.Status == Active }

// EverythingExtractor names the built-in extractor that takes all there is on
// a page. A job may define its own by that name instead.
const EverythingExtractor = "page"

// DefaultCacheTTL is how long a page is served from the cache, by this run and
// the next ones, when the job does not say.
const DefaultCacheTTL = "1h"

// MaxDomains is the most domains one job may crawl, or a list hold.
const MaxDomains = 50000

// AddDomains adds an imported list's domains and their home pages.
func (s *Spec) AddDomains(names []string) {
	have := weburl.NewDomains(s.Domains)
	for _, n := range names {
		if _, ok := have[n]; ok {
			continue
		}
		s.Domains = append(s.Domains, n)
		s.StartURLs = append(s.StartURLs, "https://"+n+"/")
	}
}

// CheckSize refuses a job that is too large, or whose page limit would leave
// some of its start URLs out.
func (s *Spec) CheckSize() error {
	if len(s.Domains) > MaxDomains || len(s.StartURLs) > MaxDomains {
		return Invalid("a job may have at most %d domains and start URLs", MaxDomains)
	}
	if n := *s.Settings.PageLimit; n > 0 && n < len(s.StartURLs) {
		return Invalid("settings: page_limit is %d, less than the %d start URLs", n, len(s.StartURLs))
	}
	return nil
}

// Normalize fills in the defaults and reports the first mistake. Selectors
// and patterns are checked by extract.Compile.
func (s *Spec) Normalize() error {
	if s.Name == "" {
		return Invalid("the job needs a name")
	}
	if s.Schedule != "" {
		if _, err := cron.ParseStandard(s.Schedule); err != nil {
			return Invalid("schedule: %q is not a cron expression or like @every 6h: %s", s.Schedule, err)
		}
	}
	if p := s.Place; p != nil && (len(p.Country) != 2 || strings.Trim(p.Country, "ABCDEFGHIJKLMNOPQRSTUVWXYZ") != "") {
		return Invalid("place: country %q should be two capital letters", p.Country)
	}
	if len(s.StartURLs) == 0 && len(s.DomainLists) == 0 {
		return Invalid("start_urls needs at least one URL, or domain_lists a list")
	}
	domains := weburl.NewDomains(s.Domains)
	for _, raw := range s.StartURLs {
		u, err := url.Parse(raw)
		if err != nil || (u.Scheme != "http" && u.Scheme != "https") || u.Hostname() == "" {
			return Invalid("start_urls: %q is not an http or https URL", raw)
		}
		if h := weburl.ASCII(u.Hostname()); !domains.Has(h) {
			h = strings.TrimPrefix(h, "www.")
			s.Domains = append(s.Domains, h)
			domains.Add(h)
		}
	}
	if err := cleanHosts("domains", s.Domains); err != nil {
		return err
	}
	if s.Settings == nil {
		s.Settings = &Settings{}
	}
	if err := s.Settings.normalize(); err != nil {
		return err
	}
	if err := s.addBuiltins(); err != nil {
		return err
	}
	names := map[string]bool{}
	for i := range s.Extractors {
		e := &s.Extractors[i]
		if err := e.normalize(); err != nil {
			return err
		}
		if names[e.Name] {
			return Invalid("extractor %q is defined twice", e.Name)
		}
		names[e.Name] = true
	}
	names[EverythingExtractor] = true
	if len(s.Rules) == 0 {
		// Without rules, crawl every page and extract everything: with the
		// job's own extractors, or with the built-in one.
		for _, e := range s.Extractors {
			s.Rules = append(s.Rules, Rule{Extractor: e.Name})
		}
		if len(s.Extractors) == 0 {
			s.Rules = []Rule{{Extractor: EverythingExtractor}}
		}
	}
	domains = weburl.NewDomains(s.Domains) // they are cleaned now
	used := map[string]bool{}
	for i := range s.Rules {
		r := &s.Rules[i]
		if r.Origin != "" && r.Origin != Manual && r.Origin != Learned {
			return Invalid("rule[%d]: origin %q should be manual or learned", i, r.Origin)
		}
		for _, p := range slices.Concat(r.Allow, r.Deny) {
			if m := sharedName.FindStringSubmatch(p); m != nil {
				return noPatterns(m[1])
			}
		}
		if !r.Active() && r.Status != Proposed && r.Status != Rejected {
			return Invalid("rule[%d]: status %q should be active, proposed or rejected", i, r.Status)
		}
		where := "rule " + r.ID
		if r.ID == "" {
			where = Errorf("", "rule[%d]", i).Message
		}
		if r.Follow == nil {
			r.Follow = new(true)
		}
		if !*r.Follow && r.Extractor == "" {
			return Invalid("%s neither follows links nor names an extractor", where)
		}
		if r.Extractor != "" && !names[r.Extractor] {
			return Invalid("%s names extractor %q, which is not defined", where, r.Extractor)
		}
		used[r.Extractor] = true
		if err := cleanHosts(where+" hosts", r.Hosts); err != nil {
			return err
		}
		for _, h := range r.Hosts {
			// Which domains a list holds is only known when the job starts.
			if len(s.DomainLists) == 0 && !domains.Has(h) {
				return Invalid("%s: host %q is outside the job's domains", where, h)
			}
		}
		for _, p := range r.ContentTypes {
			if _, err := path.Match(p, ""); err != nil || (p != "html" && p != "xml" && !strings.Contains(p, "/")) {
				return Invalid("%s: content type %q should be html, xml or like application/rss+xml or application/*", where, p)
			}
		}
	}
	for _, e := range s.Extractors {
		if !used[e.Name] {
			return Invalid("extractor %q is not named by any rule", e.Name)
		}
	}
	return nil
}

func cleanHosts(where string, hosts []string) error {
	for i, h := range hosts {
		// A domain covers its subdomains, so *.example.com says nothing more.
		h = weburl.ASCII(strings.TrimPrefix(strings.Trim(h, ". "), "*."))
		if h == "" || strings.ContainsAny(h, "/*") {
			return Invalid("%s: %q is not a host name", where, hosts[i])
		}
		hosts[i] = h
	}
	return nil
}

func (s *Settings) normalize() error {
	for _, f := range []struct {
		name string
		v    **int
		def  int
	}{{"page_limit", &s.PageLimit, 0}, {"depth_limit", &s.DepthLimit, 0}, {"retries", &s.Retries, 2}} {
		if *f.v == nil {
			*f.v = new(f.def)
		}
		if **f.v < 0 {
			return Invalid("settings: %s must not be negative", f.name)
		}
	}
	for _, f := range []struct {
		name string
		v    *int
		def  int
	}{{"concurrency", &s.Concurrency, 8}, {"per_host", &s.PerHost, 2}, {"concurrent_domains", &s.ConcurrentDomains, 0}} {
		if *f.v == 0 {
			*f.v = f.def
		}
		if *f.v < 0 {
			return Invalid("settings: %s must not be negative", f.name)
		}
	}
	if s.ObeyRobots == nil {
		s.ObeyRobots = new(true)
	}
	if s.CacheTTL == "" {
		s.CacheTTL = DefaultCacheTTL
	}
	for _, f := range [][2]string{{"delay", s.Delay}, {"cache_ttl", s.CacheTTL}} {
		if f[1] == "" {
			continue
		}
		if d, err := time.ParseDuration(f[1]); err != nil || d < 0 {
			return Invalid("settings: %s: %q is not a duration such as \"500ms\"", f[0], f[1])
		}
	}
	return nil
}

func (e *Extractor) normalize() error {
	if len(e.Props) == 0 {
		return Invalid("extractor %q needs at least one prop", e.Name)
	}
	if e.Root != nil && len(e.Root.Selectors) == 0 {
		return Invalid("extractor %q: root needs a selector", e.Name)
	}
	names := map[string]bool{}
	for i := range e.Props {
		p := &e.Props[i]
		if p.Name == "" || names[p.Name] {
			return Invalid("extractor %q: prop name %q is empty or used twice", e.Name, p.Name)
		}
		names[p.Name] = true
		if len(p.Selectors) == 0 {
			return Invalid("extractor %q prop %q needs a selector", e.Name, p.Name)
		}
		if p.Type == "" {
			p.Type = "string"
		}
	}
	for _, u := range e.Unique {
		if !names[u] {
			return Invalid("extractor %q: unique names %q, which is not a prop", e.Name, u)
		}
	}
	return nil
}

// IsHTML reports whether a content type is a web page.
func IsHTML(ct string) bool { return ct == "text/html" || ct == "application/xhtml+xml" }

// IsXML reports whether a content type is XML data: a feed, a sitemap or the
// like, but not XHTML or a picture.
func IsXML(ct string) bool {
	return ct == "text/xml" || ct == "application/xml" ||
		(strings.HasSuffix(ct, "+xml") && !IsHTML(ct) && !strings.HasPrefix(ct, "image/"))
}

// Reads reports whether the rule applies to pages of a content type.
func (r *Rule) Reads(ct string) bool {
	for _, p := range r.ContentTypes {
		if ok, _ := path.Match(p, ct); ok || (p == "html" && IsHTML(ct)) || (p == "xml" && IsXML(ct)) {
			return true
		}
	}
	return len(r.ContentTypes) == 0
}
