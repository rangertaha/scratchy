// Package scratchy is for building a scratchy of your own, with services, middlewares,
// storage and the like added to it. Register them in an init function, and have
// main call Main:
//
//	func init() { scratchy.RegisterService("alerts", alerts) }
//
//	func main() { scratchy.Main() }
//
// The result has all the commands of scratchy, and its settings name what was
// registered. A program with a command line of its own calls Run instead. See
// docs/architecture.md.
package scratchy

import (
	"context"
	"log/slog"
	"os"
	"time"

	"github.com/rangertaha/scratchy/internal/app"
	"github.com/rangertaha/scratchy/internal/bus"
	"github.com/rangertaha/scratchy/internal/cli"
	"github.com/rangertaha/scratchy/internal/config"
	"github.com/rangertaha/scratchy/internal/embed"
	"github.com/rangertaha/scratchy/internal/extract"
	"github.com/rangertaha/scratchy/internal/files"
	"github.com/rangertaha/scratchy/internal/items"
	"github.com/rangertaha/scratchy/internal/micro"
	"github.com/rangertaha/scratchy/internal/middleware"
	"github.com/rangertaha/scratchy/internal/model"
	apiclient "github.com/rangertaha/scratchy/internal/services/api/client"
	api "github.com/rangertaha/scratchy/internal/services/api/service"
	downloader "github.com/rangertaha/scratchy/internal/services/downloader/service"
	exporter "github.com/rangertaha/scratchy/internal/services/exporter/service"
	job "github.com/rangertaha/scratchy/internal/services/job/service"
	pipeline "github.com/rangertaha/scratchy/internal/services/pipeline/service"
	scheduler "github.com/rangertaha/scratchy/internal/services/scheduler/service"
	"github.com/rangertaha/scratchy/internal/spider"
	"github.com/rangertaha/scratchy/internal/store"
	"github.com/rangertaha/scratchy/internal/version"
)

// Main runs the command line and exits.
func Main() { os.Exit(cli.Execute(os.Args, os.Stdout, os.Stderr)) }

// Run runs the services until ctx ends or one of them fails. The settings are those of the
// file, or of the usual one without a path. Services named here replace those it names, and
// without a logger they write to stderr.
func Run(ctx context.Context, file string, log *slog.Logger, services ...string) error {
	return cli.Serve(ctx, file, log, nil, services...)
}

// Join runs one service in a program of its own, for a scratchy that runs elsewhere: url and
// token are those of its NATS server. The service gets no Settings, and neither file store
// nor cache. It runs until ctx ends or it fails.
func Join(ctx context.Context, url, token, name string, run Service, log *slog.Logger) error {
	if log == nil {
		log = slog.Default()
	}
	return app.Join(ctx, url, token, name, run, version.Version, log)
}

// Client talks to the API of a running scratchy.
type Client = apiclient.Client

// NewClient returns a client of the server at a URL.
func NewClient(url, token string) *Client { return apiclient.New(url, token) }

// What a service of your own works with.
type (
	// Service runs until ctx ends, and calls ready once it takes work. An error stops
	// the whole program.
	Service = micro.Run
	// Env has the service's Settings, Log and Metrics, the Bus to the other services,
	// and the file store and page cache; in a program that only runs services of its own
	// those are there if its settings name them. Its Store is for the store service.
	Env = micro.Env
	Bus = bus.Bus
	// Worker handles the messages of a kind that Bus.Send queued. They are kept until
	// one of the instances has handled them.
	Worker[T any] = bus.Worker[T]
	// Items are what the crawls found, and Filter picks some of them.
	Items  = items.Items
	Filter = items.Filter
)

// RegisterService adds a service. It runs with the others, or alone with serve --service
// name, and its settings are in the block service "name". It panics when the name is taken
// or no name for a service.
func RegisterService(name string, run Service) {
	if err := app.Register(name, run); err != nil {
		panic(err)
	}
}

// NewItems returns the items, to read or follow.
func NewItems(b *Bus) *Items { return items.New(b) }

// Work handles messages of a kind until ctx ends. The instances of a service share them.
func Work[T any](ctx context.Context, env *Env, w Worker[T], ready func()) error {
	if w.Meter == nil {
		w.Meter = env.Meter
	}
	if w.Timeout == 0 {
		w.Timeout = time.Minute
	}
	return bus.Work(ctx, env.Bus, w, ready)
}

// Serve answers calls of a service's method until ctx ends, and returns at once. Each call
// goes to one of the instances.
func Serve[Req, Resp any](ctx context.Context, env *Env, service, method string, fn func(context.Context, Req) (Resp, error)) error {
	return bus.Serve(ctx, env.Bus, env.Meter, service, method, fn)
}

// Call asks a service, and waits for the answer.
func Call[Req, Resp any](ctx context.Context, b *Bus, service, method string, req Req) (Resp, error) {
	return bus.Call[Req, Resp](ctx, b, service, method, req)
}

// Invalid is the error for a caller that asked for something wrong. It sees the text of it;
// of other errors only the log has that.
func Invalid(format string, a ...any) error { return model.Invalid(format, a...) }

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
