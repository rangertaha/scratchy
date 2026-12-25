// Package store keeps jobs and items in a database, through GORM: SQLite for a
// single server, PostgreSQL for more. Register adds another.
package store

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"maps"
	"slices"
	"strings"
	"time"

	"gorm.io/gorm"
	"gorm.io/gorm/clause"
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
	db, err := gorm.Open(d, &gorm.Config{Logger: logger.Discard})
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
		if err = db.AutoMigrate(tables...); err == nil {
			err = dropUnused(db)
		}
		if err == nil {
			err = firstTypes(db)
		}
		if err == nil {
			err = firstTopics(db)
		}
		if err == nil {
			err = firstExtractors(db)
		}
		if err == nil {
			return &Store{db}, nil
		}
		time.Sleep(time.Duration(try+1) * 200 * time.Millisecond)
	}
	_ = sql.Close()
	return nil, fmt.Errorf("create the tables: %w", err)
}

// dropUnused removes what older versions made and nothing needs. The rules are in
// the job's spec, and the standards in the program.
func dropUnused(db *gorm.DB) error {
	have, err := db.Migrator().ColumnTypes(&jobRow{})
	if err != nil {
		return err
	}
	return db.Transaction(func(tx *gorm.DB) error {
		for _, t := range []string{"job_rule", "standard", "standard_type", "standard_type_parent", "standard_prop", "standard_type_prop"} {
			if err := tx.Exec("DROP TABLE IF EXISTS " + t).Error; err != nil {
				return err
			}
		}
		if err := tx.Where("name = ?", "standards").Delete(&settingRow{}).Error; err != nil {
			return err
		}
		for _, c := range have {
			if !slices.Contains([]string{"ttl", "runs_scored", "dirty", "stats", "score", "budget", "restarts"}, c.Name()) {
				continue
			}
			// SQLite keeps a column that has an index.
			for _, q := range []string{"DROP INDEX IF EXISTS idx_job_" + c.Name(), "ALTER TABLE job DROP COLUMN " + c.Name()} {
				if err := tx.Exec(q).Error; err != nil {
					return err
				}
			}
		}
		return nil
	})
}

// Close closes the database.
func (s *Store) Close() error {
	sql, err := s.db.DB()
	if err != nil {
		return err
	}
	return sql.Close()
}

func (s *Store) put(ctx context.Context, id, column string, v any, rev uint64, more map[string]any) (stored bool, err error) {
	data, err := json.Marshal(v)
	if err != nil {
		return false, err
	}
	db := s.db.WithContext(ctx)
	if err := db.Clauses(clause.OnConflict{DoNothing: true}).Create(&runRow{ID: id}).Error; err != nil {
		return false, err
	}
	set := map[string]any{column: string(data), column + "_rev": rev}
	maps.Copy(set, more)
	// An older copy never replaces a newer one.
	r := db.Model(&runRow{}).Where("id = ? AND "+column+"_rev < ?", id, rev).Updates(set)
	return r.RowsAffected > 0, r.Error
}

// PutStats stores a job's progress.
func (s *Store) PutStats(ctx context.Context, st model.Stats, rev uint64) error {
	_, err := s.put(ctx, st.Job, "progress", st, rev, map[string]any{"pages": st.Done})
	return err
}

// PutReport stores a job's report, and what its kinds of URL gave.
func (s *Store) PutReport(ctx context.Context, r model.Report, rev uint64) error {
	n := 0
	for _, i := range r.Items {
		n += i.Accepted
	}
	stored, err := s.put(ctx, r.Job, "report", r, rev, map[string]any{"items": n})
	if err != nil || !stored {
		return err
	}
	return putPatterns(s.db.WithContext(ctx), r.Shapes)
}

func (r runRow) view() (v model.JobView, err error) {
	if err = json.Unmarshal([]byte(r.Data), &v.Job); err != nil {
		return v, err
	}
	v.Revision = r.DataRev
	if r.Progress != "" {
		if err = json.Unmarshal([]byte(r.Progress), &v.Stats); err != nil {
			return v, err
		}
	}
	if r.Report != "" {
		err = json.Unmarshal([]byte(r.Report), &v.Report)
	}
	return v, err
}

// Job returns one job.
func (s *Store) Job(ctx context.Context, id string) (model.JobView, error) {
	var r runRow
	err := s.db.WithContext(ctx).Where("id = ? AND data <> ''", id).Take(&r).Error
	if errors.Is(err, gorm.ErrRecordNotFound) {
		return model.JobView{}, model.Errorf(model.KindNotFound, "no job %q", id)
	}
	if err != nil {
		return model.JobView{}, err
	}
	return r.view()
}

// Jobs lists jobs, newest first, starting below the id before when it is set.
func (s *Store) Jobs(ctx context.Context, before string, limit int) ([]model.JobView, error) {
	q := s.db.WithContext(ctx).Where("data <> ''").Order("id DESC").Limit(limit)
	if before != "" {
		q = q.Where("id < ?", before)
	}
	return views(q)
}

func views(q *gorm.DB) ([]model.JobView, error) {
	var rows []runRow
	if err := q.Find(&rows).Error; err != nil {
		return nil, err
	}
	out := make([]model.JobView, 0, len(rows))
	for _, r := range rows {
		v, err := r.view()
		if err != nil {
			return nil, err
		}
		out = append(out, v)
	}
	return out, nil
}

// DeleteJob removes a job and its items.
func (s *Store) DeleteJob(ctx context.Context, id string) error {
	return s.db.WithContext(ctx).Transaction(func(tx *gorm.DB) error {
		var sites []string
		if err := tx.Model(&itemRow{}).Where("job = ?", id).Distinct().Pluck("domain", &sites).Error; err != nil {
			return err
		}
		if err := mark(tx, sites); err != nil {
			return err
		}
		if err := errors.Join(tx.Where("job = ?", id).Delete(&itemRow{}).Error, tx.Where("job = ?", id).Delete(&itemFileRow{}).Error); err != nil {
			return err
		}
		return tx.Where("id = ?", id).Delete(&runRow{}).Error
	})
}

// AddItems stores records, each once, or none of them if one cannot be.
func (s *Store) AddItems(ctx context.Context, l []model.Record) error {
	if len(l) == 0 {
		return nil
	}
	return s.db.WithContext(ctx).Transaction(func(tx *gorm.DB) error {
		rows := make([]itemRow, len(l))
		for i, r := range l {
			data, err := json.Marshal(r.Data)
			if err != nil {
				return err
			}
			rows[i] = itemRow{UID: r.ID, Job: r.Job, Item: r.Item, URL: r.URL, FetchedAt: r.FetchedAt, Data: string(data), Domain: site(r.URL)}
			if err := recall(tx, &rows[i], r.Data); err != nil {
				return err
			}
		}
		return tx.Clauses(clause.OnConflict{DoNothing: true}).CreateInBatches(rows, 50).Error
	})
}

// Items lists a job's records in the order they were stored, after a sequence
// number. An empty item means every kind.
func (s *Store) Items(ctx context.Context, job, item string, after uint64, limit int) ([]model.Record, error) {
	q := s.db.WithContext(ctx).Omit("vector").Where("job = ? AND seq > ?", job, after).Order("seq").Limit(limit)
	if item != "" {
		q = q.Where("item = ?", item)
	}
	var rows []itemRow
	if err := q.Find(&rows).Error; err != nil {
		return nil, err
	}
	out := make([]model.Record, 0, len(rows))
	for _, r := range rows {
		rec, err := r.record()
		if err != nil {
			return nil, err
		}
		out = append(out, rec)
	}
	return out, attach(s.db.WithContext(ctx), out)
}

func (r itemRow) record() (model.Record, error) {
	rec := model.Record{Seq: r.Seq, ID: r.UID, Job: r.Job, Item: r.Item, URL: r.URL, FetchedAt: r.FetchedAt.UTC(), Status: r.Status, Type: r.Type, Problems: r.Problems}
	if r.ReviewedBy != nil {
		rec.ReviewedBy = *r.ReviewedBy
	}
	return rec, json.Unmarshal([]byte(r.Data), &rec.Data)
}

// Local reports whether the database is a file that only this server has.
func (s *Store) Local() bool { return s.db.Name() == "sqlite" }

// ID tells this database from any other.
func (s *Store) ID(ctx context.Context) (string, error) {
	db := s.db.WithContext(ctx)
	if err := db.Clauses(clause.OnConflict{DoNothing: true}).Create(&settingRow{"id", model.NewID()}).Error; err != nil {
		return "", err
	}
	var r settingRow
	err := db.Where("name = ?", "id").Take(&r).Error
	return r.Value, err
}
