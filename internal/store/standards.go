package store

import (
	"context"
	"encoding/json"
	"strings"

	"gorm.io/gorm"
	"gorm.io/gorm/clause"

	"github.com/rangertaha/scratchy/internal/model"
	"github.com/rangertaha/scratchy/internal/standards"
)

// The vocabularies in which pages describe themselves: each standard, its types,
// which types they build on, its props and which types have them.
type standardRow struct {
	Name  string `gorm:"primaryKey;size:32"`
	Title string `gorm:"not null"`
	URL   string `gorm:"not null"`
	How   string `gorm:"not null"`
}

func (standardRow) TableName() string { return "standard" }

type standardTypeRow struct {
	Standard    string `gorm:"primaryKey;size:32"`
	Name        string `gorm:"primaryKey;size:128"`
	Description string `gorm:"not null;default:''"`
}

func (standardTypeRow) TableName() string { return "standard_type" }

type standardParentRow struct {
	Standard string `gorm:"primaryKey;size:32"`
	Type     string `gorm:"primaryKey;size:128"`
	Parent   string `gorm:"primaryKey;size:128;index"`
}

func (standardParentRow) TableName() string { return "standard_type_parent" }

type standardPropRow struct {
	Standard    string `gorm:"primaryKey;size:32"`
	Name        string `gorm:"primaryKey;size:128"`
	Description string `gorm:"not null;default:''"`
	// Kinds are the kinds of value it has, in JSON.
	Kinds string `gorm:"not null;default:'[]'"`
	Many  bool   `gorm:"not null;default:false"`
}

func (standardPropRow) TableName() string { return "standard_prop" }

type standardTypePropRow struct {
	Standard string `gorm:"primaryKey;size:32"`
	Type     string `gorm:"primaryKey;size:128"`
	Prop     string `gorm:"primaryKey;size:128;index"`
}

func (standardTypePropRow) TableName() string { return "standard_type_prop" }

// firstStandards fills the tables of the standards, and again when they change.
func firstStandards(db *gorm.DB) error {
	const name = "standards"
	all := standards.All()
	var have settingRow
	if err := db.Where("name = ?", name).Limit(1).Find(&have).Error; err != nil || have.Value == all.Version {
		return err
	}
	return db.Transaction(func(tx *gorm.DB) error {
		var stds []standardRow
		for _, s := range all.Standards {
			stds = append(stds, standardRow{s.Name, s.Title, s.URL, s.How})
		}
		var types []standardTypeRow
		var parents []standardParentRow
		var props []standardPropRow
		var links []standardTypePropRow
		seen := map[[2]string]bool{}
		for _, t := range all.Types {
			types = append(types, standardTypeRow{t.Standard, t.Name, t.Description})
			for _, p := range t.Parents {
				parents = append(parents, standardParentRow{t.Standard, t.Name, p})
			}
			for _, p := range t.Props {
				links = append(links, standardTypePropRow{t.Standard, t.Name, p.Name})
				if k := [2]string{t.Standard, p.Name}; !seen[k] {
					seen[k] = true
					kinds, err := json.Marshal(p.Values)
					if err != nil {
						return err
					}
					props = append(props, standardPropRow{t.Standard, p.Name, p.Description, string(kinds), p.Many})
				}
			}
		}
		for _, table := range []any{&standardTypePropRow{}, &standardPropRow{}, &standardParentRow{}, &standardTypeRow{}, &standardRow{}} {
			if err := tx.Where("1 = 1").Delete(table).Error; err != nil {
				return err
			}
		}
		for _, rows := range []any{stds, types, parents, props, links} {
			// Another instance may be doing the same.
			if err := tx.Clauses(clause.OnConflict{DoNothing: true}).CreateInBatches(rows, 200).Error; err != nil {
				return err
			}
		}
		return tx.Clauses(clause.OnConflict{UpdateAll: true}).Create(&settingRow{name, all.Version}).Error
	})
}

// Standards lists the standards with how much each has.
func (s *Store) Standards(ctx context.Context) ([]model.Standard, error) {
	db := s.db.WithContext(ctx)
	var rows []standardRow
	if err := db.Order("name").Find(&rows).Error; err != nil {
		return nil, err
	}
	out := make([]model.Standard, len(rows))
	for i, r := range rows {
		out[i] = model.Standard{Name: r.Name, Title: r.Title, URL: r.URL, How: r.How}
		if err := db.Model(&standardTypeRow{}).Where("standard = ?", r.Name).Count(&out[i].Types).Error; err != nil {
			return nil, err
		}
		if err := db.Model(&standardPropRow{}).Where("standard = ?", r.Name).Count(&out[i].Props).Error; err != nil {
			return nil, err
		}
	}
	return out, nil
}

// StandardTypes lists types, of one standard or of all, those with a text in
// their name or in the name of one of their own props.
func (s *Store) StandardTypes(ctx context.Context, standard, search string, limit int) ([]model.StandardType, error) {
	db := s.db.WithContext(ctx)
	q := db.Order("standard, name").Limit(limit)
	if standard != "" {
		q = q.Where("standard = ?", standard)
	}
	if search != "" {
		like := "%" + strings.NewReplacer("!", "!!", "%", "!%", "_", "!_").Replace(strings.ToLower(search)) + "%"
		q = q.Where("LOWER(name) LIKE ? ESCAPE '!' OR EXISTS (?)", like, db.Model(&standardTypePropRow{}).Select("1").
			Where("standard_type_prop.standard = standard_type.standard AND standard_type_prop.type = standard_type.name AND LOWER(prop) LIKE ? ESCAPE '!'", like))
	}
	var rows []standardTypeRow
	if err := q.Find(&rows).Error; err != nil {
		return nil, err
	}
	out := make([]model.StandardType, len(rows))
	for i, r := range rows {
		out[i] = model.StandardType{Standard: r.Standard, Name: r.Name, Description: r.Description}
		if err := db.Model(&standardParentRow{}).Where("standard = ? AND type = ?", r.Standard, r.Name).Order("parent").Pluck("parent", &out[i].Parents).Error; err != nil {
			return nil, err
		}
	}
	return out, nil
}
