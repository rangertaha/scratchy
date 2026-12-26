package store

import (
	"context"
	"slices"
	"strings"

	"gorm.io/gorm"

	"github.com/rangertaha/scratchy/internal/model"
	"github.com/rangertaha/scratchy/internal/standards"
)

// Kinds of what jobs share.
const (
	kindPatterns  = model.SharedPatterns
	kindSelectors = model.SharedSelectors
	kindExtractor = model.SharedExtractor
)

// kinds of what jobs share are in the order in which they build on each other.
var kinds = []string{kindPatterns, kindSelectors, kindExtractor}

// sharedTables are where a kind is kept, and its links to jobs.
var sharedTables = map[string]struct{ table, links, column string }{
	kindPatterns:  {"pattern", "patterns", "pattern_id"},
	kindSelectors: {"selector", "selectors", "selector_id"},
	kindExtractor: {"extractor", "extractors", "extractor_id"},
}

// link notes which shared parts a saved job uses, after its own extractors. Those of the
// standards are in the program, and need no link.
func link(tx *gorm.DB, id uint64, spec *model.Spec) error {
	patterns, selectors, extractors := spec.Uses()
	for i, names := range [][]string{patterns, selectors, extractors} {
		t := sharedTables[kinds[i]]
		if kinds[i] != kindExtractor {
			if err := tx.Table(t.links).Where("job_id = ?", id).Delete(nil).Error; err != nil {
				return err
			}
		}
		if len(names) == 0 {
			continue
		}
		var there []uint64
		if err := tx.Table(t.table).Where("name IN ?", names).Order("id").Pluck("id", &there).Error; err != nil {
			return err
		}
		for _, n := range there {
			if err := tx.Table(t.links).Create(map[string]any{"job_id": id, t.column: n, "weight": 1}).Error; err != nil {
				return err
			}
		}
	}
	return nil
}

// sharedExtractors leaves out those of the jobs' own.
func sharedExtractors(db *gorm.DB) *gorm.DB { return db.Where("name NOT LIKE '%/%'") }

func (r Pattern) set() model.PatternSet {
	return model.PatternSet{Name: r.Name, Description: r.Description, Match: r.Match}
}

func (r Selector) set() model.SelectorSet {
	return model.SelectorSet{Name: r.Name, Description: r.Description, Selectors: r.Steps}
}

// Library returns the part of the library that a spec uses.
func (s *Store) Library(ctx context.Context, spec *model.Spec) (l model.Library, err error) {
	patterns, selectors, want := spec.Uses()
	db := s.db.WithContext(ctx)
	if len(patterns) > 0 {
		var rows []Pattern
		if err := db.Where("name IN ?", patterns).Find(&rows).Error; err != nil {
			return l, err
		}
		for _, r := range rows {
			l.Patterns = append(l.Patterns, r.set())
		}
	}
	asked := map[string]bool{}
	for len(want) > 0 { // those found may extend others
		var rows []Extractor
		if err := sharedExtractors(db).Where("name IN ?", want).Find(&rows).Error; err != nil {
			return l, err
		}
		for _, n := range want {
			asked[n] = true
		}
		want = nil
		for _, r := range rows {
			e := r.extractor()
			selectors = append(selectors, e.Uses()...)
			if e.Extends != "" && !asked[e.Extends] {
				want = append(want, e.Extends)
			}
			l.Extractors = append(l.Extractors, e)
		}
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
		var rows []Selector
		if err := db.Where("name IN ?", selectors).Find(&rows).Error; err != nil {
			return l, err
		}
		for _, r := range rows {
			l.Selectors = append(l.Selectors, r.set())
		}
	}
	names := spec.ItemTypes()
	for _, e := range l.Extractors {
		names = append(names, e.ItemType)
	}
	if len(names) > 0 {
		var rows []ItemType
		if err := db.Omit("vector").Where("name IN ?", names).Order("name").Find(&rows).Error; err != nil {
			return l, err
		}
		for _, r := range rows {
			l.Types = append(l.Types, r.itemType())
		}
	}
	return l, nil
}

// SaveLibrary adds to the library, over what has the same names.
func (s *Store) SaveLibrary(ctx context.Context, l model.Library) error {
	return s.db.WithContext(ctx).Transaction(func(tx *gorm.DB) error {
		var sets, extractors []string
		for _, p := range l.Patterns {
			if err := saveShared(tx, p.Name, p, ""); err != nil {
				return err
			}
		}
		for _, x := range l.Selectors {
			if err := saveShared(tx, x.Name, x, ""); err != nil {
				return err
			}
			sets = append(sets, x.Name)
		}
		for _, e := range l.Extractors {
			if err := saveShared(tx, e.Name, e, ""); err != nil {
				return err
			}
			extractors = append(extractors, e.Name)
		}
		return verifyUsers(tx, tx.Where("id IN (?)", tx.Model(&Selectors{}).Select("job_id").Where("selector_id IN (?)", tx.Model(&Selector{}).Select("id").Where("name IN ?", sets))).
			Or("id IN (?)", usersOf(tx, extractors)))
	})
}

// usersOf selects the jobs that use shared extractors.
func usersOf(tx *gorm.DB, names []string) *gorm.DB {
	return tx.Model(&Extractors{}).Select("job_id").Where("extractor_id IN (?)", tx.Model(&Extractor{}).Select("id").Where("name IN ?", names))
}

// saveShared saves a part, if it is another.
func saveShared(tx *gorm.DB, name string, v any, by string) error {
	find := func(row any) error { return tx.Where("name = ?", name).Limit(1).Find(row).Error }
	same := func(id uint64, old any) bool { return id > 0 && written(lean(old)) == written(lean(v)) }
	switch v := v.(type) {
	case model.PatternSet:
		var r Pattern
		if err := find(&r); err != nil || same(r.ID, r.set()) {
			return err
		}
		r.Name, r.Revision, r.By, r.Description, r.Match = name, r.Revision+1, opt(by), v.Description, v.Match
		return tx.Save(&r).Error
	case model.SelectorSet:
		var r Selector
		if err := find(&r); err != nil || same(r.ID, r.set()) {
			return err
		}
		r.Name, r.Revision, r.By, r.Description, r.Steps = name, r.Revision+1, opt(by), v.Description, v.Selectors
		return tx.Save(&r).Error
	case model.Extractor:
		var r Extractor
		if err := find(&r); err != nil || same(r.ID, r.extractor()) {
			return err
		}
		r.Name, r.Revision, r.By = name, r.Revision+1, opt(by)
		r.fill(v)
		return tx.Save(&r).Error
	}
	return nil
}

// Shared lists the library.
func (s *Store) Shared(ctx context.Context) ([]model.Shared, error) {
	db := s.db.WithContext(ctx)
	out := []model.Shared{}
	add := func(kind string, id uint64, revision, updated int64, name string, l model.Library) error {
		x := model.Shared{Kind: kind, Name: name, Revision: revision, Updated: when(updated), Source: string(l.Encode())}
		t := sharedTables[kind]
		err := db.Table(t.links).Where(t.column+" = ?", id).Count(&x.Jobs).Error
		out = append(out, x)
		return err
	}
	var patterns []Pattern
	var selectors []Selector
	var extractors []Extractor
	for _, err := range []error{
		db.Order("name").Find(&patterns).Error,
		db.Order("name").Find(&selectors).Error,
		sharedExtractors(db).Order("name").Find(&extractors).Error,
	} {
		if err != nil {
			return nil, err
		}
	}
	for _, r := range patterns {
		if err := add(kindPatterns, r.ID, r.Revision, r.Updated, r.Name, model.Library{Patterns: []model.PatternSet{r.set()}}); err != nil {
			return nil, err
		}
	}
	for _, r := range selectors {
		if err := add(kindSelectors, r.ID, r.Revision, r.Updated, r.Name, model.Library{Selectors: []model.SelectorSet{r.set()}}); err != nil {
			return nil, err
		}
	}
	for _, r := range extractors {
		if err := add(kindExtractor, r.ID, r.Revision, r.Updated, r.Name, model.Library{Extractors: []model.Extractor{r.extractor()}}); err != nil {
			return nil, err
		}
	}
	return out, nil
}

// DeleteShared removes something that no job or shared extractor uses.
func (s *Store) DeleteShared(ctx context.Context, kind, name string) error {
	t, ok := sharedTables[kind]
	if !ok {
		return model.Invalid("%q should be patterns, selectors or extractor", kind)
	}
	missing := model.Errorf(model.KindNotFound, "there is no shared %s %q", kind, name)
	if strings.Contains(name, "/") {
		return missing
	}
	return s.db.WithContext(ctx).Transaction(func(tx *gorm.DB) error {
		var jobs int64
		if err := tx.Table(t.links).Where(t.column+" IN (?)", tx.Table(t.table).Select("id").Where("name = ?", name)).Count(&jobs).Error; err != nil {
			return err
		}
		if jobs > 0 {
			return model.Errorf(model.KindConflict, "%s %q is used by %d jobs", kind, name, jobs)
		}
		if kind != kindPatterns {
			var rows []Extractor
			if err := sharedExtractors(tx).Find(&rows).Error; err != nil {
				return err
			}
			if i := slices.IndexFunc(rows, func(r Extractor) bool {
				e := r.extractor()
				if kind == kindSelectors {
					return slices.Contains(e.Uses(), name)
				}
				return e.Extends == name && e.Name != name
			}); i >= 0 {
				return model.Errorf(model.KindConflict, "extractor %q uses %s %q", rows[i].Name, kind, name)
			}
		}
		var ids []uint64
		if err := tx.Table(t.table).Where("name = ?", name).Pluck("id", &ids).Error; err != nil {
			return err
		}
		if len(ids) > 0 && kind == kindExtractor {
			if err := remember(tx, kind, name, ids[0]); err != nil {
				return err
			}
		}
		res := tx.Table(t.table).Where("name = ?", name).Delete(nil)
		if res.Error == nil && res.RowsAffected == 0 {
			return missing
		}
		return res.Error
	})
}

// verifyUsers checks the jobs that use something that has changed. Of jobs that
// extract alike it checks one.
func verifyUsers(tx, which *gorm.DB) error {
	seen := map[string]bool{}
	for after := uint64(0); ; {
		var rows []Job
		if err := tx.Where("id > ?", after).Where(which).Order("id").Limit(500).Find(&rows).Error; err != nil {
			return err
		}
		specs, err := specsOf(tx, rows)
		if err != nil {
			return err
		}
		for _, spec := range specs {
			alike := []any{spec.Extractors}
			for _, x := range spec.Rules {
				alike = append(alike, x.Takes())
			}
			key := written(alike)
			if seen[key] {
				continue
			}
			seen[key] = true
			if err := verify(tx, spec); err != nil {
				return model.Errorf(model.KindConflict, "job %q uses this, and could not run with it: %s", spec.Name, model.AsError(err).Message)
			}
		}
		if len(rows) < 500 {
			return nil
		}
		after = rows[len(rows)-1].ID
	}
}
