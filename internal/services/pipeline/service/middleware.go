package service

import (
	"time"

	"github.com/rangertaha/scratchy/internal/middleware"
	"github.com/rangertaha/scratchy/internal/model"
	pipelineclient "github.com/rangertaha/scratchy/internal/services/pipeline/client"
)

// Item is a record as a spider found it. A middleware may change Values before
// it calls next, and may call next more than once to make several of one.
type Item struct {
	Job       model.Job
	Extractor string
	URL       string
	FetchedAt time.Time
	Values    map[string]any

	raw   pipelineclient.Raw
	calls int
}

// JobName is the name of the item's job.
func (i *Item) JobName() string { return i.Job.Spec.Name }

// Handler checks an item and passes it on to be stored.
type Handler = middleware.Handler[*Item, struct{}]

// Middleware runs around each item before it is checked for the props it must
// have: Scrapy's item pipelines. An item dropped with middleware.Ignore counts
// as rejected in the job's report.
var Middleware = middleware.For[*Item, struct{}]("pipeline")
