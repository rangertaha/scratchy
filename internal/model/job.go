package model

import (
	"crypto/rand"
	"encoding/binary"
	"errors"
	"fmt"
	"slices"
	"strconv"
	"strings"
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
	// Corrections are its latest changes, newest first.
	Corrections []Correction `json:"corrections,omitempty"`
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
	// Moved is how many of those done only redirect to another page.
	Moved int `json:"moved,omitempty"`
	// Rules are those with a chance, and what became of it.
	Rules []RuleStats `json:"rules,omitempty"`
}

// RuleStats are what the pages of a rule gave.
type RuleStats struct {
	Rule   int     `json:"rule"`
	ID     string  `json:"id,omitempty"`
	Pages  int     `json:"pages"`
	Gave   int     `json:"gave"`
	Chance float64 `json:"chance"`
}

// Report is what a run's events add up to.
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
	// Sites are the numbers of each site.
	Sites map[string]SiteCounts `json:"sites,omitempty"`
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
	JobName   string         `json:"job_name,omitempty"` // of the saved job, once stored
	Item      string         `json:"item"`
	URL       string         `json:"url"`
	FetchedAt time.Time      `json:"fetched_at"`
	Data      map[string]any `json:"data"`
	// Type is the kind of item, and Problems what that says is wrong with it.
	Type     string `json:"type,omitempty"`
	Problems string `json:"problems,omitempty"`
}

// NewID returns an id that sorts by creation time.
func NewID() string {
	b := make([]byte, 4)
	_, _ = rand.Read(b)
	return ID(uint64(time.Now().UnixMilli())<<20 | uint64(binary.BigEndian.Uint32(b)>>12))
}

// ID writes the number of a run as its id.
func ID(n uint64) string { return fmt.Sprintf("%016x", n) }

// ParseID reads the number of a run from its id, also from one of those that had 19
// digits.
func ParseID(id string) (n uint64, ok bool) {
	long := len(id) == 19
	if long {
		id = id[:16]
	}
	if len(id) != 16 || strings.ToLower(id) != id {
		return 0, false
	}
	n, err := strconv.ParseUint(id, 16, 63)
	return n, err == nil && n > 0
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
	// Corrections are its latest changes, newest first.
	Corrections []Correction `json:"corrections"`
}

// Found is an item with the page it is from.
type Found struct {
	URL       string         `json:"url"`
	Extractor string         `json:"extractor"`
	Values    map[string]any `json:"values"`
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
	Name string   `json:"name"`
	Jobs []string `json:"jobs,omitempty"`
	// Topics are those that its jobs name.
	Topics   []SiteTopic  `json:"topics,omitempty"`
	Patterns []URLPattern `json:"patterns,omitempty"`
	Similar  []Near       `json:"similar,omitempty"`
	// Metrics are the numbers of the latest run.
	Metrics *SiteMetrics `json:"metrics,omitempty"`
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

// Review says what a page should have given. Its job is changed so that it finds these
// values; items stay as they are.
type Review struct {
	Job string `json:"job"` // a saved job, by name
	URL string `json:"url"`
	// Item is the extractor, which can be left out if the job has one of its own.
	Item string `json:"item,omitempty"`
	// Values are the right ones for props that are wrong, as they stand on the page.
	Values map[string]any `json:"values"`
	By     string         `json:"by,omitempty"`
}

// Fixed says how a job was changed for a review. Without changes it found the values
// already.
type Fixed struct {
	Job      string   `json:"job"`
	Revision int64    `json:"revision"`
	Changes  []string `json:"changes"`
}

// Correction is a change of a job. Prop is a prop of the extractor, or with a dot before it
// something else there, such as .root. Without an extractor it is a field of the job, such
// as rules. Was or Now is empty when it was added or taken away.
type Correction struct {
	Extractor string    `json:"extractor,omitempty"`
	Prop      string    `json:"prop"`
	Was       any       `json:"was,omitempty"`
	Now       any       `json:"now,omitempty"`
	By        string    `json:"by,omitempty"`
	At        time.Time `json:"at"`
}

// Reviewed is an item with what a reviewer needs to know.
type Reviewed struct {
	Record
	// Types are those of the props the item can have.
	Types       map[string]string `json:"types,omitempty"`
	Corrections []Correction      `json:"corrections,omitempty"` // of its extractor
}

// Claim is a saved job that is to be run now, as the run with id Run.
type Claim struct {
	Run  string `json:"run"`
	Spec Spec   `json:"spec"`
}

// What has vectors.
const (
	OfPatterns = "patterns"
	OfDomains  = "domains"
	OfTopics   = "topics"
	OfTypes    = "types"
)

// Unembedded is something in the database that waits for a vector of its text.
type Unembedded struct {
	// Seq is its number, and Name what a site is called.
	Seq  uint64 `json:"seq"`
	Name string `json:"name,omitempty"`
	// Version changes when something comes up.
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

// ByAgent is who made a change that no person did.
const ByAgent = "agent"
