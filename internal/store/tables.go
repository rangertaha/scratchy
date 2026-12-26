package store

import "github.com/rangertaha/scratchy/internal/model"

// tables are all there are. docs/implementation.md says what each is for.
var tables = []any{
	&Domain{},
	&URLPattern{},
	&Topic{},
	&Job{},
	&Pattern{},
	&Selector{},
	&Extractor{},
	&Domains{},
	&Patterns{},
	&Selectors{},
	&Extractors{},
	&ItemType{},
	&Run{},
	&Correction{},
}

// Domain is a site. Its vector is empty while it waits for a new one, and Updated is
// when it was last said to need that: what comes up meanwhile is not lost.
type Domain struct {
	ID      uint64             `gorm:"primaryKey" json:"id"`
	Name    string             `gorm:"uniqueIndex" json:"name" hcl:"name,label"`
	Vector  Vector             `json:"-"`
	Metrics map[string]float64 `gorm:"serializer:json;type:json" json:"metrics,omitempty"` // {"items": 0.2, "latency": 1.2}
	Created int64              `gorm:"autoCreateTime:nano" json:"created"`
	Updated int64              `gorm:"autoUpdateTime:nano" json:"updated"`

	Jobs     []Job        `gorm:"many2many:domains;constraint:OnDelete:CASCADE" json:"-"`
	Patterns []URLPattern `gorm:"foreignKey:DomainID;constraint:OnDelete:CASCADE" json:"patterns,omitempty"`
}

// URLPattern is a kind of URL that a site has, and what its pages gave in the latest
// run that read some. The vector is of the words in it.
type URLPattern struct {
	ID          uint64             `gorm:"primaryKey" json:"id"`
	DomainID    uint64             `gorm:"uniqueIndex:idx_url_pattern" json:"domain_id"`
	Pattern     string             `gorm:"uniqueIndex:idx_url_pattern" json:"pattern,omitempty"`
	Example     string             `json:"example,omitempty"`
	Metrics     map[string]float64 `gorm:"serializer:json;type:json" json:"metrics,omitempty"` // {"pages": 10, "items": 8}
	Vector      Vector             `json:"-"`
	VectorModel string             `json:"vector_model,omitempty"`
	Updated     int64              `gorm:"autoUpdateTime:nano" json:"updated"`
}

// Topic is a topic, under its parent: one of the IPTC Media Topics, or one from the
// files that are read when the program starts.
type Topic struct {
	ID          uint64            `gorm:"primaryKey" json:"id"`
	ParentID    *uint64           `gorm:"index" json:"parent_id,omitempty"`
	Code        string            `gorm:"uniqueIndex" json:"code" hcl:"code,label"` // medtop:15000000
	Name        string            `json:"name" hcl:"name"`
	Definition  string            `json:"definition,omitempty" hcl:"definition,optional"`
	Level       int               `json:"level,omitempty"`
	Retired     string            `json:"retired,omitempty"`
	Labels      map[string]string `gorm:"serializer:json;type:json" json:"labels,omitempty" hcl:"labels,optional"` // {"de": "Sport", "fr": "Sport"}
	Vector      Vector            `json:"-"`
	VectorModel string            `json:"vector_model,omitempty"`

	Children []Topic `gorm:"foreignKey:ParentID;constraint:-" json:"children,omitempty" hcl:"topic,block"`
}

// Job is a saved job: what to crawl, and when.
type Job struct {
	ID          uint64             `gorm:"primaryKey" json:"id"`
	Name        string             `gorm:"uniqueIndex" json:"name" hcl:"name,label"`
	Title       string             `json:"title,omitempty" hcl:"title,optional"`
	Description string             `json:"description,omitempty" hcl:"description,optional"`
	Lang        string             `json:"lang,omitempty" hcl:"lang,optional"`
	Place       *model.Place       `gorm:"serializer:json;type:json" json:"place,omitempty" hcl:"place,block"`
	Revision    int64              `json:"revision,omitempty"`
	Enabled     bool               `json:"enabled" hcl:"enabled,optional"`
	Priority    int64              `json:"priority,omitempty" hcl:"priority,optional"`
	Schedule    string             `json:"schedule,omitempty" hcl:"schedule,optional"`                              // cron
	Status      string             `gorm:"index" json:"status"`                                                     // idle, queued or running
	Next        int64              `gorm:"index" json:"next,omitempty"`                                             // when it runs again; 0 is never
	Topics      map[string]float64 `gorm:"serializer:json;type:json" json:"topics,omitempty" hcl:"topics,optional"` // {"medtop:15000000": 1}
	Hosts       []string           `gorm:"serializer:json;type:json" json:"hosts,omitempty" hcl:"domains,optional"` // those it stays on, as they are written
	DomainLists []string           `gorm:"serializer:json;type:json" json:"domain_lists,omitempty" hcl:"domain_lists,optional"`
	StartURLs   []string           `gorm:"serializer:json;type:json" json:"start_urls,omitempty" hcl:"start_urls,optional"`
	Rules       []model.Rule       `gorm:"serializer:json;type:json" json:"rules,omitempty" hcl:"rule,block"`
	Settings    *model.Settings    `gorm:"embedded" json:"settings,omitempty" hcl:"settings,block"`
	Created     int64              `gorm:"autoCreateTime:nano" json:"created"`
	Updated     int64              `gorm:"autoUpdateTime:nano" json:"updated"`

	Runs       []Run       `gorm:"foreignKey:JobID;constraint:OnDelete:CASCADE" json:"runs,omitempty"`
	Domains    []Domain    `gorm:"many2many:domains;constraint:OnDelete:CASCADE" json:"domains,omitempty" hcl:"domain,block"`
	Patterns   []Pattern   `gorm:"many2many:patterns;constraint:OnDelete:CASCADE" json:"patterns,omitempty" hcl:"patterns,block"`
	Selectors  []Selector  `gorm:"many2many:selectors;constraint:OnDelete:CASCADE" json:"selectors,omitempty" hcl:"selectors,block"`
	Extractors []Extractor `gorm:"many2many:extractors;constraint:OnDelete:CASCADE" json:"extractors,omitempty" hcl:"extractor,block"`
}

// Pattern is a set of URL patterns that jobs share.
type Pattern struct {
	ID       uint64  `gorm:"primaryKey" json:"id"`
	Name     string  `gorm:"uniqueIndex" json:"name" hcl:"name,label"`
	Revision int64   `json:"revision,omitempty"`
	By       *string `json:"by,omitempty"`
	Created  int64   `gorm:"autoCreateTime:nano" json:"created"`
	Updated  int64   `gorm:"autoUpdateTime:nano" json:"updated"`

	Description string   `json:"description,omitempty" hcl:"description,optional"`
	Match       []string `gorm:"serializer:json;type:json" json:"match,omitempty" hcl:"match"` // regular expressions

	Jobs []Job `gorm:"many2many:patterns;constraint:OnDelete:CASCADE" json:"-"`
}

// Selector is a set of selectors that jobs share.
type Selector struct {
	ID       uint64  `gorm:"primaryKey" json:"id"`
	Name     string  `gorm:"uniqueIndex" json:"name" hcl:"name,label"`
	Revision int64   `json:"revision,omitempty"`
	By       *string `json:"by,omitempty"`
	Created  int64   `gorm:"autoCreateTime:nano" json:"created"`
	Updated  int64   `gorm:"autoUpdateTime:nano" json:"updated"`

	Description string       `json:"description,omitempty" hcl:"description,optional"`
	Steps       []model.Step `gorm:"serializer:json;type:json" json:"selectors,omitempty" hcl:"selector,block"`

	Jobs []Job `gorm:"many2many:selectors;constraint:OnDelete:CASCADE" json:"-"`
}

// Extractor finds the records on a page. One that jobs share has a plain name, and one
// of a job's own is named job/extractor.
type Extractor struct {
	ID       uint64  `gorm:"primaryKey" json:"id"`
	Name     string  `gorm:"uniqueIndex" json:"name" hcl:"name,label"`
	Revision int64   `json:"revision,omitempty"`
	By       *string `json:"by,omitempty"`
	Created  int64   `gorm:"autoCreateTime:nano" json:"created"`
	Updated  int64   `gorm:"autoUpdateTime:nano" json:"updated"`

	ItemType string       `gorm:"index" json:"item_type,omitempty" hcl:"item_type,optional"`                 // such as article
	Extends  string       `json:"extends,omitempty" hcl:"extends,optional"`                                  // a built-in extractor
	Root     *model.Root  `gorm:"serializer:json;type:json" json:"root,omitempty" hcl:"root,block"`          // where the records are; without it, the page is one
	Unique   []string     `gorm:"serializer:json;type:json" json:"unique,omitempty" hcl:"unique,optional"`   // props that tell two records apart
	Use      []string     `gorm:"serializer:json;type:json" json:"use,omitempty" hcl:"use,optional"`         // selectors by name
	Steps    []model.Step `gorm:"serializer:json;type:json" json:"selectors,omitempty" hcl:"selector,block"` // each names its prop
	Props    []model.Prop `gorm:"serializer:json;type:json" json:"props,omitempty" hcl:"prop,block"`

	Jobs []Job `gorm:"many2many:extractors;constraint:OnDelete:CASCADE" json:"-"`
}

// Domains are the sites of jobs. In these four, what has the most weight goes first.
type Domains struct {
	JobID    uint64  `gorm:"primaryKey;autoIncrement:false" json:"job_id"`
	DomainID uint64  `gorm:"primaryKey;autoIncrement:false;index" json:"domain_id"`
	Weight   float64 `json:"weight"`
}

// Patterns are the shared patterns that jobs use.
type Patterns struct {
	JobID     uint64  `gorm:"primaryKey;autoIncrement:false" json:"job_id"`
	PatternID uint64  `gorm:"primaryKey;autoIncrement:false;index" json:"pattern_id"`
	Weight    float64 `json:"weight"`
}

// Selectors are the shared selectors that jobs use.
type Selectors struct {
	JobID      uint64  `gorm:"primaryKey;autoIncrement:false" json:"job_id"`
	SelectorID uint64  `gorm:"primaryKey;autoIncrement:false;index" json:"selector_id"`
	Weight     float64 `json:"weight"`
}

// Extractors are the extractors of jobs, their own and shared ones.
type Extractors struct {
	JobID       uint64  `gorm:"primaryKey;autoIncrement:false" json:"job_id"`
	ExtractorID uint64  `gorm:"primaryKey;autoIncrement:false;index" json:"extractor_id"`
	Weight      float64 `json:"weight"`
}

// Run is one crawl of a job. Its items are in JetStream, see internal/items.
type Run struct {
	ID        uint64             `gorm:"primaryKey;autoIncrement:false" json:"id"`
	JobID     uint64             `gorm:"index" json:"job_id"`
	Status    string             `gorm:"index" json:"status"` // running, paused, completed, failed or cancelled
	Trigger   string             `json:"trigger,omitempty"`   // manual or schedule
	StartTime int64              `json:"start_time,omitempty"`
	EndTime   *int64             `json:"end_time,omitempty"`
	Error     string             `json:"error,omitempty"`
	State     *RunState          `gorm:"serializer:json;type:json" json:"state,omitempty"`   // the copy of what NATS holds
	Metrics   map[string]float64 `gorm:"serializer:json;type:json" json:"metrics,omitempty"` // {"pages": 40, "items": 31}
}

// RunState is the copy of what NATS holds of a run, each part with its revision: an
// older one never replaces a newer one.
type RunState struct {
	Job       *model.Job    `json:"job,omitempty"`
	JobRev    uint64        `json:"job_rev,omitempty"`
	Stats     *model.Stats  `json:"stats,omitempty"`
	StatsRev  uint64        `json:"stats_rev,omitempty"`
	Report    *model.Report `json:"report,omitempty"`
	ReportRev uint64        `json:"report_rev,omitempty"`
}

// ItemType is a kind of item, such as article. Its vector is of what is written about
// it and its latest items, and waits as that of a Domain does.
type ItemType struct {
	ID          uint64           `gorm:"primaryKey" json:"id"`
	Name        string           `gorm:"uniqueIndex" json:"name" hcl:"name,label"`
	Title       string           `json:"title,omitempty" hcl:"title,optional"`
	Description string           `json:"description,omitempty" hcl:"description,optional"`
	Standard    string           `json:"standard,omitempty" hcl:"standard,optional"` // schema:Recipe
	Declared    bool             `json:"declared,omitempty" hcl:"declared,optional"` // only for extractors that name it
	Revision    int64            `json:"revision"`
	Props       []model.TypeProp `gorm:"serializer:json;type:json" json:"props,omitempty" hcl:"prop,block"`
	Vector      Vector           `json:"-"`
	Created     int64            `gorm:"autoCreateTime:nano" json:"created"`
	Updated     int64            `gorm:"autoUpdateTime:nano" json:"updated"`
}

// Correction is a change that puts something right, in any table: Row is the id there.
// What is wrong with an item is put right in the extractor that found it. Those of one save
// have the same time. The values are JSON, empty for none. A type or a shared extractor that
// was deleted has one of its name, which keeps it from being added again at the next start.
type Correction struct {
	ID       uint64  `gorm:"primaryKey" json:"id"`
	Table    string  `gorm:"index:idx_correction_row" json:"table,omitempty"`
	Row      uint64  `gorm:"index:idx_correction_row" json:"row,omitempty"` // the ID in that table
	Field    string  `json:"field,omitempty"`
	Previous string  `json:"previous,omitempty"`
	Current  string  `json:"current,omitempty"`
	Weight   float64 `json:"weight"`
	By       string  `json:"by,omitempty"`
	Created  int64   `gorm:"autoCreateTime:nano" json:"created"`
	Updated  int64   `gorm:"autoUpdateTime:nano" json:"updated"`
}
