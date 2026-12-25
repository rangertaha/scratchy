package store

import (
	"context"
	"encoding/json"
	"errors"
	"slices"
	"strings"
	"time"

	"gorm.io/gorm"

	"github.com/rangertaha/scratchy/internal/model"
	"github.com/rangertaha/scratchy/internal/standards"
)

// sharedRow is a pattern set, a set of selectors or an extractor that jobs share.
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
	selectorRow struct {
		Row sharedRow `gorm:"embedded"`
	}
	extractorRow struct {
		Row sharedRow `gorm:"embedded"`
	}

	// These say which jobs use which.
	jobPatternRow struct {
		Job     string `gorm:"primaryKey;size:32"`
		Pattern string `gorm:"primaryKey;index"`
	}
	jobSelectorRow struct {
		Job      string `gorm:"primaryKey;size:32"`
		Selector string `gorm:"primaryKey;index"`
	}
	jobExtractorRow struct {
		Job       string `gorm:"primaryKey;size:32"`
		Extractor string `gorm:"primaryKey;index"`
	}
)

func (patternRow) TableName() string      { return "pattern" }
func (selectorRow) TableName() string     { return "selector" }
func (extractorRow) TableName() string    { return "extractor" }
func (jobSelectorRow) TableName() string  { return "job_selector" }
func (jobPatternRow) TableName() string   { return "job_pattern" }
func (jobExtractorRow) TableName() string { return "job_extractor" }

// tables are where a kind is kept, and its links to jobs.
var tables = map[string]struct{ table, links, column string }{
	model.SharedPatterns:  {"pattern", "job_pattern", "pattern"},
	model.SharedSelectors: {"selector", "job_selector", "selector"},
	model.SharedExtractor: {"extractor", "job_extractor", "extractor"},
}

// kinds are in the order in which they build on each other.
var kinds = []string{model.SharedPatterns, model.SharedSelectors, model.SharedExtractor}

// link notes what a saved job uses.
func link(tx *gorm.DB, id string, spec *model.Spec) error {
	if err := unlink(tx, id); err != nil {
		return err
	}
	patterns, selectors, extractors := spec.Uses()
	for i, names := range [][]string{patterns, selectors, extractors} {
		t := tables[kinds[i]]
		for _, n := range names {
			if err := tx.Table(t.links).Create(map[string]any{"job": id, t.column: n}).Error; err != nil {
				return err
			}
		}
	}
	return nil
}

func unlink(tx *gorm.DB, id string) error {
	return errors.Join(
		tx.Where("job = ?", id).Delete(&jobPatternRow{}).Error,
		tx.Where("job = ?", id).Delete(&jobSelectorRow{}).Error,
		tx.Where("job = ?", id).Delete(&jobExtractorRow{}).Error,
	)
}

// Library returns the part of the library that a spec uses.
func (s *Store) Library(ctx context.Context, spec *model.Spec) (l model.Library, err error) {
	patterns, selectors, want := spec.Uses()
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
			selectors = append(selectors, e.Uses()...)
			if e.Extends != "" && !asked[e.Extends] {
				want = append(want, e.Extends)
			}
		}
		l.Extractors = append(l.Extractors, more...)
	}
	for n := range asked { // the types of the standards need not be saved
		if !strings.Contains(n, ":") || slices.ContainsFunc(l.Extractors, func(e model.Extractor) bool { return e.Name == n }) {
			continue
		}
		e, err := standards.All().Extractor(n)
		if err != nil {
			return l, err
		}
		l.Extractors = append(l.Extractors, e)
	}
	if len(selectors) > 0 {
		var rows []sharedRow
		if err := db.Table("selector").Where("name IN ?", selectors).Find(&rows).Error; err != nil {
			return l, err
		}
		if l.Selectors, err = bodies[model.SelectorSet](rows); err != nil {
			return l, err
		}
	}
	kinds := spec.ItemTypes()
	for _, e := range l.Extractors {
		kinds = append(kinds, e.ItemType)
	}
	if len(kinds) > 0 {
		var rows []itemTypeRow
		if err := db.Select("body").Where("name IN ?", kinds).Find(&rows).Error; err != nil {
			return l, err
		}
		l.Types = make([]model.ItemType, len(rows))
		for i, r := range rows {
			if err := json.Unmarshal([]byte(r.Body), &l.Types[i]); err != nil {
				return l, err
			}
		}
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
		for _, x := range l.Selectors {
			if err := saveShared(tx, model.SharedSelectors, x.Name, x); err != nil {
				return err
			}
		}
		for _, e := range l.Extractors {
			if err := saveShared(tx, model.SharedExtractor, e.Name, e); err != nil {
				return err
			}
		}
		var sets, extractors []string
		for _, x := range l.Selectors {
			sets = append(sets, x.Name)
		}
		for _, e := range l.Extractors {
			extractors = append(extractors, e.Name)
		}
		return verifyUsers(tx, tx.Where("id IN (?)", tx.Model(&jobSelectorRow{}).Select("job").Where("selector IN ?", sets)).
			Or("id IN (?)", tx.Model(&jobExtractorRow{}).Select("job").Where("extractor IN ?", extractors)))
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
	r.Updated, r.Body, r.By = now, string(data), nil
	if err := tx.Table(t).Save(&r).Error; err != nil {
		return err
	}
	return tx.Create(&revisionRow{Kind: kind, Subject: name, Revision: r.Revision, Body: r.Body, Created: now}).Error
}

// Shared lists the library.
func (s *Store) Shared(ctx context.Context) ([]model.Shared, error) {
	out := []model.Shared{}
	for _, kind := range kinds {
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
			switch kind {
			case model.SharedPatterns:
				l.Patterns, err = bodies[model.PatternSet]([]sharedRow{r})
			case model.SharedSelectors:
				l.Selectors, err = bodies[model.SelectorSet]([]sharedRow{r})
			default:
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

// DeleteShared removes something that no job or shared extractor uses.
func (s *Store) DeleteShared(ctx context.Context, kind, name string) error {
	t, ok := tables[kind]
	if !ok {
		return model.Invalid("%q should be patterns, selectors or extractor", kind)
	}
	return s.db.WithContext(ctx).Transaction(func(tx *gorm.DB) error {
		var jobs int64
		if err := tx.Table(t.links).Where(t.column+" = ?", name).Count(&jobs).Error; err != nil {
			return err
		}
		if jobs > 0 {
			return model.Errorf(model.KindConflict, "%s %q is used by %d jobs", kind, name, jobs)
		}
		if kind != model.SharedPatterns {
			var rows []sharedRow
			if err := tx.Table("extractor").Find(&rows).Error; err != nil {
				return err
			}
			all, err := bodies[model.Extractor](rows)
			if err != nil {
				return err
			}
			if i := slices.IndexFunc(all, func(e model.Extractor) bool {
				if kind == model.SharedSelectors {
					return slices.Contains(e.Uses(), name)
				}
				return e.Extends == name && e.Name != name
			}); i >= 0 {
				return model.Errorf(model.KindConflict, "extractor %q uses %s %q", all[i].Name, kind, name)
			}
		}
		res := tx.Table(t.table).Where("name = ?", name).Delete(&sharedRow{})
		if res.Error == nil && res.RowsAffected == 0 {
			return model.Errorf(model.KindNotFound, "there is no shared %s %q", kind, name)
		}
		return res.Error
	})
}

// verifyUsers checks the jobs that use something that has changed. Of jobs that
// extract alike it checks one.
func verifyUsers(tx, which *gorm.DB) error {
	seen := map[string]bool{}
	for after := ""; ; {
		var rows []jobRow
		if err := tx.Select("name", "spec").Where("name > ?", after).Where(which).
			Order("name").Limit(500).Find(&rows).Error; err != nil {
			return err
		}
		for _, r := range rows {
			after = r.Name
			var spec model.Spec
			if err := json.Unmarshal([]byte(r.Spec), &spec); err != nil {
				return err
			}
			alike := []any{spec.Extractors}
			for _, x := range spec.Rules {
				alike = append(alike, x.Takes())
			}
			key, err := json.Marshal(alike)
			if err != nil {
				return err
			}
			if seen[string(key)] {
				continue
			}
			seen[string(key)] = true
			if err := verify(tx, spec); err != nil {
				return model.Errorf(model.KindConflict, "job %q uses this, and could not run with it: %s", r.Name, model.AsError(err).Message)
			}
		}
		if len(rows) < 500 {
			return nil
		}
	}
}
