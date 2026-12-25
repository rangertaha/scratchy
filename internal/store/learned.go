package store

import (
	"context"
	"encoding/json"
	"errors"
	"time"

	"gorm.io/gorm"
	"gorm.io/gorm/clause"

	"github.com/rangertaha/scratchy/internal/learn"
	"github.com/rangertaha/scratchy/internal/model"
)

// Who a revision is by when a person did not write it.
const (
	Analyzer = model.ByAnalyzer
	Agent    = model.ByAgent
)

// lessonRow is something the analyzer learned about a job's site.
type lessonRow struct {
	Job   string `gorm:"primaryKey;size:32"`
	Kind  string `gorm:"primaryKey;size:16;index:idx_lesson_what,priority:1"`
	Prop  string `gorm:"primaryKey;index:idx_lesson_what,priority:2"`
	Value string `gorm:"primaryKey"`
}

func (lessonRow) TableName() string { return "lesson" }

// Lessons lists what was learned about at least so many jobs, the most common
// first.
func (s *Store) Lessons(ctx context.Context, jobs, limit int) (out []learn.Lesson, err error) {
	return out, s.db.WithContext(ctx).Model(&lessonRow{}).Select("kind, prop, value").Group("kind, prop, value").
		Having("count(*) >= ?", jobs).Order("count(*) DESC, kind, prop, value").Limit(limit).Scan(&out).Error
}

// ItemsOfJob returns the latest items of the saved job a run belongs to, from
// that run and the ones before it.
func (s *Store) ItemsOfJob(ctx context.Context, run string, limit int) ([]learn.Item, error) {
	db := s.db.WithContext(ctx)
	return latest(db, db.Model(&runRow{}).Select("job").Where("id = ?", run), limit)
}

// ItemsOfSaved is ItemsOfJob for a saved job by its name.
func (s *Store) ItemsOfSaved(ctx context.Context, name string, limit int) ([]learn.Item, error) {
	db := s.db.WithContext(ctx)
	return latest(db, db.Model(&jobRow{}).Select("id").Where("name = ?", name), limit)
}

func latest(db, job *gorm.DB, limit int) ([]learn.Item, error) {
	var runs []string
	if err := db.Model(&runRow{}).Where("job = (?)", job).
		Order("started DESC").Limit(10).Pluck("id", &runs).Error; err != nil || len(runs) == 0 {
		return nil, err
	}
	var rows []itemRow
	if err := db.Omit("vector").Where("job IN ? AND status <> ?", runs, model.Bad).Order("seq DESC").Limit(limit).Find(&rows).Error; err != nil {
		return nil, err
	}
	out := make([]learn.Item, len(rows))
	for i, r := range rows {
		out[i] = learn.Item{URL: r.URL, Extractor: r.Item, Reviewed: r.Status == model.Valid}
		if err := json.Unmarshal([]byte(r.Data), &out[i].Values); err != nil {
			return nil, err
		}
	}
	return out, nil
}

// SpecOf returns the saved spec a run was started from, with its revision. It
// reports false when the job was changed or deleted since.
func (s *Store) SpecOf(ctx context.Context, run string) (spec model.Spec, revision int64, ok bool, err error) {
	db := s.db.WithContext(ctx)
	var r runRow
	if err := db.Select("id", "job", "revision").Where("id = ?", run).Take(&r).Error; err != nil {
		if errors.Is(err, gorm.ErrRecordNotFound) {
			err = nil
		}
		return spec, 0, false, err
	}
	var j jobRow
	if err := db.Where("id = ? AND revision = ?", r.Job, r.Revision).Take(&j).Error; err != nil {
		if errors.Is(err, gorm.ErrRecordNotFound) {
			err = nil
		}
		return spec, 0, false, err
	}
	return spec, j.Revision, true, json.Unmarshal([]byte(j.Spec), &spec)
}

// Learned saves what the analyzer made of a job, unless someone changed the job
// in the meantime, and when it last looked. Without changes spec is not saved.
func (s *Store) Learned(ctx context.Context, spec model.Spec, based int64, changed bool, lessons []learn.Lesson, why error) error {
	return s.db.WithContext(ctx).Transaction(func(tx *gorm.DB) error {
		r, found, err := locked(tx, spec.Name)
		if err != nil || !found {
			return err
		}
		if r.Revision != based {
			return model.Errorf(model.KindConflict, "job %q was changed in the meantime", spec.Name)
		}
		if changed {
			if r, err = save(tx, spec, Analyzer); err != nil {
				return err
			}
			for _, x := range lessons {
				if err := tx.Clauses(clause.OnConflict{DoNothing: true}).Create(&lessonRow{r.ID, x.Kind, x.Prop, x.Value}).Error; err != nil {
					return err
				}
			}
		}
		r.LearnedAt, r.LearnError = micros(time.Now()), nil
		if why != nil {
			r.LearnError = opt(why.Error())
		}
		return tx.Save(&r).Error
	})
}

// Revisions lists a job's latest revisions, newest first.
func (s *Store) Revisions(ctx context.Context, job string, limit int) ([]model.Revision, error) {
	var rows []revisionRow
	if err := s.db.WithContext(ctx).Omit("body").Where("kind = 'job' AND subject = ?", job).Order("revision DESC").Limit(limit).Find(&rows).Error; err != nil {
		return nil, err
	}
	out := make([]model.Revision, len(rows))
	for i, r := range rows {
		out[i] = model.Revision{Revision: r.Revision, Created: time.UnixMicro(r.Created).UTC(), By: text(r.By)}
	}
	return out, nil
}

// Revert saves an earlier revision of a job as its next one; 0 is the one before
// the last. If it undoes what the analyzer did, the analyzer is told to leave
// the job alone, as it would come to the same result again.
func (s *Store) Revert(ctx context.Context, name string, to int64) (out model.SavedJob, err error) {
	err = s.db.WithContext(ctx).Transaction(func(tx *gorm.DB) error {
		r, found, err := locked(tx, name)
		if err != nil {
			return err
		}
		if !found {
			return noJob(name)
		}
		if to == 0 {
			to = r.Revision - 1
		}
		var old revisionRow
		err = tx.Where("kind = 'job' AND subject = ? AND revision = ?", r.ID, to).Take(&old).Error
		if errors.Is(err, gorm.ErrRecordNotFound) || to == r.Revision {
			return model.Errorf(model.KindNotFound, "job %q has no earlier revision %d; it is at %d", name, to, r.Revision)
		}
		if err != nil {
			return err
		}
		var spec model.Spec
		if err := json.Unmarshal([]byte(old.Body), &spec); err != nil {
			return err
		}
		var learned int64
		if err := tx.Model(&revisionRow{}).Where("kind = 'job' AND subject = ? AND revision > ? AND \"by\" = ?", r.ID, to, Analyzer).Count(&learned).Error; err != nil {
			return err
		}
		if learned > 0 {
			// What did not suit this site is no advice for others.
			if err := tx.Where("job = ?", r.ID).Delete(&lessonRow{}).Error; err != nil {
				return err
			}
			if spec.Settings == nil {
				spec.Settings = &model.Settings{}
			}
			spec.Settings.Learn = new(false)
		}
		spec.Enabled = nil // whether it runs is not a matter of its rules
		if r, err = save(tx, spec, ""); err != nil {
			return err
		}
		j, err := r.saved()
		out = j.SavedJob
		return err
	})
	return out, err
}
