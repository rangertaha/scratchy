package store

import (
	"errors"

	"gorm.io/gorm"
	"gorm.io/gorm/schema"
)

// naming makes the table job of Job, and url_pattern of URLPattern.
var naming = schema.NamingStrategy{SingularTable: true}

// migrate brings the tables up to date and fills those that come with something.
func migrate(db *gorm.DB) error {
	for _, l := range []struct {
		of    any
		field string
		by    any
	}{
		{&Domain{}, "Jobs", &Domains{}}, {&Job{}, "Domains", &Domains{}},
		{&Pattern{}, "Jobs", &Patterns{}}, {&Job{}, "Patterns", &Patterns{}},
		{&Selector{}, "Jobs", &Selectors{}}, {&Job{}, "Selectors", &Selectors{}},
		{&Extractor{}, "Jobs", &Extractors{}}, {&Job{}, "Extractors", &Extractors{}},
	} {
		if err := db.SetupJoinTable(l.of, l.field, l.by); err != nil {
			return err
		}
	}
	if err := db.Connection(func(tx *gorm.DB) (err error) {
		tx = tx.Session(&gorm.Session{NewDB: true})
		if tx.Name() == "sqlite" {
			// Here a table is changed by copying and dropping it, which would
			// take along all that refers to it.
			if err := tx.Exec("PRAGMA foreign_keys = OFF").Error; err != nil {
				return err
			}
			defer func() { err = errors.Join(err, tx.Exec("PRAGMA foreign_keys = ON").Error) }()
		}
		if tx.Migrator().HasTable("items") {
			if err := keepCopy(tx); err != nil {
				return err
			}
			return tx.Transaction(upgrade)
		}
		return tx.AutoMigrate(tables...)
	}); err != nil {
		return err
	}
	for _, fill := range []func(*gorm.DB) error{firstID, firstTypes, firstTopics, firstExtractors} {
		if err := fill(db); err != nil {
			return err
		}
	}
	return nil
}
