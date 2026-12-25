package service

import (
	"github.com/rangertaha/scratchy/internal/middleware"
	"github.com/rangertaha/scratchy/internal/model"
)

// Record is a checked item that is about to be stored.
type Record struct {
	Job model.Job
	model.Record
}

// JobName is the name of the record's job.
func (r *Record) JobName() string { return r.Job.Spec.Name }

// Handler stores a record.
type Handler = middleware.Handler[*Record, struct{}]

// Middleware runs around the storing of each record, to send it elsewhere too
// or instead. A record may come twice, after a crash or an error; its ID is
// the same then.
var Middleware = middleware.For[*Record, struct{}]("exporter")
