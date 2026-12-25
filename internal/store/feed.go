package store

import (
	"context"
	"slices"

	"github.com/rangertaha/scratchy/internal/model"
)

// Last returns the seq of the newest item.
func (s *Store) Last(ctx context.Context) (seq uint64, err error) {
	return seq, s.db.WithContext(ctx).Model(&itemRow{}).Select("COALESCE(MAX(seq), 0)").Scan(&seq).Error
}

// Feed returns items in the order they were stored, of any of the jobs, given by
// name or by the id of a run, and of any of the types. With types it also
// returns the items whose type is not known yet, as pending.
func (s *Store) Feed(ctx context.Context, f model.Feed) ([]model.FeedItem, error) {
	db := s.db.WithContext(ctx)
	q := db.Omit("vector").Where("seq > ?", f.After).Order("seq").Limit(f.Limit)
	if len(f.Jobs) > 0 {
		var ids []string
		if err := db.Model(&jobRow{}).Where("name IN ?", f.Jobs).Pluck("id", &ids).Error; err != nil {
			return nil, err
		}
		q = q.Where("job IN ? OR job IN (?)", f.Jobs, db.Model(&runRow{}).Select("id").Where("job IN ?", ids))
	}
	if len(f.Types) > 0 {
		q = q.Where("type IN ? OR typed = 0", f.Types)
	}
	var rows []itemRow
	if err := q.Find(&rows).Error; err != nil {
		return nil, err
	}
	records := make([]model.Record, len(rows))
	var runs []string
	for i, r := range rows {
		var err error
		if records[i], err = r.record(); err != nil {
			return nil, err
		}
		if !slices.Contains(runs, r.Job) {
			runs = append(runs, r.Job)
		}
	}
	if err := attach(db, records); err != nil {
		return nil, err
	}
	var names []struct{ ID, Name string }
	if err := db.Table("run").Select("run.id AS id, job.name AS name").Joins("JOIN job ON job.id = run.job").Where("run.id IN ?", runs).Scan(&names).Error; err != nil {
		return nil, err
	}
	out := make([]model.FeedItem, len(rows))
	for i, r := range rows {
		out[i] = model.FeedItem{Record: records[i], Pending: r.Typed == 0}
		for _, n := range names {
			if n.ID == r.Job {
				out[i].JobName = n.Name
			}
		}
	}
	return out, nil
}
