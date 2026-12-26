package service

import (
	"context"
	"encoding/json"
	"errors"
	"time"

	"github.com/rangertaha/scratchy/internal/bus"
	"github.com/rangertaha/scratchy/internal/items"
	"github.com/rangertaha/scratchy/internal/model"
	storeclient "github.com/rangertaha/scratchy/internal/services/store/client"
	"github.com/rangertaha/scratchy/internal/store"
)

const (
	// maxAnswer leaves room in a message for what is around a list.
	maxAnswer = 6 << 20
	// settle is how long a site's vector is good for while more items come.
	settle = 10 * time.Second
)

// Serve answers what the other services ask of the database until ctx
// ends.
func Serve(ctx context.Context, b *bus.Bus, m *bus.Meter, db *store.Store) error {
	r := runs{b, db, items.New(b)}
	return errors.Join(
		serve(ctx, b, m, storeclient.MethodUnfinished, func(ctx context.Context, _ storeclient.None) ([]string, error) { return db.Unfinished(ctx) }),
		tell(ctx, b, m, storeclient.MethodLose, func(ctx context.Context, r storeclient.Lose) error { return db.Lose(ctx, r.Run, r.Why) }),
		serve(ctx, b, m, storeclient.MethodSavedJob, db.SavedJob),
		serve(ctx, b, m, storeclient.MethodLibrary, func(ctx context.Context, s model.Spec) (model.Library, error) { return db.Library(ctx, &s) }),
		serve(ctx, b, m, storeclient.MethodSaveJob, func(ctx context.Context, r storeclient.SaveJob) (model.SavedJob, error) {
			return db.SaveJob(ctx, r.Spec, r.Based, r.By)
		}),
		serve(ctx, b, m, storeclient.MethodMakeDue, db.MakeDue),
		serve(ctx, b, m, storeclient.MethodClaimDue, db.ClaimDue),
		tell(ctx, b, m, storeclient.MethodRefuse, func(ctx context.Context, r storeclient.Refuse) error {
			return db.Refuse(ctx, r.Claim, errors.New(r.Why))
		}),

		// The first time this goes through every job.
		slowly(ctx, b, m, storeclient.MethodEmbedded, func(ctx context.Context, name string) (storeclient.None, error) {
			return storeclient.None{}, db.Embedded(ctx, name)
		}),
		serve(ctx, b, m, storeclient.MethodUnembedded, func(ctx context.Context, r storeclient.Unembedded) ([]model.Unembedded, error) {
			switch r.Of {
			case model.OfPatterns:
				return db.PatternsToEmbed(ctx, r.Limit)
			case model.OfDomains:
				return db.DomainsToEmbed(ctx, r.Limit, settle)
			case model.OfTypes:
				return db.TypesToEmbed(ctx)
			case model.OfTopics:
				return db.TopicsToEmbed(ctx, r.Limit)
			}
			return nil, model.Invalid("there are no vectors of %q", r.Of)
		}),
		tell(ctx, b, m, storeclient.MethodSetVectors, func(ctx context.Context, v storeclient.Vectors) error {
			if len(v.Rows) != len(v.Vectors) {
				return model.Invalid("%d vectors for %d rows", len(v.Vectors), len(v.Rows))
			}
			switch v.Of {
			case model.OfPatterns:
				return db.SetPatternVectors(ctx, v.Model, v.Rows, v.Vectors)
			case model.OfDomains:
				return db.SetDomainVectors(ctx, v.Rows, v.Vectors)
			case model.OfTypes:
				return db.SetTypeVectors(ctx, v.Rows, v.Vectors)
			case model.OfTopics:
				return db.SetTopicVectors(ctx, v.Model, v.Rows, v.Vectors)
			}
			return model.Invalid("there are no vectors of %q", v.Of)
		}),

		// The rest is what people and agents ask through the API.
		serve(ctx, b, m, storeclient.MethodTypes, func(ctx context.Context, _ storeclient.None) ([]model.SavedType, error) { return db.Types(ctx) }),
		serve(ctx, b, m, storeclient.MethodType, db.Type),
		tell(ctx, b, m, storeclient.MethodSaveTypes, func(ctx context.Context, r storeclient.SaveTypes) error { return db.SaveTypes(ctx, r.Types, r.By) }),
		tell(ctx, b, m, storeclient.MethodDeleteType, db.DeleteType),
		serve(ctx, b, m, storeclient.MethodSites, func(ctx context.Context, r storeclient.FindSites) ([]model.Site, error) {
			return fit(db.Sites(ctx, r.Text, r.From, r.Topic, r.Limit))
		}),
		serve(ctx, b, m, storeclient.MethodTopics, func(ctx context.Context, r storeclient.FindTopics) ([]model.Topic, error) {
			return fit(db.Topics(ctx, r.Parent, r.Search, r.Limit))
		}),
		tell(ctx, b, m, storeclient.MethodMeasure, db.Measure),
		serve(ctx, b, m, storeclient.MethodSiteMetrics, func(ctx context.Context, r storeclient.FindMetrics) ([]model.SiteMetrics, error) {
			return fit(db.SiteMetrics(ctx, r.Sort, r.Limit))
		}),
		slowly(ctx, b, m, storeclient.MethodSite, func(ctx context.Context, r storeclient.Page) (model.Site, error) {
			return db.Site(ctx, r.Text, r.Limit)
		}),

		slowly(ctx, b, m, storeclient.MethodSimilarPatterns, func(ctx context.Context, n storeclient.Near) ([]model.URLPattern, error) {
			return db.SimilarPatterns(ctx, n.Model, n.Vector, n.Domain, n.Limit)
		}),
		serve(ctx, b, m, storeclient.MethodShared, func(ctx context.Context, _ storeclient.None) ([]model.Shared, error) { return db.Shared(ctx) }),
		tell(ctx, b, m, storeclient.MethodSaveLibrary, db.SaveLibrary),
		tell(ctx, b, m, storeclient.MethodDeleteShared, func(ctx context.Context, r storeclient.Shared) error { return db.DeleteShared(ctx, r.Kind, r.Name) }),
		tell(ctx, b, m, storeclient.MethodPutJob, db.PutJob),
		serve(ctx, b, m, storeclient.MethodJob, db.Job),
		serve(ctx, b, m, storeclient.MethodJobs, func(ctx context.Context, r storeclient.Page) ([]model.JobView, error) {
			return brief(db.Jobs(ctx, r.From, r.Limit))
		}),
		slowly(ctx, b, m, storeclient.MethodDeleteJob, func(ctx context.Context, id string) (storeclient.None, error) {
			return storeclient.None{}, r.delete(ctx, id)
		}),
		serve(ctx, b, m, storeclient.MethodRuns, func(ctx context.Context, r storeclient.Page) ([]model.JobView, error) {
			return brief(db.Runs(ctx, r.Text, r.Limit))
		}),
		slowly(ctx, b, m, storeclient.MethodSaveJobs, func(ctx context.Context, l []model.Spec) (storeclient.None, error) {
			return storeclient.None{}, db.SaveJobs(ctx, l)
		}),
		serve(ctx, b, m, storeclient.MethodSavedJobs, db.SavedJobs),
		slowly(ctx, b, m, storeclient.MethodQueueSaved, db.QueueSaved),
		serve(ctx, b, m, storeclient.MethodEnableJob, func(ctx context.Context, r storeclient.Enable) (model.SavedJob, error) {
			return db.EnableJob(ctx, r.Name, r.On)
		}),
		serve(ctx, b, m, storeclient.MethodMissing, db.Missing),
		serve(ctx, b, m, storeclient.MethodRevert, db.Revert),
		tell(ctx, b, m, storeclient.MethodDeleteSaved, r.deleteSaved),

		serve(ctx, b, m, storeclient.MethodCorrections, func(ctx context.Context, r storeclient.Page) ([]model.Correction, error) {
			return fit(db.Corrections(ctx, r.Text, r.Limit))
		}),
	)
}

func serve[Req, Resp any](ctx context.Context, b *bus.Bus, m *bus.Meter, method string, fn func(context.Context, Req) (Resp, error)) error {
	return bus.Serve(ctx, b, m, storeclient.Service, method, fn)
}

func tell[Req any](ctx context.Context, b *bus.Bus, m *bus.Meter, method string, fn func(context.Context, Req) error) error {
	return serve(ctx, b, m, method, func(ctx context.Context, r Req) (storeclient.None, error) { return storeclient.None{}, fn(ctx, r) })
}

// fit leaves out the end of a list that is too long for a message.
func fit[T any](list []T, err error) ([]T, error) {
	size := 0
	for i, x := range list {
		data, err := json.Marshal(x)
		if err != nil {
			return nil, err
		}
		if size += len(data) + 1; size > maxAnswer && i > 0 {
			return list[:i], nil
		}
	}
	return list, err
}

func slowly[Req, Resp any](ctx context.Context, b *bus.Bus, m *bus.Meter, method string, fn func(context.Context, Req) (Resp, error)) error {
	return bus.ServeSlow(ctx, b, m, storeclient.Service, method, fn)
}

// brief leaves the specs out of a list of runs, as they can be long.
func brief(l []model.JobView, err error) ([]model.JobView, error) {
	for i := range l {
		l[i].Spec, l[i].Source = model.Spec{Name: l[i].Spec.Name}, ""
	}
	return fit(l, err)
}
