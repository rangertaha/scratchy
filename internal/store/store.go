// Package store keeps jobs and items in a database, through GORM: SQLite for a
// single server, PostgreSQL for more. Register adds another.
package store

import (
	"context"
	"errors"
	"fmt"
	"maps"
	"math/rand/v2"
	"slices"
	"strconv"
	"strings"
	"time"

	"gorm.io/gorm"
	"gorm.io/gorm/logger"

	"github.com/rangertaha/scratchy/internal/config"
	"github.com/rangertaha/scratchy/internal/model"
)

// Store is the database.
type Store struct{ db *gorm.DB }

// Dialect reads a database block and says how GORM connects. maxConns is 0 for
// no limit. dataDir is the daemon's own directory.
type Dialect func(block *config.Backend, dataDir string) (d gorm.Dialector, maxConns int, err error)

var dialects = map[string]Dialect{}

// Register adds a database under the label of its block. Call it before Open,
// as from an init function.
func Register(name string, d Dialect) { dialects[name] = d }

// Open connects to the database that cfg names and brings its tables up to
// date.
func Open(cfg *config.Backend, dataDir string) (*Store, error) {
	dialect := dialects[cfg.Type]
	if dialect == nil {
		return nil, fmt.Errorf("database %q: the databases are %s", cfg.Type, strings.Join(slices.Sorted(maps.Keys(dialects)), ", "))
	}
	d, maxConns, err := dialect(cfg, dataDir)
	if err != nil {
		return nil, fmt.Errorf("database %q: %w", cfg.Type, err)
	}
	db, err := gorm.Open(d, &gorm.Config{Logger: logger.Discard, NamingStrategy: naming})
	if err != nil {
		return nil, fmt.Errorf("open the database: %w", err)
	}
	sql, err := db.DB()
	if err != nil {
		return nil, err
	}
	sql.SetMaxOpenConns(maxConns)
	// Two instances may create the tables at the same moment.
	for try := range 5 {
		err = migrate(db)
		if err == nil {
			return &Store{db}, nil
		}
		time.Sleep(time.Duration(try+1) * 200 * time.Millisecond)
	}
	_ = sql.Close()
	return nil, fmt.Errorf("create the tables: %w", err)
}

// Close closes the database.
func (s *Store) Close() error {
	sql, err := s.db.DB()
	if err != nil {
		return err
	}
	return sql.Close()
}

// Local reports whether the database is a file that only this server has.
func (s *Store) Local() bool { return s.db.Name() == "sqlite" }

// digits is the length of an SQLite database's id, which is in its user_version.
const digits = 7

// ID tells an SQLite database from any other. Its copy has the same.
func (s *Store) ID(ctx context.Context) (string, error) {
	var n int64
	err := s.db.WithContext(ctx).Raw("PRAGMA user_version").Scan(&n).Error
	return fmt.Sprintf("%0*x", digits, n), err
}

func setID(db *gorm.DB, n int64) error {
	return db.Exec(fmt.Sprintf("PRAGMA user_version = %d", n)).Error
}

// firstID gives a new database its id.
func firstID(db *gorm.DB) error {
	if db.Name() != "sqlite" {
		return nil
	}
	var n int64
	if err := db.Raw("PRAGMA user_version").Scan(&n).Error; err != nil || n != 0 {
		return err
	}
	return setID(db, 1+rand.Int64N(1<<(4*digits)-1))
}

func missing(err error) bool { return errors.Is(err, gorm.ErrRecordNotFound) }

func opt(s string) *string {
	if s == "" {
		return nil
	}
	return &s
}

func text(s *string) string {
	if s == nil {
		return ""
	}
	return *s
}

// Times are nanoseconds since 1970, and 0 is never.
func nanos(t time.Time) int64 {
	if t.IsZero() {
		return 0
	}
	return t.UnixNano()
}

func when(n int64) time.Time { return time.Unix(0, n).UTC() }

func instant(n int64) *time.Time {
	if n == 0 {
		return nil
	}
	return new(when(n))
}

// lower is an expression in lower case, for any alphabet.
func (s *Store) lower(x string) string {
	if s.Local() {
		return "lower_all(" + x + ")"
	}
	return "LOWER(" + x + ")"
}

// has is a condition that a JSON column has a key.
func has(column string) string { return column + " ->> CAST(? AS TEXT) IS NOT NULL" }

func noJob(name string) error { return model.Errorf(model.KindNotFound, "no saved job %q", name) }

func noRun(id string) error { return model.Errorf(model.KindNotFound, "no job %q", id) }

// number reads the id of a saved job.
func number(id string) uint64 {
	n, _ := strconv.ParseUint(id, 10, 63)
	return n
}
