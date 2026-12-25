package store

import (
	"context"
	"encoding/json"
	"errors"
	"slices"
	"time"

	"gorm.io/gorm"

	"github.com/rangertaha/scratchy/pkg/model"
)

// sharedRow is a pattern set or an extractor that jobs share.
type sharedRow struct {
	Name     string `gorm:"primaryKey"`
	Revision int64
	Created  int64
	Updated  int64
	By       *string
	Body     string
}

type (
	patternRow struct {
		Row sharedRow `gorm:"embedded"`
	}
	extractorRow struct {
		Row sharedRow `gorm:"embedded"`
	}

	// jobPatternRow and jobExtractorRow say which jobs use which.
	jobPatternRow struct {
		Job     string `gorm:"primaryKey;size:32"`
		Pattern string `gorm:"primaryKey;index"`
	}
	jobExtractorRow struct {
		Job       string `gorm:"primaryKey;size:32"`
		Extractor string `gorm:"primaryKey;index"`
	}
)

func (patternRow) TableName() string      { return "pattern" }
func (extractorRow) TableName() string    { return "extractor" }
func (jobPatternRow) TableName() string   { return "job_pattern" }
func (jobExtractorRow) TableName() string { return "job_extractor" }

// tables are where a kind is kept, and its links to jobs.
var tables = map[string]struct{ table, links, column string }{
	model.SharedPatterns:  {"pattern", "job_pattern", "pattern"},
	model.SharedExtractor: {"extractor", "job_extractor", "extractor"},
}

// link notes what a saved job uses.
func link(tx *gorm.DB, id string, spec *model.Spec) error {
	patterns, extractors := spec.Uses()
	if err := errors.Join(tx.Where("job = ?", id).Delete(&jobPatternRow{}).Error, tx.Where("job = ?", id).Delete(&jobExtractorRow{}).Error); err != nil {
		return err
	}
	for _, p := range patterns {
		if err := tx.Create(&jobPatternRow{id, p}).Error; err != nil {
			return err
		}
	}
	for _, e := range extractors {
		if err := tx.Create(&jobExtractorRow{id, e}).Error; err != nil {
			return err
		}
	}
	return nil
}

// Library returns the part of the library that a spec uses.
func (s *Store) Library(ctx context.Context, spec *model.Spec) (l model.Library, err error) {
	patterns, want := spec.Uses()
	db := s.db.WithContext(ctx)
	if len(patterns) > 0 {
		var rows []sharedRow
		if err := db.Table("pattern").Where("name IN ?", patterns).Find(&rows).Error; err != nil {
			return l, err
		}
		if l.Patterns, err = bodies[model.PatternSet](rows); err != nil {
			return l, err
		}
	}
	asked := map[string]bool{}
	for len(want) > 0 { // those found may extend others
		var rows []sharedRow
		if err := db.Table("extractor").Where("name IN ?", want).Find(&rows).Error; err != nil {
			return l, err
		}
		for _, n := range want {
			asked[n] = true
		}
		more, err := bodies[model.Extractor](rows)
		if err != nil {
			return l, err
		}
		want = nil
		for _, e := range more {
			if e.Extends != "" && !asked[e.Extends] {
				want = append(want, e.Extends)
			}
		}
		l.Extractors = append(l.Extractors, more...)
	}
	return l, nil
}

func bodies[T any](rows []sharedRow) ([]T, error) {
	out := make([]T, len(rows))
	for i, r := range rows {
		if err := json.Unmarshal([]byte(r.Body), &out[i]); err != nil {
			return nil, err
		}
	}
	return out, nil
}

// SaveLibrary adds to the library, over what has the same names.
func (s *Store) SaveLibrary(ctx context.Context, l model.Library) error {
	return s.db.WithContext(ctx).Transaction(func(tx *gorm.DB) error {
		for _, p := range l.Patterns {
			if err := saveShared(tx, model.SharedPatterns, p.Name, p); err != nil {
				return err
			}
		}
		for _, e := range l.Extractors {
			if err := saveShared(tx, model.SharedExtractor, e.Name, e); err != nil {
				return err
			}
		}
		return nil
	})
}

func saveShared(tx *gorm.DB, kind, name string, v any) error {
	data, err := json.Marshal(v)
	if err != nil {
		return err
	}
	t := tables[kind].table
	now := time.Now().UnixMicro()
	r := sharedRow{Name: name, Created: now}
	if err := tx.Table(t).Where("name = ?", name).Take(&r).Error; err != nil && !errors.Is(err, gorm.ErrRecordNotFound) {
		return err
	}
	if r.Body == string(data) {
		return nil
	}
	r.Revision++
	r.Updated, r.Body = now, string(data)
	if err := tx.Table(t).Save(&r).Error; err != nil {
		return err
	}
	return tx.Create(&revisionRow{Kind: kind, Subject: name, Revision: r.Revision, Body: r.Body, Created: now}).Error
}

// Shared lists the library.
func (s *Store) Shared(ctx context.Context) ([]model.Shared, error) {
	out := []model.Shared{}
	for _, kind := range []string{model.SharedPatterns, model.SharedExtractor} {
		t := tables[kind]
		var rows []sharedRow
		if err := s.db.WithContext(ctx).Table(t.table).Order("name").Find(&rows).Error; err != nil {
			return nil, err
		}
		var counts []struct {
			Name string
			N    int64
		}
		if err := s.db.WithContext(ctx).Table(t.links).Select(t.column + " AS name, count(*) AS n").Group(t.column).Scan(&counts).Error; err != nil {
			return nil, err
		}
		for _, r := range rows {
			var l model.Library
			var err error
			if kind == model.SharedPatterns {
				l.Patterns, err = bodies[model.PatternSet]([]sharedRow{r})
			} else {
				l.Extractors, err = bodies[model.Extractor]([]sharedRow{r})
			}
			if err != nil {
				return nil, err
			}
			x := model.Shared{Kind: kind, Name: r.Name, Revision: r.Revision, Updated: time.UnixMicro(r.Updated).UTC(), Source: string(l.Encode())}
			for _, c := range counts {
				if c.Name == r.Name {
					x.Jobs = c.N
				}
			}
			out = append(out, x)
		}
	}
	return out, nil
}

// DeleteShared removes something no job uses.
func (s *Store) DeleteShared(ctx context.Context, kind, name string) error {
	t, ok := tables[kind]
	if !ok {
		return model.Invalid("%q should be patterns or extractor", kind)
	}
	return s.db.WithContext(ctx).Transaction(func(tx *gorm.DB) error {
		var jobs int64
		if err := tx.Table(t.links).Where(t.column+" = ?", name).Count(&jobs).Error; err != nil {
			return err
		}
		if jobs > 0 {
			return model.Errorf(model.KindConflict, "%s %q is used by %d jobs", kind, name, jobs)
		}
		if kind == model.SharedExtractor {
			var rows []sharedRow
			if err := tx.Table(t.table).Find(&rows).Error; err != nil {
				return err
			}
			all, err := bodies[model.Extractor](rows)
			if err != nil {
				return err
			}
			if i := slices.IndexFunc(all, func(e model.Extractor) bool { return e.Extends == name && e.Name != name }); i >= 0 {
				return model.Errorf(model.KindConflict, "extractor %q extends %q", all[i].Name, name)
			}
		}
		res := tx.Table(t.table).Where("name = ?", name).Delete(&sharedRow{})
		if res.Error == nil && res.RowsAffected == 0 {
			return model.Errorf(model.KindNotFound, "there is no shared %s %q", kind, name)
		}
		return res.Error
	})
}
