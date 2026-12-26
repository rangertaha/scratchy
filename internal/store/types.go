package store

import (
	"cmp"
	"context"
	"slices"
	"time"

	"gorm.io/gorm"

	"github.com/rangertaha/scratchy/internal/extract"
	"github.com/rangertaha/scratchy/internal/model"
	"github.com/rangertaha/scratchy/internal/standards"
)

func (r ItemType) itemType() model.ItemType {
	return model.ItemType{Name: r.Name, Title: r.Title, Description: r.Description, Standard: r.Standard, Declared: r.Declared, Props: r.Props}
}

func (r *ItemType) fill(t model.ItemType) {
	r.Name, r.Title, r.Description, r.Standard, r.Declared, r.Props = t.Name, t.Title, t.Description, t.Standard, t.Declared, t.Props
}

func noType(name string) error {
	return model.Errorf(model.KindNotFound, "no type %q; scratchy types lists them", name)
}

// deleted lists the names of what was deleted from a table. What comes with scratchy is
// added once, so that it stays away then.
func deleted(tx *gorm.DB, table string) (names []string, err error) {
	err = tx.Model(&Correction{}).Where(map[string]any{"table": table, "field": "name", "current": ""}).Pluck("previous", &names).Error
	return names, err
}

// remember writes down that something was deleted.
func remember(tx *gorm.DB, table, name string, id uint64) error {
	c := Correction{Table: table, Field: "name", Previous: name}
	return tx.Where(map[string]any{"table": table, "field": "name", "previous": name, "current": ""}).Attrs(Correction{Row: id, Weight: 1}).FirstOrCreate(&c).Error
}

// firstTypes adds the types that come with scratchy.
func firstTypes(db *gorm.DB) error {
	list, err := model.FirstTypes()
	if err != nil {
		return err
	}
	return db.Transaction(func(tx *gorm.DB) error {
		if err := lockTypes(tx); err != nil {
			return err
		}
		had, err := deleted(tx, "item_type")
		if err != nil {
			return err
		}
		var there []string
		if err := tx.Model(&ItemType{}).Pluck("name", &there).Error; err != nil {
			return err
		}
		had = append(had, there...)
		for _, t := range list {
			if slices.Contains(had, t.Name) {
				continue
			}
			if _, err := putType(tx, t); err != nil {
				return err
			}
		}
		return nil
	})
}

// putType saves a type, if it is another.
func putType(tx *gorm.DB, t model.ItemType) (changed bool, err error) {
	var r ItemType
	if err := tx.Omit("vector").Where("name = ?", t.Name).Limit(1).Find(&r).Error; err != nil {
		return false, err
	}
	if r.ID > 0 && written(r.itemType()) == written(t) {
		return false, nil
	}
	r.fill(t)
	r.Revision++
	r.Vector = nil
	return true, tx.Save(&r).Error
}

// lockTypes has two changes of the types wait for each other. In SQLite there is one writer at a time anyway.
func lockTypes(tx *gorm.DB) error {
	if tx.Name() != "postgres" {
		return nil
	}
	return tx.Exec("SELECT pg_advisory_xact_lock(7410)").Error
}

// fromType is the author of the extractors that are made from types.
const fromType = "type"

// extractorOf makes the extractor that jobs share for a type, and again when the
// type changes. One that somebody has changed is left as it is.
func extractorOf(tx *gorm.DB, t model.ItemType) error {
	e, ok, err := standards.All().For(t)
	if err != nil {
		return err
	}
	var old Extractor
	if err := tx.Select("id", "by").Where("name = ?", t.Name).Limit(1).Find(&old).Error; err != nil {
		return err
	}
	if old.ID > 0 && text(old.By) != fromType {
		return nil
	}
	if !ok { // there is a built-in one, which that of an earlier version would hide
		if old.ID == 0 {
			return nil
		}
		if err := tx.Where("extractor_id = ?", old.ID).Delete(&Extractors{}).Error; err != nil {
			return err
		}
		return tx.Delete(&Extractor{}, old.ID).Error
	}
	return saveShared(tx, t.Name, e, fromType)
}

// firstExtractors makes an extractor for each type there is, once. Those made before
// follow what scratchy knows now.
func firstExtractors(db *gorm.DB) error {
	return db.Transaction(func(tx *gorm.DB) error {
		gone, err := deleted(tx, "extractor")
		if err != nil {
			return err
		}
		list, err := types(tx)
		if err != nil {
			return err
		}
		var there []string
		if err := sharedExtractors(tx.Model(&Extractor{})).Pluck("name", &there).Error; err != nil {
			return err
		}
		for _, t := range list {
			if slices.Contains(gone, t.Name) && !slices.Contains(there, t.Name) {
				continue
			}
			if err := extractorOf(tx, t); err != nil {
				return err
			}
		}
		return nil
	})
}

// types returns the types there are.
func types(db *gorm.DB) ([]model.ItemType, error) {
	var rows []ItemType
	if err := db.Omit("vector").Order("name").Find(&rows).Error; err != nil {
		return nil, err
	}
	out := make([]model.ItemType, len(rows))
	for i, r := range rows {
		out[i] = r.itemType()
	}
	return out, nil
}

// Types lists the types.
func (s *Store) Types(ctx context.Context) ([]model.SavedType, error) {
	db := s.db.WithContext(ctx)
	var rows []ItemType
	if err := db.Omit("vector").Order("name").Find(&rows).Error; err != nil {
		return nil, err
	}
	out := make([]model.SavedType, len(rows))
	for i, r := range rows {
		out[i].ItemType, out[i].Revision = r.itemType(), r.Revision
	}
	return out, nil
}

// SaveTypes adds types or changes them. Items that come later go by them.
func (s *Store) SaveTypes(ctx context.Context, list []model.ItemType, by string) error {
	list = slices.SortedFunc(slices.Values(list), func(a, b model.ItemType) int { return cmp.Compare(a.Name, b.Name) })
	return s.db.WithContext(ctx).Transaction(func(tx *gorm.DB) error {
		if err := lockTypes(tx); err != nil {
			return err
		}
		var changed []string
		for _, t := range list {
			ok, err := putType(tx, t)
			if err != nil {
				return err
			}
			if !ok {
				continue
			}
			changed = append(changed, t.Name)
			if err := extractorOf(tx, t); err != nil {
				return err
			}
		}
		if len(changed) == 0 {
			return nil
		}
		return verifyTyped(tx, changed, usersOf(tx, changed))
	})
}

// DeleteType removes a type. Its items stay as they are.
func (s *Store) DeleteType(ctx context.Context, name string) error {
	return s.db.WithContext(ctx).Transaction(func(tx *gorm.DB) error {
		if err := lockTypes(tx); err != nil {
			return err
		}
		var r ItemType
		if err := tx.Omit("vector").Where("name = ?", name).Take(&r).Error; err != nil {
			if missing(err) {
				err = noType(name)
			}
			return err
		}
		var users []uint64 // before their links go
		if err := usersOf(tx, []string{name}).Pluck("job_id", &users).Error; err != nil {
			return err
		}
		// The extractor made from it goes too, and those who use it are asked.
		for _, err := range []error{
			remember(tx, "item_type", name, r.ID),
			tx.Delete(&ItemType{ID: r.ID}).Error,
			tx.Where(map[string]any{"name": name, "by": fromType}).Delete(&Extractor{}).Error,
		} {
			if err != nil {
				return err
			}
		}
		return verifyTyped(tx, []string{name}, users)
	})
}

// staleTypes has the vectors of types made again, in order as mark does.
func staleTypes(tx *gorm.DB, names []string) error {
	for _, n := range sorted(names) {
		if err := tx.Model(&ItemType{}).Where("name = ?", n).UpdateColumns(map[string]any{"vector": nil, "updated": time.Now().UnixNano()}).Error; err != nil {
			return err
		}
	}
	return nil
}

// TypesToEmbed lists the types that wait for a vector.
func (s *Store) TypesToEmbed(ctx context.Context) ([]model.Unembedded, error) {
	var rows []ItemType
	if err := s.db.WithContext(ctx).Omit("vector").Where("vector IS NULL").Order("name").Find(&rows).Error; err != nil {
		return nil, err
	}
	out := make([]model.Unembedded, len(rows))
	for i, r := range rows {
		out[i] = model.Unembedded{Seq: r.ID, Name: r.Name, Version: r.Updated, Text: r.itemType().Text()}
	}
	return out, nil
}

// SetTypeVectors stores the vectors of types.
func (s *Store) SetTypeVectors(ctx context.Context, rows []model.Unembedded, vectors [][]float32) error {
	return renew(s.db.WithContext(ctx).Model(&ItemType{}), rows, vectors)
}

// Type returns one type.
func (s *Store) Type(ctx context.Context, name string) (model.ItemType, error) {
	var r ItemType
	err := s.db.WithContext(ctx).Omit("vector").Where("name = ?", name).Take(&r).Error
	if missing(err) {
		err = noType(name)
	}
	return r.itemType(), err
}

// verifyTyped refuses a change of types that the extractors of saved jobs, or
// shared ones, could not work with. users are jobs to look at besides.
func verifyTyped(tx *gorm.DB, names []string, users any) error {
	var rows []Extractor
	if err := sharedExtractors(tx).Where("item_type IN ?", names).Find(&rows).Error; err != nil {
		return err
	}
	for _, r := range rows {
		if err := extract.CheckLibrary(model.Library{Extractors: []model.Extractor{r.extractor()}}, libraryOf(tx)); err != nil {
			return model.Errorf(model.KindConflict, "the shared extractor %q could not work with this: %s", r.Name, model.AsError(err).Message)
		}
	}
	return verifyUsers(tx, tx.Where("id IN (?)", tx.Model(&Extractors{}).Select("job_id").
		Where("extractor_id IN (?)", tx.Model(&Extractor{}).Select("id").Where("item_type IN ?", names))).Or("id IN (?)", users))
}
