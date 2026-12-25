// Package scratchy is for building a scratchy of your own, with middlewares,
// storage and the like added to it. Register them in an init function, and have
// main call Main:
//
//	func init() { scratchy.OnItem.Register("cheap", cheap) }
//
//	func main() { scratchy.Main() }
//
// The result has all the commands of scratchy, and its settings name what was
// registered. See docs/architecture.md.
package scratchy

import (
	"os"

	"github.com/rangertaha/scratchy/internal/cli"
	"github.com/rangertaha/scratchy/internal/config"
	"github.com/rangertaha/scratchy/internal/embed"
	"github.com/rangertaha/scratchy/internal/extract"
	"github.com/rangertaha/scratchy/internal/files"
	"github.com/rangertaha/scratchy/internal/middleware"
	"github.com/rangertaha/scratchy/internal/model"
	api "github.com/rangertaha/scratchy/internal/services/api/service"
	downloader "github.com/rangertaha/scratchy/internal/services/downloader/service"
	exporter "github.com/rangertaha/scratchy/internal/services/exporter/service"
	job "github.com/rangertaha/scratchy/internal/services/job/service"
	pipeline "github.com/rangertaha/scratchy/internal/services/pipeline/service"
	scheduler "github.com/rangertaha/scratchy/internal/services/scheduler/service"
	"github.com/rangertaha/scratchy/internal/spider"
	"github.com/rangertaha/scratchy/internal/store"
)

// Main runs the command line and exits.
func Main() { os.Exit(cli.Execute(os.Args, os.Stdout, os.Stderr)) }

// Blocks of the settings file. Decode reads the settings of your own in one.
type (
	Middleware         = config.Middleware
	Backend            = config.Backend
	DownloaderSettings = config.Downloader
)

// What a job is, and what it finds.
type (
	Job    = model.Job
	Spec   = model.Spec
	Record = model.Record
	Found  = extract.Found
)

// What the middlewares of each stage handle.
type (
	Submission   = job.Submission
	Link         = scheduler.Request
	Request      = downloader.Request
	Response     = downloader.Response
	Page         = spider.Response
	Item         = pipeline.Item
	StoredRecord = exporter.Record
)

// Handlers, which a middleware gets and returns.
type (
	JobHandler      = job.Handler
	LinkHandler     = scheduler.Handler
	DownloadHandler = downloader.Handler
	PageHandler     = spider.Handler
	ItemHandler     = pipeline.Handler
	RecordHandler   = exporter.Handler
)

// The stages, each with a Register for middlewares.
var (
	// OnRequest runs around an HTTP request to the API: stage "api".
	OnRequest = api.Middleware
	// OnJob runs around the start of a run: stage "job".
	OnJob = job.Middleware
	// OnLink runs around a link joining the queue: stage "scheduler".
	OnLink = scheduler.Middleware
	// OnDownload runs around a download: stage "downloader".
	OnDownload = downloader.Middleware
	// OnPage runs around the reading of a page: stage "spider".
	OnPage = spider.Middleware
	// OnItem runs around an item, before it is checked: stage "pipeline".
	OnItem = pipeline.Middleware
	// OnRecord runs around the storing of an item: stage "exporter".
	OnRecord = exporter.Middleware
)

// Ignore is the error that drops what is being handled for good. The job's
// report counts the reason.
func Ignore(format string, a ...any) error { return middleware.Ignore(format, a...) }

// Kinds of things to register.
type (
	// StorageOpener opens a file store from its block.
	StorageOpener = files.Opener
	// Dialect says how GORM connects to a database.
	Dialect = store.Dialect
	// Embedder turns texts into vectors.
	Embedder = embed.Embedder
	// Downloader fetches one URL.
	Downloader = downloader.Downloader
	// Waiting is a page in the queue, and Before says which of two goes first.
	Waiting = scheduler.Waiting
	Before  = scheduler.Before
)

// RegisterStorage adds a file store, for blocks like storage "name" and cache "name".
func RegisterStorage(name string, open StorageOpener) { files.Register(name, open) }

// RegisterDatabase adds a database, for the block database "name".
func RegisterDatabase(name string, d Dialect) { store.Register(name, d) }

// RegisterEmbedder adds a model for vectors, for the block embedding "name".
func RegisterEmbedder(name string, open func(*Backend) (Embedder, error)) {
	embed.Register(name, open)
}

// RegisterDownloader adds a downloader, for type in the downloader block.
func RegisterDownloader(name string, open func(*DownloaderSettings) (Downloader, error)) {
	downloader.Register(name, open)
}

// RegisterQueue adds an order of pages, for queue in the scheduler block.
func RegisterQueue(name string, before Before) { scheduler.RegisterQueue(name, before) }
