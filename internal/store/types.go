package store

import (
	"cmp"
	"context"
	"encoding/json"
	"errors"
	"slices"
	"strings"
	"time"

	"gorm.io/gorm"
	"gorm.io/gorm/clause"

	"github.com/rangertaha/scratchy/internal/embed"
	"github.com/rangertaha/scratchy/internal/extract"
	"github.com/rangertaha/scratchy/internal/model"
	"github.com/rangertaha/scratchy/internal/standards"
)

// itemTypeRow is a kind of item. Its vector is of what is written about it and
// its latest items.
type itemTypeRow struct {
	Name     string `gorm:"primaryKey"`
	Revision int64
	Created  int64
	Updated  int64
	By       *string
	Body     string
	Vector   []byte
	// Embedding is the model, and Upto the last item the vector knows of.
	Embedding string `gorm:"not null;default:''"`
	Upto      uint64 `gorm:"not null;default:0"`
}

func (itemTypeRow) TableName() string { return "item_type" }

// firstTypes adds the types that come with scratchy. One that was deleted does
// not come back: each is added once, when it is new.
func firstTypes(db *gorm.DB) error {
	const name = "types"
	list, err := model.FirstTypes()
	if err != nil {
		return err
	}
	return db.Transaction(func(tx *gorm.DB) error {
		var given settingRow
		if err := tx.Where("name = ?", name).Limit(1).Find(&given).Error; err != nil {
			return err
		}
		had := strings.Fields(given.Value)
		if given.Name == "" {
			var n int64
			if err := tx.Model(&itemTypeRow{}).Count(&n).Error; err != nil {
				return err
			}
			if n > 0 { // from before this was written down
				had = []string{"article", "asset", "price", "profile"}
			}
		}
		now, all := time.Now().UnixMicro(), slices.Clone(had)
		for _, t := range list {
			if slices.Contains(had, t.Name) {
				continue
			}
			all = append(all, t.Name)
			if err := tx.Clauses(clause.OnConflict{DoNothing: true}).Create(&itemTypeRow{Name: t.Name, Revision: 1, Created: now, Updated: now, Body: written(t, true)}).Error; err != nil {
				return err
			}
		}
		if len(all) == len(had) && given.Name != "" {
			return nil
		}
		return tx.Clauses(clause.OnConflict{UpdateAll: true}).Create(&settingRow{name, strings.Join(all, " ")}).Error
	})
}

// fromType is the author of the extractors that are made from types.
const fromType = "type"

// extractorOf makes the extractor that jobs share for a type, and again when the
// type changes. One that somebody has changed is left as it is.
func extractorOf(tx *gorm.DB, t model.ItemType) error {
	e, ok, err := standards.All().For(t)
	if err != nil || !ok {
		return err
	}
	var old sharedRow
	if err := tx.Table("extractor").Where("name = ?", t.Name).Limit(1).Find(&old).Error; err != nil {
		return err
	}
	if old.Name != "" && (old.By == nil || *old.By != fromType) {
		return nil
	}
	if err := saveShared(tx, model.SharedExtractor, t.Name, e); err != nil {
		return err
	}
	return tx.Table("extractor").Where("name = ?", t.Name).Updates(map[string]any{"by": fromType}).Error
}

// firstExtractors makes an extractor for each type there is, once, so that one
// that was deleted stays away. Those made before follow what scratchy knows now.
func firstExtractors(db *gorm.DB) error {
	const name = "extractors"
	return db.Transaction(func(tx *gorm.DB) error {
		var made settingRow
		if err := tx.Where("name = ?", name).Limit(1).Find(&made).Error; err != nil {
			return err
		}
		had := strings.Fields(made.Value)
		list, _, err := types(tx)
		if err != nil {
			return err
		}
		var there []string
		if err := tx.Table("extractor").Pluck("name", &there).Error; err != nil {
			return err
		}
		all := slices.Clone(had)
		for _, t := range list {
			if !slices.Contains(had, t.Name) {
				all = append(all, t.Name)
			} else if !slices.Contains(there, t.Name) {
				continue
			}
			if err := extractorOf(tx, t); err != nil {
				return err
			}
		}
		if len(all) == len(had) {
			return nil
		}
		return tx.Clauses(clause.OnConflict{UpdateAll: true}).Create(&settingRow{name, strings.Join(all, " ")}).Error
	})
}

// types returns the types and a number that grows whenever one changes.
func types(db *gorm.DB) (out []model.ItemType, version int64, err error) {
	var rows []itemTypeRow
	if err := db.Select("name", "updated", "body").Order("name").Find(&rows).Error; err != nil {
		return nil, 0, err
	}
	for _, r := range rows {
		var t model.ItemType
		if err := json.Unmarshal([]byte(r.Body), &t); err != nil {
			return nil, 0, err
		}
		out = append(out, t)
		version = max(version, r.Updated)
	}
	return out, version, nil
}

// Types lists the types with how many items each has.
func (s *Store) Types(ctx context.Context) ([]model.SavedType, error) {
	db := s.db.WithContext(ctx)
	var rows []itemTypeRow
	if err := db.Omit("vector").Order("name").Find(&rows).Error; err != nil {
		return nil, err
	}
	var counts []struct {
		Type     string
		N, Wrong int64
	}
	if err := db.Model(&itemRow{}).Select("type, count(*) AS n, sum(CASE WHEN problems <> '' THEN 1 ELSE 0 END) AS wrong").
		Where("type <> ''").Group("type").Scan(&counts).Error; err != nil {
		return nil, err
	}
	out := make([]model.SavedType, len(rows))
	for i, r := range rows {
		out[i].Revision = r.Revision
		if err := json.Unmarshal([]byte(r.Body), &out[i].ItemType); err != nil {
			return nil, err
		}
		for _, c := range counts {
			if c.Type == r.Name {
				out[i].Items, out[i].Problems = c.N, c.Wrong
			}
		}
	}
	return out, nil
}

// SaveTypes adds types or changes them. Items are then looked at again.
func (s *Store) SaveTypes(ctx context.Context, list []model.ItemType, by string) error {
	list = slices.SortedFunc(slices.Values(list), func(a, b model.ItemType) int { return cmp.Compare(a.Name, b.Name) })
	return s.db.WithContext(ctx).Transaction(func(tx *gorm.DB) error {
		var changed []string
		for _, t := range list {
			var old itemTypeRow
			err := tx.Where("name = ?", t.Name).Take(&old).Error
			if err != nil && !errors.Is(err, gorm.ErrRecordNotFound) {
				return err
			}
			body := written(t, true)
			if old.Body == body {
				continue
			}
			changed = append(changed, t.Name)
			now := time.Now().UnixMicro()
			if err := tx.Save(&itemTypeRow{Name: t.Name, Revision: old.Revision + 1, Created: cmp.Or(old.Created, now), Updated: now, By: opt(by), Body: body}).Error; err != nil {
				return err
			}
			if err := tx.Create(&revisionRow{Kind: "type", Subject: t.Name, Revision: old.Revision + 1, Body: body, Created: now, By: opt(by)}).Error; err != nil {
				return err
			}
		}
		for _, t := range list {
			if slices.Contains(changed, t.Name) {
				if err := extractorOf(tx, t); err != nil {
					return err
				}
			}
		}
		return verifyTyped(tx, changed)
	})
}

// DeleteType removes a type. Its items stay, and get another if one fits.
func (s *Store) DeleteType(ctx context.Context, name string) error {
	return s.db.WithContext(ctx).Transaction(func(tx *gorm.DB) error {
		r := tx.Where("name = ?", name).Delete(&itemTypeRow{})
		if r.Error != nil {
			return r.Error
		}
		if r.RowsAffected == 0 {
			return model.Errorf(model.KindNotFound, "no type %q; scratchy types lists them", name)
		}
		// The extractor made from it goes too, unless a job uses it.
		if err := tx.Table("extractor").Where(map[string]any{"name": name, "by": fromType}).Delete(&sharedRow{}).Error; err != nil {
			return err
		}
		if err := verifyTyped(tx, []string{name}); err != nil {
			return err
		}
		return errors.Join(
			tx.Where("kind = 'type' AND subject = ?", name).Delete(&revisionRow{}).Error,
			tx.Model(&itemRow{}).Where("type = ?", name).Updates(map[string]any{"type": "", "problems": "", "typed": 0}).Error,
		)
	})
}

// ClassifyItems gives up to limit items that are new, or older than the latest
// change of a type, their type, and notes what is wrong with them. It returns
// how many there were.
func (s *Store) ClassifyItems(ctx context.Context, limit int) (int, error) {
	db := s.db.WithContext(ctx)
	kinds, version, err := types(db)
	if err != nil || version == 0 {
		return 0, err
	}
	var rows []itemRow
	if err := db.Select("seq", "job", "item", "data", "reviewed").Where("typed < ?", version).Limit(limit).Find(&rows).Error; err != nil {
		return 0, err
	}
	declared := map[string]string{} // by run and extractor
	for _, r := range rows {
		k := r.Job + "\n" + r.Item
		if _, ok := declared[k]; ok {
			continue
		}
		declared[k] = ""
		spec, err := specOfRun(db, r.Job)
		if err != nil {
			return 0, err
		}
		for _, e := range spec.Extractors {
			if e.Name == r.Item {
				declared[k] = e.ItemType
			}
		}
	}
	return len(rows), db.Transaction(func(tx *gorm.DB) error {
		for _, r := range rows {
			var values map[string]any
			if err := json.Unmarshal([]byte(r.Data), &values); err != nil {
				return err
			}
			set := map[string]any{"type": "", "problems": "", "typed": version}
			if t, ok := extract.Classify(kinds, declared[r.Job+"\n"+r.Item], r.Item, values); ok {
				set["type"], set["problems"] = t.Name, strings.Join(extract.Problems(t, values), "; ")
			}
			// One that was corrected meanwhile is looked at again.
			if err := tx.Model(&itemRow{}).Where("seq = ? AND reviewed = ?", r.Seq, r.Reviewed).Updates(set).Error; err != nil {
				return err
			}
		}
		return nil
	})
}

func specOfRun(db *gorm.DB, run string) (model.Spec, error) {
	var r runRow
	err := db.Select("data").Where("id = ?", run).Take(&r).Error
	if errors.Is(err, gorm.ErrRecordNotFound) || (err == nil && r.Data == "") {
		return model.Spec{}, nil
	}
	if err != nil {
		return model.Spec{}, err
	}
	var j model.Job
	err = json.Unmarshal([]byte(r.Data), &j)
	return j.Spec, err
}

// TypesToEmbed lists the types that have new items, or no vector of the model.
func (s *Store) TypesToEmbed(ctx context.Context, name string) ([]model.Unembedded, error) {
	db := s.db.WithContext(ctx)
	var rows []itemTypeRow
	if err := db.Omit("vector").Find(&rows).Error; err != nil {
		return nil, err
	}
	var out []model.Unembedded
	for _, r := range rows {
		var latest []uint64
		if err := typical(db, r.Name, name).Limit(1).Pluck("seq", &latest).Error; err != nil {
			return nil, err
		}
		if r.Embedding == name && r.Upto == slices.Max(append(latest, 0)) {
			continue
		}
		var t model.ItemType
		if err := json.Unmarshal([]byte(r.Body), &t); err != nil {
			return nil, err
		}
		out = append(out, model.Unembedded{Name: r.Name, Version: r.Revision, Text: t.Text()})
	}
	return out, nil
}

// typical finds the items that count for a type's vector, the latest first.
func typical(db *gorm.DB, of, name string) *gorm.DB {
	return db.Model(&itemRow{}).Where("type = ? AND embedding = ? AND vector IS NOT NULL AND status <> ?", of, name, model.Bad).Order("seq DESC")
}

// SetTypeVectors stores the vectors of types, given those of their texts.
func (s *Store) SetTypeVectors(ctx context.Context, name string, rows []model.Unembedded, seeds [][]float32) error {
	db := s.db.WithContext(ctx)
	for i, r := range rows {
		var items []itemRow
		if err := typical(db, r.Name, name).Select("seq", "vector").Limit(500).Find(&items).Error; err != nil {
			return err
		}
		upto := uint64(0)
		var vectors [][]float32
		for _, x := range items {
			upto = max(upto, x.Seq)
			vectors = append(vectors, unblob(x.Vector))
		}
		if err := db.Model(&itemTypeRow{}).Where("name = ? AND revision = ?", r.Name, r.Version).
			Updates(map[string]any{"vector": blob(embed.Blend(seeds[i], vectors)), "embedding": name, "upto": upto}).Error; err != nil {
			return err
		}
	}
	return nil
}

// Type returns one type.
func (s *Store) Type(ctx context.Context, name string) (model.ItemType, error) {
	t, ok, err := typeOf(s.db.WithContext(ctx), itemRow{Type: name})
	if err == nil && !ok {
		err = model.Errorf(model.KindNotFound, "no type %q; scratchy types lists them", name)
	}
	return t, err
}

// verifyTyped refuses a change of types that the extractors of saved jobs, or
// shared ones, could not work with.
func verifyTyped(tx *gorm.DB, names []string) error {
	jobs, shared := tx.Where("1 = 0"), tx.Where("1 = 0")
	for _, n := range names {
		like := "%\"item_type\":\"" + strings.ReplaceAll(n, "_", "\\_") + "\"%"
		jobs = jobs.Or("spec LIKE ? ESCAPE '\\'", like)
		shared = shared.Or("body LIKE ? ESCAPE '\\'", like)
	}
	var rows []sharedRow
	if err := tx.Table("extractor").Where(shared).Find(&rows).Error; err != nil {
		return err
	}
	extractors, err := bodies[model.Extractor](rows)
	if err != nil {
		return err
	}
	users := slices.Clone(names) // the extractors made from the types
	for _, e := range extractors {
		users = append(users, e.Name)
		if err := extract.CheckLibrary(model.Library{Extractors: []model.Extractor{e}}, libraryOf(tx)); err != nil {
			return model.Errorf(model.KindConflict, "the shared extractor %q could not work with this: %s", e.Name, model.AsError(err).Message)
		}
	}
	return verifyUsers(tx, jobs.Or("id IN (?)", tx.Model(&jobExtractorRow{}).Select("job").Where("extractor IN ?", users)))
}
