package store

import (
	"context"
	"encoding/json"
	"errors"
	"time"

	"gorm.io/gorm"

	"github.com/rangertaha/scratchy/internal/learn"
	"github.com/rangertaha/scratchy/internal/model"
)

// modelRow is a model whose values were changed from the built-in ones.
type modelRow struct {
	Name     string `gorm:"primaryKey"`
	Revision int64
	Updated  int64
	By       *string
	Body     string
}

func (modelRow) TableName() string { return "model" }

func modelOf(db *gorm.DB, name string) (model.Statistical, error) {
	m, err := learn.Model(name)
	if err != nil {
		return m, err
	}
	var r modelRow
	if err := db.Where("name = ?", name).Take(&r).Error; errors.Is(err, gorm.ErrRecordNotFound) {
		return m, nil
	} else if err != nil {
		return m, err
	}
	m.Values, m.Revision = nil, r.Revision
	if err := json.Unmarshal([]byte(r.Body), &m.Values); err != nil {
		return m, err
	}
	return m, learn.CheckModel(&m)
}

// Model returns a model with the values in use.
func (s *Store) Model(ctx context.Context, name string) (model.Statistical, error) {
	return modelOf(s.db.WithContext(ctx), name)
}

// Models lists all models.
func (s *Store) Models(ctx context.Context) (out []model.Statistical, err error) {
	for _, b := range learn.Models() {
		m, err := s.Model(ctx, b.Name)
		if err != nil {
			return nil, err
		}
		out = append(out, m)
	}
	return out, nil
}

// SaveModel changes a model. If m has a revision it must be the current one.
func (s *Store) SaveModel(ctx context.Context, m model.Statistical, by string) error {
	if err := learn.CheckModel(&m); err != nil {
		return err
	}
	return s.db.WithContext(ctx).Transaction(func(tx *gorm.DB) error {
		old, err := modelOf(tx, m.Name)
		if err != nil {
			return err
		}
		if m.Revision != 0 && m.Revision != old.Revision {
			return model.Errorf(model.KindConflict, "model %q is at revision %d by now, not %d", m.Name, old.Revision, m.Revision)
		}
		// Revisions go on after the built-in values were taken back.
		var last int64
		if err := tx.Model(&revisionRow{}).Where("kind = ? AND subject = ?", "model", m.Name).Select("COALESCE(MAX(revision), 0)").Scan(&last).Error; err != nil {
			return err
		}
		body, err := json.Marshal(m.Values)
		if err != nil {
			return err
		}
		now := time.Now().UnixMicro()
		if err := tx.Save(&modelRow{Name: m.Name, Revision: last + 1, Updated: now, By: opt(by), Body: string(body)}).Error; err != nil {
			return err
		}
		return tx.Create(&revisionRow{Kind: "model", Subject: m.Name, Revision: last + 1, Body: string(body), Created: now, By: opt(by)}).Error
	})
}

// ResetModel goes back to a model's built-in values.
func (s *Store) ResetModel(ctx context.Context, name string) error {
	if _, err := learn.Model(name); err != nil {
		return err
	}
	return s.db.WithContext(ctx).Where("name = ?", name).Delete(&modelRow{}).Error
}
