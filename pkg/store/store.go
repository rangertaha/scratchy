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

	"github.com/rangertaha/scratchy/pkg/config"
	"github.com/rangertaha/scratchy/pkg/model"
)

// runRow is one crawl of a job. Data, Progress and Report are copies of what
// NATS holds; the other columns are taken from them, to query by.
type runRow struct {
	ID          string `gorm:"primaryKey;size:32"`
	Job         string `gorm:"index;size:32"`
	Revision    int64
	Status      string `gorm:"index"`
	Trigger     string
	Started     int64 `gorm:"index"`
	Finished    *int64
	Pages       int64
	Items       int64
	PageLimit   int64
	Error       *string
	Data        string
	DataRev     uint64
	Progress    string
	ProgressRev uint64
	Report      string
	ReportRev   uint64
}

func (runRow) TableName() string { return "run" }

type itemRow struct {
	Seq       uint64    `gorm:"primaryKey;autoIncrement;index:idx_items_job_seq,priority:2"`
	UID       string    `gorm:"uniqueIndex;size:64;not null"`
	Job       string    `gorm:"index:idx_items_job_seq,priority:1;size:32;not null"`
	Item      string    `gorm:"not null"`
	URL       string    `gorm:"not null"`
	FetchedAt time.Time `gorm:"not null"`
	Data      string    `gorm:"not null"`
}

func (itemRow) TableName() string { return "items" }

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
		if err = db.AutoMigrate(&jobRow{}, &jobTopicRow{}, &jobRuleRow{}, &patternRow{}, &extractorRow{}, &jobPatternRow{}, &jobExtractorRow{}, &revisionRow{}, &runRow{}, &itemRow{}); err == nil {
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

func (s *Store) put(ctx context.Context, id, column string, v any, rev uint64, more map[string]any) error {
	data, err := json.Marshal(v)
	if err != nil {
		return err
	}
	db := s.db.WithContext(ctx)
	if err := db.Clauses(clause.OnConflict{DoNothing: true}).Create(&runRow{ID: id}).Error; err != nil {
		return err
	}
	set := map[string]any{column: string(data), column + "_rev": rev}
	maps.Copy(set, more)
	// An older copy never replaces a newer one.
	return db.Model(&runRow{}).Where("id = ? AND "+column+"_rev < ?", id, rev).Updates(set).Error
}

// PutStats stores a job's progress.
func (s *Store) PutStats(ctx context.Context, st model.Stats, rev uint64) error {
	return s.put(ctx, st.Job, "progress", st, rev, map[string]any{"pages": st.Done})
}

// PutReport stores a job's report.
func (s *Store) PutReport(ctx context.Context, r model.Report, rev uint64) error {
	n := 0
	for _, i := range r.Items {
		n += i.Accepted
	}
	return s.put(ctx, r.Job, "report", r, rev, map[string]any{"items": n})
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
		if err := tx.Where("job = ?", id).Delete(&itemRow{}).Error; err != nil {
			return err
		}
		return tx.Where("id = ?", id).Delete(&runRow{}).Error
	})
}

// AddItem stores a record once.
func (s *Store) AddItem(ctx context.Context, r model.Record) error {
	data, err := json.Marshal(r.Data)
	if err != nil {
		return err
	}
	return s.db.WithContext(ctx).Clauses(clause.OnConflict{DoNothing: true}).Create(&itemRow{
		UID: r.ID, Job: r.Job, Item: r.Item, URL: r.URL, FetchedAt: r.FetchedAt, Data: string(data),
	}).Error
}

// Items lists a job's records in the order they were stored, after a sequence
// number. An empty item means every kind.
func (s *Store) Items(ctx context.Context, job, item string, after uint64, limit int) ([]model.Record, error) {
	q := s.db.WithContext(ctx).Where("job = ? AND seq > ?", job, after).Order("seq").Limit(limit)
	if item != "" {
		q = q.Where("item = ?", item)
	}
	var rows []itemRow
	if err := q.Find(&rows).Error; err != nil {
		return nil, err
	}
	out := make([]model.Record, 0, len(rows))
	for _, r := range rows {
		rec := model.Record{Seq: r.Seq, ID: r.UID, Job: r.Job, Item: r.Item, URL: r.URL, FetchedAt: r.FetchedAt.UTC()}
		if err := json.Unmarshal([]byte(r.Data), &rec.Data); err != nil {
			return nil, err
		}
		out = append(out, rec)
	}
	return out, nil
}
