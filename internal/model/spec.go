// Package model holds the types every microservice shares.
package model

import (
	"bytes"
	"encoding/json"
	"errors"
	"math"
	"net/url"
	"path"
	"path/filepath"
	"slices"
	"strconv"
	"strings"
	"time"

	"github.com/hashicorp/hcl/v2/hclsimple"
	"github.com/robfig/cron/v3"

	"github.com/rangertaha/scratchy/internal/weburl"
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
	// Extractors are more of them. Each takes its own records from the page.
	Extractors []string `json:"extractors,omitempty" hcl:"extractors,optional"`
	// Chance is how likely a page of the rule is to hold an item, from 0 to 1. The best
	// are crawled first. It is where a run starts from; what its pages give changes it.
	Chance *float64 `json:"chance,omitempty" hcl:"chance,optional"`
	// Status is "active", or "proposed" or "rejected" for a rule that is kept
	// but not used.
	Status string `json:"status,omitempty" hcl:"status,optional"`
}

// Extractor finds the records on a page.
type Extractor struct {
	Name string `json:"name" hcl:"name,label"`
	// ItemType says what its items are, such as "article". Its props are then
	// those of the type, by name, and have their types from there. Without it the
	// type is told from the props.
	ItemType string `json:"item_type,omitempty" hcl:"item_type,optional"`
	// Extends names a built-in extractor. Its props are taken over, each with
	// this extractor's selectors tried before its own.
	Extends string `json:"extends,omitempty" hcl:"extends,optional"`
	// Root is where the records are; without one the page is one record.
	Root *Root `json:"root,omitempty" hcl:"root,block"`
	// Unique names the props that tell two records apart. Records that agree
	// on them are stored once.
	Unique []string `json:"unique,omitempty" hcl:"unique,optional"`
	// Use names shared sets of selectors that each say which prop they fill.
	Use []string `json:"use,omitempty" hcl:"use,optional"`
	// Selectors are a short way to write props that have nothing but selectors.
	// Reading a spec moves them to the prop that each names.
	Selectors []Step `json:"selectors,omitempty" hcl:"selector,block"`
	Props     []Prop `json:"props" hcl:"prop,block"`
}

// Root finds the records. Many makes every match a record, not only the first.
type Root struct {
	Many bool `json:"many,omitempty" hcl:"many,optional"`
	// Use names shared sets of selectors, which come after its own.
	Use       []string `json:"use,omitempty" hcl:"use,optional"`
	Selectors []Step   `json:"selectors" hcl:"selector,block"`
}

// Prop is one named, typed value of a record.
type Prop struct {
	Name string `json:"name" hcl:"name,label"`
	Type string `json:"type,omitempty" hcl:"type,optional"`
	// Page reads the prop from the whole page rather than the record's root.
	Page     bool `json:"page,omitempty" hcl:"page,optional"`
	Required bool `json:"required,omitempty" hcl:"required,optional"`
	// Use names shared sets of selectors, which come after its own.
	Use       []string `json:"use,omitempty" hcl:"use,optional"`
	Selectors []Step   `json:"selectors,omitempty" hcl:"selector,block"`
	// Merge makes one value of what all selectors give, instead of taking that of
	// the first which gives any: the value with the most weight behind it, or for
	// a list all that they find.
	Merge bool `json:"merge,omitempty" hcl:"merge,optional"`
	// Transforms clean up the prop's text, whichever selector found it.
	Transforms []Transform `json:"transforms,omitempty" hcl:"transform,block"`
	// Records are what the prop holds when each of its values has props too, as
	// the comments of a page. Its type is then object, for the first, or
	// list(object).
	Records *Records `json:"records,omitempty" hcl:"records,block"`
}

// Records are records within a record.
type Records struct {
	// Root is where they are, within the record that holds them.
	Root  *Root  `json:"root,omitempty" hcl:"root,block"`
	Props []Prop `json:"props" hcl:"prop,block"`
	// Recurse is the key under which each holds those of its kind found within
	// it, as the replies to a comment.
	Recurse string `json:"recurse,omitempty" hcl:"recurse,optional"`
}

// MaxNesting is how deep records may lie within records.
const MaxNesting = 16

// Step is one stage of finding a value. Of a prop's selectors, the one
// with the highest priority that yields a value of the prop's type wins.
type Step struct {
	// Prop is the property it fills, for a selector that does not stand in one.
	Prop string `json:"prop,omitempty" hcl:"prop,optional"`
	// Field is the key it fills in a prop of type object. Those without one find
	// the objects that the fields are read from.
	Field string `json:"field,omitempty" hcl:"field,optional"`
	Kind  string `json:"kind" hcl:"kind"`
	Value string `json:"value" hcl:"value"`
	// Chance is how likely the selector is to be right, from 0 to 1, and 0.5 unless set.
	// Of those with one priority the best is tried first. It is also what it counts when
	// values are merged, unless there is a weight.
	Chance *float64 `json:"chance,omitempty" hcl:"chance,optional"`
	// Weight is how much the selector counts when values are merged; 1 unless
	// set. Each also counts less than the one before it.
	Weight     *float64    `json:"weight,omitempty" hcl:"weight,optional"`
	Priority   int         `json:"priority,omitempty" hcl:"priority,optional"`
	Then       []Step      `json:"then,omitempty" hcl:"then,block"`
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
	// Value is what default gives, and Chars the length that truncate leaves.
	Value string `json:"value,omitempty" hcl:"value,optional"`
	Chars int    `json:"chars,omitempty" hcl:"chars,optional"`
}

// Settings bound a crawl and say how polite it is. A limit of 0 is none.
type Settings struct {
	PageLimit  *int `json:"page_limit" hcl:"page_limit,optional"`
	DepthLimit *int `json:"depth_limit" hcl:"depth_limit,optional"`
	// ByteLimit ends downloading for a run after this much, such as "500MB";
	// empty or 0 is no limit.
	ByteLimit string `json:"byte_limit,omitempty" hcl:"byte_limit,optional"`
	// PageSize is how much of a web page is read at most, such as "256KB";
	// empty is as much as the server allows.
	PageSize    string `json:"page_size,omitempty" hcl:"page_size,optional"`
	Concurrency int    `json:"concurrency" hcl:"concurrency,optional"`
	PerHost     int    `json:"per_host" hcl:"per_host,optional"`
	// ConcurrentDomains is how many of the job's domains are crawled at once;
	// 0 is all.
	ConcurrentDomains int    `json:"concurrent_domains,omitempty" hcl:"concurrent_domains,optional"`
	Delay             string `json:"delay,omitempty" hcl:"delay,optional"`
	Retries           *int   `json:"retries" hcl:"retries,optional"`
	ObeyRobots        *bool  `json:"obey_robots" hcl:"obey_robots,optional"`
	CacheTTL          string `json:"cache_ttl,omitempty" hcl:"cache_ttl,optional"`
	// Render says which pages are opened in a browser, to run their scripts:
	// those that are empty without, all, or none.
	Render string `json:"render,omitempty" hcl:"render,optional"`
	// Feeds follows the RSS and Atom feeds that the start pages announce, and
	// their links, without a rule for them.
	Feeds      bool `json:"feeds,omitempty" hcl:"feeds,optional"`
	ExportFile bool `json:"export_file,omitempty" hcl:"export_file,optional"`
}

// Values of Render.
const (
	RenderAuto   = "auto"
	RenderAlways = "always"
	RenderNever  = "never"
)

// Bytes is ByteLimit parsed; Normalize has checked it.
func (s *Settings) Bytes() int64 { n, _ := ParseSize(s.ByteLimit); return n }

// PageBytes is PageSize parsed; Normalize has checked it.
func (s *Settings) PageBytes() int64 { n, _ := ParseSize(s.PageSize); return n }

// ParseSize reads a number of bytes, such as 1048576, 500MB or 1.5 GiB.
func ParseSize(text string) (int64, error) {
	t := strings.ToUpper(strings.TrimSpace(text))
	if t == "" {
		return 0, nil
	}
	i := strings.LastIndexAny(t, "0123456789.") + 1
	n, err := strconv.ParseFloat(t[:i], 64)
	unit := strings.TrimSpace(t[i:])
	factor := 1.0
	if unit != "" && unit != "B" {
		base := 1000.0
		if strings.HasSuffix(unit, "IB") {
			base = 1024
		}
		power := strings.Index("KMGT", unit[:1]) + 1
		if rest := unit[1:]; power == 0 || (rest != "" && rest != "B" && rest != "IB") {
			err = errors.New("unknown unit")
		}
		factor = math.Pow(base, float64(power))
	}
	if n *= factor; err != nil || n < 0 || n >= math.MaxInt64 {
		return 0, Invalid("%q is not a size, such as 500MB", text)
	}
	return int64(math.Ceil(n)), nil
}

// DelayTime is Delay parsed; Normalize has checked it.
func (s *Settings) DelayTime() time.Duration { d, _ := time.ParseDuration(s.Delay); return d }

// CacheTime is CacheTTL parsed; Normalize has checked it.
func (s *Settings) CacheTime() time.Duration { d, _ := time.ParseDuration(s.CacheTTL); return d }

// ParseSpec reads a job spec that uses nothing shared. name is used in error messages,
// which give the line of the mistake.
func ParseSpec(name string, src []byte) (Spec, error) {
	s, err := DecodeSpec(name, src)
	if err != nil {
		return s, err
	}
	// Without a database there are only the types a new one starts with.
	types, err := FirstTypes()
	if err != nil {
		return s, err
	}
	if err := s.Resolve(Library{Types: types}); err != nil {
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
		return s, fold(s.Extractors)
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
	return f.Job, fold(f.Job.Extractors)
}

// Statuses of a rule.
const (
	Active   = "active"
	Proposed = "proposed"
	Rejected = "rejected"
)

// Takes lists the rule's extractors, each once.
func (r *Rule) Takes() []string {
	var out []string
	if r.Extractor != "" {
		out = append(out, r.Extractor)
	}
	for _, e := range r.Extractors {
		if !slices.Contains(out, e) {
			out = append(out, e)
		}
	}
	return out
}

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
		if r.Chance != nil && (*r.Chance < 0 || *r.Chance > 1) {
			return Invalid("%s: chance %v should be from 0 to 1", where, *r.Chance)
		}
		takes := r.Takes()
		if !*r.Follow && len(takes) == 0 {
			return Invalid("%s neither follows links nor names an extractor", where)
		}
		for _, e := range takes {
			if !names[e] {
				return Invalid("%s names extractor %q, which is not defined", where, e)
			}
			used[e] = true
		}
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
	if _, err := ParseSize(s.ByteLimit); err != nil {
		return Invalid("settings: byte_limit: %s", AsError(err).Message)
	}
	if _, err := ParseSize(s.PageSize); err != nil {
		return Invalid("settings: page_size: %s", AsError(err).Message)
	}
	if s.ObeyRobots == nil {
		s.ObeyRobots = new(true)
	}
	if s.Render == "" {
		s.Render = RenderAuto
	}
	if s.Render != RenderAuto && s.Render != RenderAlways && s.Render != RenderNever {
		return Invalid("settings: render is %q, not auto, always or never", s.Render)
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

func normalizeProps(where string, props []Prop, depth int) (map[string]bool, error) {
	names := map[string]bool{}
	for i := range props {
		p := &props[i]
		if p.Name == "" || names[p.Name] {
			return nil, Invalid("%s: prop name %q is empty or used twice", where, p.Name)
		}
		names[p.Name] = true
		at := where + " prop \"" + p.Name + "\""
		if p.Type == "" {
			p.Type = "string"
		}
		r := p.Records
		if r == nil {
			if len(p.Selectors) == 0 {
				return nil, Invalid("%s needs a selector", at)
			}
			if named(p.Selectors) {
				return nil, Invalid("%s: its selectors fill it already, so leave out their prop", at)
			}
			continue
		}
		switch {
		case len(p.Selectors) > 0:
			return nil, Invalid("%s holds records, which their root finds, so it has no selectors", at)
		case r.Root == nil || len(r.Root.Selectors) == 0:
			return nil, Invalid("%s: its records need a root with a selector", at)
		case r.Root.Many:
			return nil, Invalid("%s: its type says whether there are many records, not the root", at)
		case len(r.Props) == 0:
			return nil, Invalid("%s: its records need at least one prop", at)
		case depth >= MaxNesting:
			return nil, Invalid("%s: records lie more than %d deep", at, MaxNesting)
		}
		in, err := normalizeProps(at, r.Props, depth+1)
		if err != nil {
			return nil, err
		}
		if in[r.Recurse] {
			return nil, Invalid("%s: recurse %q is the name of a prop", at, r.Recurse)
		}
	}
	return names, nil
}

func (e *Extractor) normalize() error {
	if err := e.named(); err != nil {
		return err
	}
	if len(e.Props) == 0 {
		return Invalid("extractor %q needs at least one prop", e.Name)
	}
	if e.Root != nil && len(e.Root.Selectors) == 0 && len(e.Root.Use) == 0 {
		return Invalid("extractor %q: root needs a selector", e.Name)
	}
	if sets := e.Uses(); len(sets) > 0 {
		return noSelectors(sets[0])
	}
	names, err := normalizeProps("extractor \""+e.Name+"\"", e.Props, 0)
	if err != nil {
		return err
	}
	for _, u := range e.Unique {
		if !names[u] {
			return Invalid("extractor %q: unique names %q, which is not a prop", e.Name, u)
		}
	}
	return nil
}

// named checks the name. The database keeps an extractor of a job as job/extractor.
func (e *Extractor) named() error {
	if e.Name == "" || strings.Contains(e.Name, "/") {
		return Invalid("extractor %q: the name must not be empty or have a / in it", e.Name)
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

// fold moves the selectors of extractors into the props they name.
func fold(in []Extractor) error {
	for i := range in {
		if err := in[i].fold(in[i].Selectors); err != nil {
			return err
		}
		in[i].Selectors = nil
	}
	return nil
}

func (e *Extractor) fold(in []Step) error {
	for _, s := range in {
		if s.Prop == "" {
			return Invalid("extractor %q: a selector outside of a prop needs prop, the property it fills", e.Name)
		}
		i := slices.IndexFunc(e.Props, func(p Prop) bool { return p.Name == s.Prop })
		if i < 0 {
			i = len(e.Props)
			e.Props = append(e.Props, Prop{Name: s.Prop})
		}
		s.Prop = ""
		e.Props[i].Selectors = append(e.Props[i].Selectors, s)
	}
	return nil
}

func named(in []Step) bool {
	return slices.ContainsFunc(in, func(s Step) bool { return s.Prop != "" || named(s.Then) })
}
