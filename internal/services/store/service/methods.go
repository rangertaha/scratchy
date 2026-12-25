package service

import (
	"context"
	"encoding/json"
	"errors"
	"time"

	"github.com/rangertaha/scratchy/internal/bus"
	"github.com/rangertaha/scratchy/internal/learn"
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
		tell(ctx, b, m, storeclient.MethodAddItems, db.AddItems),
		serve(ctx, b, m, storeclient.MethodItems, func(ctx context.Context, r storeclient.Items) ([]model.Record, error) {
			return fit(db.Items(ctx, r.Run, r.Item, r.After, r.Limit))
		}),
		serve(ctx, b, m, storeclient.MethodSpecOf, func(ctx context.Context, run string) (s storeclient.Saved, err error) {
			s.Spec, s.Revision, s.Found, err = db.SpecOf(ctx, run)
			return s, err
		}),
		serve(ctx, b, m, storeclient.MethodItemsOfJob, func(ctx context.Context, r storeclient.Latest) ([]learn.Item, error) {
			return fit(db.ItemsOfJob(ctx, r.Run, r.Limit))
		}),
		serve(ctx, b, m, storeclient.MethodCorrections, func(ctx context.Context, r storeclient.Latest) ([]learn.Correction, error) {
			return fit(db.CorrectionsOf(ctx, r.Run, r.Limit))
		}),
		serve(ctx, b, m, storeclient.MethodLessons, func(ctx context.Context, r storeclient.Lessons) ([]learn.Lesson, error) {
			return db.Lessons(ctx, r.Jobs, r.Limit)
		}),
		tell(ctx, b, m, storeclient.MethodLearned, func(ctx context.Context, l storeclient.Learned) error {
			var why error
			if l.Why != "" {
				why = errors.New(l.Why)
			}
			return db.Learned(ctx, l.Spec, l.Based, l.Changed, l.Lessons, why)
		}),
		serve(ctx, b, m, storeclient.MethodClassify, db.ClassifyItems),
		tell(ctx, b, m, storeclient.MethodSaw, db.Saw),
		serve(ctx, b, m, storeclient.MethodModels, func(ctx context.Context, _ storeclient.None) ([]model.Statistical, error) { return db.Models(ctx) }),
		serve(ctx, b, m, storeclient.MethodModel, db.Model),
		serve(ctx, b, m, storeclient.MethodFileAt, func(ctx context.Context, r storeclient.FileAt) (*model.File, error) {
			return db.FileAt(ctx, r.URL, r.Since)
		}),
		tell(ctx, b, m, storeclient.MethodAttach, func(ctx context.Context, r storeclient.Attach) error {
			r.Attached.Item, r.Attached.Job = r.Item, r.Job
			return db.Attach(ctx, r.Attached, r.Fresh)
		}),
		tell(ctx, b, m, storeclient.MethodSetImage, db.SetImage),
		serve(ctx, b, m, storeclient.MethodFile, func(ctx context.Context, id string) (o storeclient.FileOf, err error) {
			o.File, o.Items, err = db.File(ctx, id, 20)
			return o, err
		}),
		serve(ctx, b, m, storeclient.MethodForgetFiles, func(ctx context.Context, r storeclient.Forget) ([]string, error) {
			return db.ForgetFiles(ctx, r.Before, r.Limit)
		}),
		tell(ctx, b, m, storeclient.MethodSaveModel, func(ctx context.Context, r storeclient.SaveModel) error { return db.SaveModel(ctx, r.Model, r.By) }),
		tell(ctx, b, m, storeclient.MethodResetModel, db.ResetModel),
		serve(ctx, b, m, storeclient.MethodBeliefs, func(ctx context.Context, r storeclient.Sites) ([]model.Belief, error) {
			return fit(db.Beliefs(ctx, r.Sites, r.Limit))
		}),
		// The first time this goes through every job.
		slowly(ctx, b, m, storeclient.MethodEmbedded, func(ctx context.Context, name string) (storeclient.None, error) {
			return storeclient.None{}, db.Embedded(ctx, name)
		}),
		serve(ctx, b, m, storeclient.MethodUnembedded, func(ctx context.Context, r storeclient.Unembedded) ([]model.Unembedded, error) {
			switch r.Of {
			case model.OfItems:
				return fit(db.ItemsToEmbed(ctx, r.Limit))
			case model.OfPatterns:
				return db.PatternsToEmbed(ctx, r.Limit)
			case model.OfDomains:
				return db.DomainsToEmbed(ctx, r.Limit, settle)
			case model.OfTypes:
				return db.TypesToEmbed(ctx, r.Model)
			}
			return nil, model.Invalid("there are no vectors of %q", r.Of)
		}),
		tell(ctx, b, m, storeclient.MethodSetVectors, func(ctx context.Context, v storeclient.Vectors) error {
			if len(v.Rows) != len(v.Vectors) {
				return model.Invalid("%d vectors for %d rows", len(v.Vectors), len(v.Rows))
			}
			switch v.Of {
			case model.OfItems:
				return db.SetItemVectors(ctx, v.Model, v.Rows, v.Vectors)
			case model.OfPatterns:
				return db.SetPatternVectors(ctx, v.Model, v.Rows, v.Vectors)
			case model.OfDomains:
				return db.SetDomainVectors(ctx, v.Model, v.Rows, v.Vectors)
			case model.OfTypes:
				return db.SetTypeVectors(ctx, v.Model, v.Rows, v.Vectors)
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
		serve(ctx, b, m, storeclient.MethodOwnTopics, func(ctx context.Context, _ storeclient.None) ([]model.Topic, error) { return db.OwnTopics(ctx) }),
		serve(ctx, b, m, storeclient.MethodTopics, func(ctx context.Context, r storeclient.FindTopics) ([]model.Topic, error) {
			return fit(db.Topics(ctx, r.Parent, r.Search, r.Limit))
		}),
		serve(ctx, b, m, storeclient.MethodStandards, func(ctx context.Context, _ storeclient.None) ([]model.Standard, error) { return db.Standards(ctx) }),
		serve(ctx, b, m, storeclient.MethodStandardTypes, func(ctx context.Context, r storeclient.FindTopics) ([]model.StandardType, error) {
			return fit(db.StandardTypes(ctx, r.Parent, r.Search, r.Limit))
		}),
		serve(ctx, b, m, storeclient.MethodFeed, func(ctx context.Context, f model.Feed) ([]model.FeedItem, error) { return fit(db.Feed(ctx, f)) }),
		serve(ctx, b, m, storeclient.MethodLast, func(ctx context.Context, _ storeclient.None) (uint64, error) { return db.Last(ctx) }),
		tell(ctx, b, m, storeclient.MethodTagSite, func(ctx context.Context, r storeclient.TagSite) error {
			return db.TagSite(ctx, r.Site, r.Add, r.Remove, r.By)
		}),
		tell(ctx, b, m, storeclient.MethodTagByItems, db.TagByItems),
		tell(ctx, b, m, storeclient.MethodMeasure, db.Measure),
		serve(ctx, b, m, storeclient.MethodSiteDays, func(ctx context.Context, r storeclient.FindMetrics) ([]model.SiteMetrics, error) {
			return db.SiteDays(ctx, r.Site, r.Days)
		}),
		serve(ctx, b, m, storeclient.MethodSiteTotals, func(ctx context.Context, r storeclient.FindMetrics) ([]model.SiteMetrics, error) {
			return fit(db.SiteTotals(ctx, r.Days, r.Sort, r.Limit))
		}),
		slowly(ctx, b, m, storeclient.MethodSite, func(ctx context.Context, r storeclient.Page) (model.Site, error) {
			return db.Site(ctx, r.Text, r.Limit)
		}),
		slowly(ctx, b, m, storeclient.MethodSearchItems, func(ctx context.Context, n storeclient.Near) ([]model.Hit, error) {
			return fit(db.SearchItems(ctx, n.Model, n.Vector, n.Item, n.Domain, n.Limit))
		}),
		slowly(ctx, b, m, storeclient.MethodSimilarPatterns, func(ctx context.Context, n storeclient.Near) ([]model.URLPattern, error) {
			return db.SimilarPatterns(ctx, n.Model, n.Vector, n.Domain, n.Limit)
		}),
		slowly(ctx, b, m, storeclient.MethodToReview, func(ctx context.Context, f model.ReviewFilter) ([]model.Hit, error) { return fit(db.ToReview(ctx, f)) }),
		serve(ctx, b, m, storeclient.MethodItem, db.Item),
		serve(ctx, b, m, storeclient.MethodReview, func(ctx context.Context, r storeclient.Review) (model.Reviewed, error) {
			return db.Review(ctx, r.Seq, r.Review, r.By)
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
			return storeclient.None{}, db.DeleteJob(ctx, id)
		}),
		serve(ctx, b, m, storeclient.MethodRuns, func(ctx context.Context, r storeclient.Page) ([]model.JobView, error) {
			return brief(db.Runs(ctx, r.Text, r.Limit))
		}),
		serve(ctx, b, m, storeclient.MethodRevisions, func(ctx context.Context, r storeclient.Page) ([]model.Revision, error) {
			return db.Revisions(ctx, r.Text, r.Limit)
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
		serve(ctx, b, m, storeclient.MethodRevert, func(ctx context.Context, r storeclient.Revert) (model.SavedJob, error) {
			return db.Revert(ctx, r.Name, r.To)
		}),
		tell(ctx, b, m, storeclient.MethodDeleteSaved, db.DeleteSaved),
		serve(ctx, b, m, storeclient.MethodItemsOfSaved, func(ctx context.Context, r storeclient.Page) ([]learn.Item, error) {
			return fit(db.ItemsOfSaved(ctx, r.Text, r.Limit))
		}),
		serve(ctx, b, m, storeclient.MethodCorrectionsOfSaved, func(ctx context.Context, r storeclient.Page) ([]learn.Correction, error) {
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
