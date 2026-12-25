package store

import (
	"context"

	"gorm.io/gorm"
	"gorm.io/gorm/clause"

	"github.com/rangertaha/scratchy/internal/learn"
	"github.com/rangertaha/scratchy/internal/markov"
	"github.com/rangertaha/scratchy/internal/model"
)

// selectorFitRow is how likely a selector fits one kind of page of a site, by
// every run so far.
type selectorFitRow struct {
	Domain   string  `gorm:"primaryKey"`
	Shape    string  `gorm:"primaryKey"`
	Prop     string  `gorm:"primaryKey"`
	Selector string  `gorm:"primaryKey;size:16"`
	Text     string  `gorm:"not null;default:''"`
	Fits     float64 `gorm:"not null"`
	Seen     int64   `gorm:"not null;default:0"`
}

func (selectorFitRow) TableName() string { return "selector_fit" }

// Saw adds how selectors did on the pages of a run.
func (s *Store) Saw(ctx context.Context, l []learn.Sighting) error {
	return s.db.WithContext(ctx).Transaction(func(tx *gorm.DB) error {
		m, err := modelOf(tx, learn.FitModel)
		if err != nil {
			return err
		}
		fits := learn.Chain(m)
		for _, x := range l {
			r := selectorFitRow{Domain: x.Site, Shape: x.Shape, Prop: x.Prop, Selector: x.Selector, Fits: markov.Unknown}
			if err := tx.Where("domain = ? AND shape = ? AND prop = ? AND selector = ?", x.Site, x.Shape, x.Prop, x.Selector).Limit(1).Find(&r).Error; err != nil {
				return err
			}
			for _, ok := range x.Worked {
				r.Fits = fits.See(r.Fits, ok)
				r.Seen++
			}
			r.Text = x.Text
			if err := tx.Clauses(clause.OnConflict{UpdateAll: true}).Create(&r).Error; err != nil {
				return err
			}
		}
		return nil
	})
}

// Beliefs lists what is known of the selectors tried on some sites.
func (s *Store) Beliefs(ctx context.Context, sites []string, limit int) ([]model.Belief, error) {
	var rows []selectorFitRow
	if err := s.db.WithContext(ctx).Where("domain IN ?", sites).Order("domain, shape, prop, fits DESC, selector").Limit(limit).Find(&rows).Error; err != nil {
		return nil, err
	}
	out := make([]model.Belief, len(rows))
	for i, r := range rows {
		out[i] = model.Belief{Site: r.Domain, Shape: r.Shape, Prop: r.Prop, Selector: r.Selector, Text: r.Text, Fits: r.Fits, Seen: int(r.Seen)}
	}
	return out, nil
}
