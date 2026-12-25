package store

import (
	"context"
	"encoding/json"
	"errors"
	"time"

	"gorm.io/gorm"

	"github.com/rangertaha/scratchy/pkg/model"
)

// Analyzer is who a revision is by when a person did not write it.
const Analyzer = "analyzer"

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
func (s *Store) Learned(ctx context.Context, spec model.Spec, based int64, changed bool, why error) error {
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
