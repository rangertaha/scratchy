package model

import (
	"crypto/rand"
	"encoding/hex"
	"errors"
	"fmt"
	"slices"
	"time"
)

// State is where a job is in its life.
type State string

// Job states.
const (
	Running   State = "running"
	Paused    State = "paused"
	Completed State = "completed"
	Failed    State = "failed"
	Cancelled State = "cancelled"
)

// Terminal reports whether a job in this state is over.
func (s State) Terminal() bool { return s == Completed || s == Failed || s == Cancelled }

// Job is one crawl.
type Job struct {
	ID   string `json:"id"`
	Spec Spec   `json:"spec"`
	// Source is the HCL the client submitted.
	Source string `json:"source,omitempty"`
	State  State  `json:"state"`
	// Trigger is what started the run: Manual or Scheduled.
	Trigger  string     `json:"trigger,omitempty"`
	Reason   string     `json:"reason,omitempty"`
	Created  time.Time  `json:"created"`
	Finished *time.Time `json:"finished,omitempty"`
	// Baseline is what the counts were when the operator last paused the
	// job, so a resumed job is judged on what it does next.
	Baseline Counts `json:"baseline"`
	// Cleanup names the services that still hold state for a finished job.
	Cleanup []string `json:"cleanup,omitempty"`
	// Ranks is where the run tries selectors in another order than written,
	// by how they did in earlier runs.
	Ranks []Ranking `json:"ranks,omitempty"`
	// Revision orders two copies of the same job.
	Revision uint64 `json:"revision,omitempty"`
}

// NeedsOwner reports whether service still has work to do for the job.
func (j Job) NeedsOwner(service string) bool {
	return !j.State.Terminal() || slices.Contains(j.Cleanup, service)
}

// Triggers.
const (
	Manual    = "manual"
	Scheduled = "schedule"
)

// SavedJob is a job kept under its name, to run again.
type SavedJob struct {
	ID       string     `json:"id"`
	Name     string     `json:"name"`
	Title    string     `json:"title,omitempty"`
	Revision int64      `json:"revision"`
	Enabled  bool       `json:"enabled"`
	Priority int        `json:"priority"`
	Country  string     `json:"country,omitempty"`
	City     string     `json:"city,omitempty"`
	Schedule string     `json:"schedule,omitempty"`
	Status   string     `json:"status"`
	Run      string     `json:"run,omitempty"`
	Next     *time.Time `json:"next,omitempty"`
	Last     *time.Time `json:"last,omitempty"`
	RunsOK   int64      `json:"runs_ok"`
	RunsBad  int64      `json:"runs_failed"`
	Streak   int64      `json:"streak,omitempty"`
	Error    string     `json:"error,omitempty"`
	// DisabledReason is set when scratchy disabled the job, not a person.
	DisabledReason string    `json:"disabled_reason,omitempty"`
	Created        time.Time `json:"created"`
	Updated        time.Time `json:"updated"`
}

// SavedSpec is a saved job with its spec.
type SavedSpec struct {
	SavedJob
	Spec Spec `json:"spec"`
	// Source is the spec as a job file, to change and save again.
	Source string `json:"source,omitempty"`
	// Runs are the latest crawls, newest first, to judge the rules by.
	Runs []JobView `json:"runs,omitempty"`
	// Revisions are the latest ones, newest first.
	Revisions []Revision `json:"revisions,omitempty"`
}

// Counts are totals of finished pages.
type Counts struct {
	Done    int `json:"done"`
	Failed  int `json:"failed"`
	Skipped int `json:"skipped"`
}

// Stats is the progress of a job's frontier.
type Stats struct {
	Job string `json:"job"`
	Counts
	Queued   int `json:"queued"`
	InFlight int `json:"in_flight"`
}

// Report is what the analyzer learned from a job's events.
type Report struct {
	Job       string         `json:"job"`
	Seq       uint64         `json:"seq"`
	Fetches   int            `json:"fetches"`
	CacheHits int            `json:"cache_hits"`
	Rendered  int            `json:"rendered,omitempty"`
	Bytes     int64          `json:"bytes"`
	AvgMillis float64        `json:"avg_millis"`
	MaxMillis int64          `json:"max_millis"`
	Statuses  map[string]int `json:"statuses,omitempty"`
	// Depths counts fetches by how many links they are from a start URL.
	Depths     map[string]int         `json:"depths,omitempty"`
	Hosts      map[string]int         `json:"hosts,omitempty"`
	Errors     map[string]int         `json:"errors,omitempty"`
	Skips      map[string]int         `json:"skips,omitempty"`
	Items      map[string]*ItemReport `json:"items,omitempty"`
	TotalMilli int64                  `json:"total_millis"`
	// Shapes are the kinds of URL read, those with the most pages first.
	Shapes []Shape `json:"shapes,omitempty"`
	// Learned is what the analyzer changed in the job after this run.
	Learned []string `json:"learned,omitempty"`
}

// ItemReport is the quality of one kind of item.
type ItemReport struct {
	Accepted int            `json:"accepted"`
	Rejected int            `json:"rejected"`
	Filled   map[string]int `json:"filled,omitempty"`
	Reasons  map[string]int `json:"reasons,omitempty"`
}

// JobView is a job with its progress, as the API serves it.
type JobView struct {
	Job
	Stats  *Stats  `json:"stats,omitempty"`
	Report *Report `json:"report,omitempty"`
}

// Record is one extracted item.
type Record struct {
	Seq       uint64         `json:"seq,omitempty"`
	ID        string         `json:"id"`
	Job       string         `json:"job"`
	Item      string         `json:"item"`
	URL       string         `json:"url"`
	FetchedAt time.Time      `json:"fetched_at"`
	Data      map[string]any `json:"data"`
	// Files are those that were downloaded for it.
	Files []Attached `json:"files,omitempty"`
	// Status is Valid or Bad once someone has reviewed the record.
	Status string `json:"status,omitempty"`
	// Type is the kind of item, and Problems what that says is wrong with it.
	Type     string `json:"type,omitempty"`
	Problems string `json:"problems,omitempty"`
	// ReviewedBy is "agent", or empty for a person.
	ReviewedBy string `json:"reviewed_by,omitempty"`
}

// NewID returns an id that sorts by creation time.
func NewID() string {
	b := make([]byte, 4)
	_, _ = rand.Read(b)
	return fmt.Sprintf("%011x%s", time.Now().UnixMilli(), hex.EncodeToString(b))
}

// Error kinds, kept across the bus and the HTTP API.
const (
	KindInvalid     = "invalid"
	KindNotFound    = "not_found"
	KindConflict    = "conflict"
	KindUnavailable = "unavailable"
	KindInternal    = "internal"
)

// Error is an error with a kind a caller can act on.
type Error struct {
	Kind    string `json:"kind"`
	Message string `json:"message"`
}

func (e *Error) Error() string { return e.Message }

// Errorf makes an Error.
func Errorf(kind, format string, a ...any) *Error {
	return &Error{Kind: kind, Message: fmt.Sprintf(format, a...)}
}

// Invalid is a mistake in the caller's input.
func Invalid(format string, a ...any) error { return Errorf(KindInvalid, format, a...) }

// AsError returns err as an Error; anything else is internal.
func AsError(err error) *Error {
	if err == nil {
		return &Error{}
	}
	var e *Error
	if errors.As(err, &e) {
		return e
	}
	return &Error{Kind: KindInternal, Message: err.Error()}
}

// Revision is one version of a job's spec.
type Revision struct {
	Revision int64     `json:"revision"`
	Created  time.Time `json:"created"`
	// By is "analyzer" or "agent" for what one of those changed.
	By string `json:"by,omitempty"`
}

// Shape is a kind of URL, such as all tag pages, and what they were good for.
type Shape struct {
	// Pattern would match them in a rule's allow or deny. It is empty when they
	// have too little in common.
	Pattern string `json:"pattern,omitempty"`
	Example string `json:"example"`
	Pages   int    `json:"pages"`
	Items   int    `json:"items"`
}

// Evidence is what there is to improve a saved job by.
type Evidence struct {
	Revision int64 `json:"revision"`
	// Shapes are from the latest run that has some.
	Shapes []Shape `json:"shapes"`
	// Items are the latest, with long texts cut short.
	Items []Found `json:"items"`
	// Corrections are what reviewers put right, the latest first.
	Corrections []CorrectedValue `json:"corrections"`
	// Common is what the analyzer learned on several other sites.
	Common []Hint `json:"common"`
	// Selectors are those tried on the job's sites, with how likely each fits
	// the kind of page.
	Selectors []Belief `json:"selectors"`
}

// Found is an item with the page it is from.
type Found struct {
	URL       string         `json:"url"`
	Extractor string         `json:"extractor"`
	Values    map[string]any `json:"values"`
}

// Hint is a deny pattern, or a selector in JSON for a prop.
type Hint struct {
	Kind  string `json:"kind"`
	Prop  string `json:"prop,omitempty"`
	Value string `json:"value"`
}

// Comparison is what a changed spec would do with pages that are known.
type Comparison struct {
	// Pages is how many cached pages were read with both specs.
	Pages int `json:"pages"`
	// Lost are pages that gave an item before and that no rule covers now.
	Lost []string `json:"lost"`
	// Changes are values that are not the same, at most 100.
	Changes []ValueChange `json:"changes"`
	// Filled counts, for extractor.prop, on how many records it was found.
	Filled map[string]Filled `json:"filled"`
}

// ValueChange is a value before and after. It is absent where there was none.
type ValueChange struct {
	URL  string `json:"url"`
	Prop string `json:"prop"`
	Was  any    `json:"was,omitempty"`
	Now  any    `json:"now,omitempty"`
}

// Filled is a count before and after.
type Filled struct {
	Was int `json:"was"`
	Now int `json:"now"`
}

// Hit is an item that a search found. Score is 1 for the very same text and
// near 0 for one that has nothing to do with it.
type Hit struct {
	Score float32 `json:"score"`
	Record
}

// Site is a domain and what is known of it.
type Site struct {
	Name string `json:"name"`
	// Items is how many of the latest items its vector was made of.
	Items int64    `json:"items"`
	Jobs  []string `json:"jobs,omitempty"`
	// Topics are the IPTC topics that the site is about.
	Topics   []SiteTopic  `json:"topics,omitempty"`
	Patterns []URLPattern `json:"patterns,omitempty"`
	Similar  []Near       `json:"similar,omitempty"`
}

// Near is a site that is like another.
type Near struct {
	Name  string  `json:"name"`
	Score float32 `json:"score"`
}

// URLPattern is a kind of URL on a site.
type URLPattern struct {
	Domain string  `json:"domain,omitempty"`
	Score  float32 `json:"score,omitempty"`
	Shape
}

// What a reviewer can say of an item.
const (
	Valid = "valid"
	Bad   = "invalid"
)

// Review is what a reviewer says of an item.
type Review struct {
	Status string `json:"status,omitempty"`
	// Values are the right ones for props that are wrong; null takes one away.
	Values map[string]any `json:"values,omitempty"`
}

// Correction is a value that a reviewer changed.
type Correction struct {
	Prop string    `json:"prop"`
	Was  any       `json:"was"`
	Now  any       `json:"now"`
	By   string    `json:"by,omitempty"`
	At   time.Time `json:"at"`
}

// CorrectedValue is a correction with the page it is of.
type CorrectedValue struct {
	URL       string `json:"url"`
	Extractor string `json:"extractor"`
	Prop      string `json:"prop"`
	Was       any    `json:"was"`
	Now       any    `json:"now"`
}

// Reviewed is an item with what a reviewer needs to know.
type Reviewed struct {
	Record
	// Types are those of the props the item can have.
	Types       map[string]string `json:"types,omitempty"`
	Corrections []Correction      `json:"corrections,omitempty"`
}

// ReviewFilter picks items to review.
type ReviewFilter struct {
	// Job is the name of a saved job.
	Job, Domain, Item string
	// Before goes on from an item, by its number.
	Before uint64
	// Odd puts those first that are least like the rest of their site.
	Odd   bool
	Limit int
	// Type is a kind of item. Problems asks for those that have some.
	Type     string
	Problems bool
}

// Claim is a saved job that is to be run now, as the run with id Run.
type Claim struct {
	Run  string `json:"run"`
	Spec Spec   `json:"spec"`
}

// What has vectors.
const (
	OfItems    = "items"
	OfPatterns = "patterns"
	OfDomains  = "domains"
	OfTypes    = "types"
)

// Unembedded is something in the database that waits for a vector of its text.
type Unembedded struct {
	// Seq is an item's, and Name a site's or a type's.
	Seq  uint64 `json:"seq,omitempty"`
	Name string `json:"name,omitempty"`
	// Pattern is a URL pattern of the site Name.
	Pattern string `json:"pattern,omitempty"`
	// Version changes when the text does.
	Version int64  `json:"version,omitempty"`
	Text    string `json:"text"`
}

// SavedQuery picks saved jobs. An empty field does not matter.
type SavedQuery struct {
	Text, Country, Topic, Status string
	Enabled                      *bool
	// Names, when there are any, are the only jobs meant.
	Names []string
	// After is the name the page starts after.
	After string
	Limit int
}

// Who changes things, besides people.
const (
	ByAnalyzer = "analyzer"
	ByAgent    = "agent"
)
