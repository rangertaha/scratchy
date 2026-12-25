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
	// By is "analyzer" for what it changed.
	By string `json:"by,omitempty"`
}
