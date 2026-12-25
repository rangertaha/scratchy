package store

import (
	"time"

	"github.com/rangertaha/scratchy/internal/model"
)

// tables are all there are. docs/implementation.md says what each is for.
var tables = []any{
	// Jobs.
	&jobRow{}, &jobTopicRow{}, &revisionRow{},
	// What jobs share, and who uses it.
	&patternRow{}, &selectorRow{}, &extractorRow{}, &jobSelectorRow{}, &jobExtractorRow{}, &jobPatternRow{},
	// Runs and items.
	&runRow{}, &itemRow{}, &itemTypeRow{}, &correctionRow{}, &verdictRow{},
	// Sites.
	&domainRow{}, &jobDomainRow{}, &urlPatternRow{}, &domainMetricRow{}, &topicRow{}, &domainTopicRow{},
	// Files.
	&fileRow{}, &fileURLRow{}, &itemFileRow{},
	// What the analyzer learned.
	&lessonRow{}, &selectorFitRow{}, &modelRow{},
	// Metadata standards.
	&standardRow{}, &standardTypeRow{}, &standardParentRow{}, &standardPropRow{}, &standardTypePropRow{},
	// The database itself.
	&settingRow{},
}

// jobRow is a job: what it crawls (Spec, and the columns copied from it), and
// where its schedule and its runs are.
type jobRow struct {
	ID       string `gorm:"primaryKey;size:32"`
	Name     string `gorm:"uniqueIndex;not null"`
	Revision int64
	Created  int64
	Updated  int64
	By       *string
	Spec     string
	Enabled  bool `gorm:"index"`
	Priority int64
	Country  *string `gorm:"index"`
	City     *string `gorm:"index"`
	// Stext is what a search looks in: name, title and domains.
	Stext  string
	Status string `gorm:"index"`
	Queued *int64
	// Scheduled says the current run was started by the schedule.
	Scheduled bool
	Claim     *string
	// Backoff is when the schedule may start the job again after a failure.
	Backoff *int64 `gorm:"index"`
	// Streak counts the failed runs in a row.
	Streak         int64
	Error          *string
	DisabledReason *string `gorm:"index"`
	Disabled       *int64
	Last           *int64
	// Run is the current run's id.
	Run            *string
	Next           *int64 `gorm:"index"`
	ScheduleLast   *int64
	ScheduleOk     int64
	ScheduleFailed int64
	RunsOk         int64
	RunsFailed     int64
	LearnError     *string
	LearnedAt      *int64
}

func (jobRow) TableName() string { return "job" }

type jobTopicRow struct {
	Job   string `gorm:"primaryKey;size:32"`
	Topic string `gorm:"primaryKey;index"`
}

func (jobTopicRow) TableName() string { return "job_topic" }

// revisionRow is a job's spec as it was once written.
type revisionRow struct {
	Kind     string `gorm:"primaryKey;size:16"`
	Subject  string `gorm:"primaryKey;size:32"`
	Revision int64  `gorm:"primaryKey;autoIncrement:false"`
	Body     string
	Created  int64
	By       *string
}

func (revisionRow) TableName() string { return "revision" }

// sharedRow is a pattern set, a set of selectors or an extractor that jobs share.
type sharedRow struct {
	Name     string `gorm:"primaryKey"`
	Revision int64
	Created  int64
	Updated  int64
	By       *string
	Body     string
}

type (
	patternRow struct {
		Row sharedRow `gorm:"embedded"`
	}
	selectorRow struct {
		Row sharedRow `gorm:"embedded"`
	}
	extractorRow struct {
		Row sharedRow `gorm:"embedded"`
	}

	// These say which jobs use which.
	jobPatternRow struct {
		Job     string `gorm:"primaryKey;size:32"`
		Pattern string `gorm:"primaryKey;index"`
	}
	jobSelectorRow struct {
		Job      string `gorm:"primaryKey;size:32"`
		Selector string `gorm:"primaryKey;index"`
	}
	jobExtractorRow struct {
		Job       string `gorm:"primaryKey;size:32"`
		Extractor string `gorm:"primaryKey;index"`
	}
)

func (patternRow) TableName() string { return "pattern" }

func (selectorRow) TableName() string { return "selector" }

func (extractorRow) TableName() string { return "extractor" }

func (jobPatternRow) TableName() string { return "job_pattern" }

func (jobSelectorRow) TableName() string { return "job_selector" }

func (jobExtractorRow) TableName() string { return "job_extractor" }

// runRow is one crawl of a job. Data, Progress and Report are copies of what
// NATS holds; the other columns are taken from them, to query by.
type runRow struct {
	ID          string `gorm:"primaryKey;size:32"`
	Job         string `gorm:"index;size:32"`
	Revision    int64
	Status      string `gorm:"index"`
	Trigger     string
	Started     int64 `gorm:"index"`
	Finished    *int64
	Pages       int64
	Items       int64
	PageLimit   int64
	Error       *string
	Data        string
	DataRev     uint64
	Progress    string
	ProgressRev uint64
	Report      string
	ReportRev   uint64
}

func (runRow) TableName() string { return "run" }

type itemRow struct {
	Seq       uint64    `gorm:"primaryKey;autoIncrement;index:idx_items_job_seq,priority:2"`
	UID       string    `gorm:"uniqueIndex;size:64;not null"`
	Job       string    `gorm:"index:idx_items_job_seq,priority:1;size:32;not null"`
	Item      string    `gorm:"not null"`
	URL       string    `gorm:"not null"`
	FetchedAt time.Time `gorm:"not null"`
	Data      string    `gorm:"not null"`
	// Domain is the site of the URL.
	Domain string `gorm:"index;not null;default:''"`
	Vector []byte
	// Embedding is the model that made the vector, or found nothing to make one
	// of. It is empty while the item waits.
	Embedding string `gorm:"index;not null;default:''"`
	// Status is what a reviewer said, and Fixes the corrections, in JSON.
	Status     string `gorm:"not null;default:''"`
	ReviewedBy *string
	Reviewed   int64  `gorm:"not null;default:0"`
	Fixes      string `gorm:"not null;default:''"`
	// Type is the kind of item, Problems what it lacks for one, and Typed the
	// version of the types that this goes by.
	Type     string `gorm:"index;not null;default:''"`
	Problems string `gorm:"not null;default:''"`
	Typed    int64  `gorm:"index;not null;default:0"`
}

func (itemRow) TableName() string { return "items" }

// itemTypeRow is a kind of item. Its vector is of what is written about it and
// its latest items.
type itemTypeRow struct {
	Name     string `gorm:"primaryKey"`
	Revision int64
	Created  int64
	Updated  int64
	By       *string
	Body     string
	Vector   []byte
	// Embedding is the model, and Upto the last item the vector knows of.
	Embedding string `gorm:"not null;default:''"`
	Upto      uint64 `gorm:"not null;default:0"`
}

func (itemTypeRow) TableName() string { return "item_type" }

// correctionRow is a value that was extracted wrongly from a page and what it
// should have been, in JSON. The id is of the page, the extractor, the prop and
// the wrong value, so the next run that reads the same gets it right.
type correctionRow struct {
	ID      string `gorm:"primaryKey;size:64"`
	Job     string `gorm:"index;size:32"`
	Item    string
	URL     string
	Prop    string
	Was     string
	Now     string
	By      *string
	Created int64 `gorm:"index"`
}

func (correctionRow) TableName() string { return "correction" }

// verdictRow is what was said of an item, by its page, extractor and values. It
// goes for the same item in later runs too.
type verdictRow struct {
	ID      string `gorm:"primaryKey;size:64"`
	Status  string
	By      *string
	Created int64
}

func (verdictRow) TableName() string { return "verdict" }

// domainRow is a site. Its vector says what it writes about: Seed is what its
// jobs say of it, and Vector is that together with its latest items.
type domainRow struct {
	Name      string `gorm:"primaryKey"`
	Seed      []byte
	Vector    []byte
	Items     int64
	Embedding string `gorm:"not null;default:''"`
	// Stale says the vector is to be made again. Marks counts the reasons, so
	// that one that comes up meanwhile is not lost.
	Stale   bool `gorm:"index"`
	Marks   int64
	Created int64
	Updated int64 `gorm:"index"`
}

func (domainRow) TableName() string { return "domain" }

type jobDomainRow struct {
	Job    string `gorm:"primaryKey;size:32"`
	Domain string `gorm:"primaryKey;index"`
}

func (jobDomainRow) TableName() string { return "job_domain" }

// urlPatternRow is a kind of URL that a site has, and what its pages gave in
// the latest run that read some. The vector is of the words in it.
type urlPatternRow struct {
	Domain    string `gorm:"primaryKey"`
	Pattern   string `gorm:"primaryKey"`
	Example   string
	Pages     int64
	Items     int64
	Updated   int64
	Vector    []byte
	Embedding string `gorm:"not null;default:'';index"`
}

func (urlPatternRow) TableName() string { return "url_pattern" }

// domainMetricRow is what happened on a site in one day, by UTC.
type domainMetricRow struct {
	Domain           string `gorm:"primaryKey"`
	Day              string `gorm:"primaryKey;size:10;index"`
	model.SiteCounts `gorm:"embedded"`
}

func (domainMetricRow) TableName() string { return "domain_metric" }

// topicRow is a topic, under its parent: one of the IPTC Media Topics, or one
// from the files that are read when the program starts.
type topicRow struct {
	Code       string  `gorm:"primaryKey;size:32"`
	Name       string  `gorm:"index;not null"`
	Definition string  `gorm:"not null;default:''"`
	Parent     *string `gorm:"index;size:32"`
	Level      int     `gorm:"not null"`
	Retired    string  `gorm:"not null;default:''"`
	// Labels are its names in other languages, in JSON.
	Labels string `gorm:"not null;default:'{}'"`
}

func (topicRow) TableName() string { return "topic" }

// domainTopicRow says that a site is about a topic, or that it is not. Source is
// who says so: job:<id>, items, agent or person.
type domainTopicRow struct {
	Domain  string  `gorm:"primaryKey"`
	Topic   string  `gorm:"primaryKey;size:32;index"`
	Source  string  `gorm:"primaryKey;size:40;index"`
	Share   float64 `gorm:"not null;default:0"`
	Not     bool    `gorm:"column:denied;not null;default:false"`
	Updated int64
}

func (domainTopicRow) TableName() string { return "domain_topic" }

// fileRow is a downloaded file. What it holds is in the file store.
type fileRow struct {
	ID          string `gorm:"primaryKey;size:64"`
	ContentType string `gorm:"not null;default:''"`
	Size        int64  `gorm:"not null"`
	Created     int64  `gorm:"index;not null"`
	Width       int    `gorm:"not null;default:0"`
	Height      int    `gorm:"not null;default:0"`
	Thumbnail   bool   `gorm:"not null;default:false"`
}

func (fileRow) TableName() string { return "file" }

// fileURLRow is what a URL held when it was last downloaded.
type fileURLRow struct {
	FP      string `gorm:"primaryKey;size:64"`
	URL     string `gorm:"not null"`
	File    string `gorm:"index;size:64;not null"`
	Fetched int64  `gorm:"not null"`
}

func (fileURLRow) TableName() string { return "file_url" }

// itemFileRow links an item to its files, many to many.
type itemFileRow struct {
	Seq   uint64 `gorm:"primaryKey;autoIncrement"`
	Item  string `gorm:"uniqueIndex:idx_item_file,priority:1;size:64;not null"`
	Prop  string `gorm:"uniqueIndex:idx_item_file,priority:2;not null"`
	FP    string `gorm:"uniqueIndex:idx_item_file,priority:3;size:64;not null"`
	URL   string `gorm:"not null"`
	Job   string `gorm:"index;size:32;not null"`
	File  string `gorm:"index;size:64;not null;default:''"`
	Error string `gorm:"not null;default:''"`
}

func (itemFileRow) TableName() string { return "item_file" }

// lessonRow is something the analyzer learned about a job's site.
type lessonRow struct {
	Job   string `gorm:"primaryKey;size:32"`
	Kind  string `gorm:"primaryKey;size:16;index:idx_lesson_what,priority:1"`
	Prop  string `gorm:"primaryKey;index:idx_lesson_what,priority:2"`
	Value string `gorm:"primaryKey"`
}

func (lessonRow) TableName() string { return "lesson" }

// selectorFitRow is how likely a selector fits one kind of page of a site, by
// every run so far.
type selectorFitRow struct {
	Domain   string  `gorm:"primaryKey"`
	Shape    string  `gorm:"primaryKey"`
	Prop     string  `gorm:"primaryKey"`
	Selector string  `gorm:"primaryKey;size:16"`
	Text     string  `gorm:"not null;default:''"`
	Fits     float64 `gorm:"not null"`
	Seen     int64   `gorm:"not null;default:0"`
}

func (selectorFitRow) TableName() string { return "selector_fit" }

// modelRow is a model whose values were changed from the built-in ones.
type modelRow struct {
	Name     string `gorm:"primaryKey"`
	Revision int64
	Updated  int64
	By       *string
	Body     string
}

func (modelRow) TableName() string { return "model" }

// The vocabularies in which pages describe themselves: each standard, its types,
// which types they build on, its props and which types have them.
type standardRow struct {
	Name  string `gorm:"primaryKey;size:32"`
	Title string `gorm:"not null"`
	URL   string `gorm:"not null"`
	How   string `gorm:"not null"`
}

func (standardRow) TableName() string { return "standard" }

type standardTypeRow struct {
	Standard    string `gorm:"primaryKey;size:32"`
	Name        string `gorm:"primaryKey;size:128"`
	Description string `gorm:"not null;default:''"`
}

func (standardTypeRow) TableName() string { return "standard_type" }

type standardParentRow struct {
	Standard string `gorm:"primaryKey;size:32"`
	Type     string `gorm:"primaryKey;size:128"`
	Parent   string `gorm:"primaryKey;size:128;index"`
}

func (standardParentRow) TableName() string { return "standard_type_parent" }

type standardPropRow struct {
	Standard    string `gorm:"primaryKey;size:32"`
	Name        string `gorm:"primaryKey;size:128"`
	Description string `gorm:"not null;default:''"`
	// Kinds are the kinds of value it has, in JSON.
	Kinds string `gorm:"not null;default:'[]'"`
	Many  bool   `gorm:"not null;default:false"`
}

func (standardPropRow) TableName() string { return "standard_prop" }

type standardTypePropRow struct {
	Standard string `gorm:"primaryKey;size:32"`
	Type     string `gorm:"primaryKey;size:128"`
	Prop     string `gorm:"primaryKey;size:128;index"`
}

func (standardTypePropRow) TableName() string { return "standard_type_prop" }

// settingRow is something the database knows about itself.
type settingRow struct {
	Name  string `gorm:"primaryKey"`
	Value string
}

func (settingRow) TableName() string { return "setting" }
