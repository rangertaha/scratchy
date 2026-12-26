package store

import (
	"context"
	"maps"
	"slices"
	"strconv"
	"strings"
	"time"

	"gorm.io/gorm"
	"gorm.io/gorm/clause"

	"github.com/rangertaha/scratchy/internal/extract"
	"github.com/rangertaha/scratchy/internal/model"
)

// Statuses of a saved job.
const (
	idle    = "idle"
	queued  = "queued"
	running = "running"
)

// savedJobs are jobs as the API has them, with what their runs came to.
func savedJobs(db *gorm.DB, rows []Job) ([]model.SavedJob, error) {
	ids := make([]uint64, len(rows))
	for i, r := range rows {
		ids[i] = r.ID
	}
	all, err := histories(db, ids)
	if err != nil {
		return nil, err
	}
	out := make([]model.SavedJob, len(rows))
	for i, r := range rows {
		h := all[r.ID]
		out[i] = model.SavedJob{
			ID: strconv.FormatUint(r.ID, 10), Name: r.Name, Title: r.Title, Revision: r.Revision, Enabled: r.Enabled, Priority: int(r.Priority),
			Schedule: r.Schedule, Status: r.Status, Next: instant(r.Next), Last: instant(h.last),
			RunsOK: h.ok, RunsBad: h.bad, Streak: h.streak, Error: h.why, Created: when(r.Created), Updated: when(r.Updated),
		}
		if h.current > 0 {
			out[i].Run = model.ID(h.current)
		}
		if r.Place != nil {
			out[i].Country, out[i].City = r.Place.Country, r.Place.City
		}
		if !r.Enabled && h.streak > 0 && h.streak%failLimit == 0 {
			out[i].DisabledReason = "failed"
		}
	}
	return out, nil
}

func savedJob(db *gorm.DB, r Job) (model.SavedJob, error) {
	l, err := savedJobs(db, []Job{r})
	if err != nil {
		return model.SavedJob{}, err
	}
	return l[0], nil
}

// locked reads a job by name and keeps others from changing it until the
// transaction ends.
func locked(tx *gorm.DB, name string) (r Job, found bool, err error) {
	err = locking(tx).Where("name = ?", name).Take(&r).Error
	if missing(err) && tx.Name() == "postgres" {
		// There is no row to lock, and another store may be adding it. SQLite has one writer.
		if err := tx.Exec("SELECT pg_advisory_xact_lock(7412, hashtext(?))", name).Error; err != nil {
			return r, false, err
		}
		err = locking(tx).Where("name = ?", name).Take(&r).Error
	}
	if missing(err) {
		return r, false, nil
	}
	return r, err == nil, err
}

// SaveJob keeps a spec, as DecodeSpec reads it, under its name. A spec that
// differs from the one kept is its next revision.
//
// based, unless it is 0, is the revision that was changed. If the job has moved
// on since, the save is refused, so that two editors do not undo each other.
func (s *Store) SaveJob(ctx context.Context, spec model.Spec, based int64, by string) (out model.SavedJob, err error) {
	err = s.db.WithContext(ctx).Transaction(func(tx *gorm.DB) error {
		if based > 0 {
			r, found, err := locked(tx, spec.Name)
			if err != nil {
				return err
			}
			if !found {
				return noJob(spec.Name)
			}
			if r.Revision != based {
				return model.Errorf(model.KindConflict, "job %q was changed: it is at revision %d, not %d; read it again", spec.Name, r.Revision, based)
			}
		}
		r, err := save(tx, spec, by)
		if err != nil {
			return err
		}
		out, err = savedJob(tx, r)
		return err
	})
	return out, err
}

// SaveJobs keeps many specs at once: all of them, or none if one fails.
func (s *Store) SaveJobs(ctx context.Context, specs []model.Spec) error {
	return s.db.WithContext(ctx).Transaction(func(tx *gorm.DB) error {
		for _, spec := range specs {
			if _, err := save(tx, spec, ""); err != nil {
				return err
			}
		}
		return nil
	})
}

// save writes a spec; by is empty for a person.
// verify checks a job against the item types and what else the database has, so
// that none is saved whose selectors fill no property.
func verify(tx *gorm.DB, spec model.Spec) error {
	return extract.Verify(spec, libraryOf(tx))
}

func libraryOf(tx *gorm.DB) func(*model.Spec) (model.Library, error) {
	db := &Store{tx}
	return func(s *model.Spec) (model.Library, error) { return db.Library(tx.Statement.Context, s) }
}

// save writes a spec; by is empty for a person.
func save(tx *gorm.DB, spec model.Spec, by string) (Job, error) {
	r, found, err := locked(tx, spec.Name)
	if err != nil {
		return r, err
	}
	if !found {
		r.Status = idle
	}
	l, err := allTopics(tx)
	if err != nil {
		return r, err
	}
	on := spec.On()
	if found && spec.Enabled == nil {
		on = r.Enabled // only a spec that says so enables a disabled job
	}
	was, body := "", textOf(l, spec)
	if found {
		old, err := specOf(tx, r)
		if err != nil {
			return r, err
		}
		was = textOf(l, old)
	}
	changed := was != body
	if !changed && r.Enabled == on {
		return r, nil
	}
	if changed {
		if err := verify(tx, spec); err != nil {
			return r, err
		}
		if err := knownTopics(l, spec.Topics, slices.Collect(maps.Keys(r.Topics))); err != nil {
			return r, err
		}
	}
	if (on && !r.Enabled) || !found || r.Schedule != spec.Schedule {
		r.Next = nanos(spec.Next(time.Now()))
	}
	r.Enabled = on
	if !changed {
		return r, tx.Model(&Job{ID: r.ID}).Updates(map[string]any{"enabled": r.Enabled, "next": r.Next}).Error
	}
	r.fill(l, spec)
	return r, write(tx, &r, spec, was, body, by)
}

// keep adds the job of a run that is saved nowhere, as it is and disabled.
func keep(tx *gorm.DB, spec model.Spec) (Job, error) {
	r := Job{Status: idle}
	l, err := allTopics(tx)
	if err != nil {
		return r, err
	}
	r.fill(l, spec)
	return r, write(tx, &r, spec, "", "", "")
}

// write stores a job that was changed and all that hangs on it. The spec was one text and
// is another; without the first the job is new.
func write(tx *gorm.DB, r *Job, spec model.Spec, was, now, by string) error {
	r.Revision++
	if err := tx.Omit(clause.Associations).Save(r).Error; err != nil {
		return err
	}
	for _, err := range []error{putExtractors(tx, *r, spec.Extractors, by), link(tx, r.ID, &spec), linkDomains(tx, r.ID, &spec)} {
		if err != nil {
			return err
		}
	}
	if was == "" {
		return nil
	}
	return correct(tx, *r, was, now, by)
}

// after is when the job's schedule has it run next.
func (r Job) after(t time.Time) int64 { return nanos((&model.Spec{Schedule: r.Schedule}).Next(t)) }

// EnableJob switches a saved job's schedule on or off.
func (s *Store) EnableJob(ctx context.Context, name string, on bool) (out model.SavedJob, err error) {
	err = s.db.WithContext(ctx).Transaction(func(tx *gorm.DB) error {
		r, found, err := locked(tx, name)
		if err != nil {
			return err
		}
		if !found {
			return noJob(name)
		}
		if on && !r.Enabled {
			r.Next = r.after(time.Now())
		}
		r.Enabled = on
		if err := tx.Model(&Job{ID: r.ID}).Updates(map[string]any{"enabled": on, "next": r.Next}).Error; err != nil {
			return err
		}
		out, err = savedJob(tx, r)
		return err
	})
	return out, err
}

// SavedJob returns one saved job with its spec.
func (s *Store) SavedJob(ctx context.Context, name string) (out model.SavedSpec, err error) {
	db := s.db.WithContext(ctx)
	var r Job
	err = db.Where("name = ?", name).Take(&r).Error
	if missing(err) {
		return out, noJob(name)
	}
	if err != nil {
		return out, err
	}
	if out.SavedJob, err = savedJob(db, r); err != nil {
		return out, err
	}
	out.Spec, err = specOf(db, r)
	return out, err
}

// Missing lists those of the names that no job is saved under.
func (s *Store) Missing(ctx context.Context, names []string) ([]string, error) {
	var have []string
	if err := s.db.WithContext(ctx).Model(&Job{}).Where("name IN ?", names).Pluck("name", &have).Error; err != nil {
		return nil, err
	}
	return slices.DeleteFunc(slices.Clone(names), func(n string) bool { return slices.Contains(have, n) }), nil
}

// Runs returns a saved job's latest runs, newest first.
func (s *Store) Runs(ctx context.Context, job string, limit int) ([]model.JobView, error) {
	return views(s.db.WithContext(ctx).Where(started).Where("job_id = ?", number(job)).Order("id DESC").Limit(limit))
}

// SavedJobs lists saved jobs by name, without their specs.
func (s *Store) SavedJobs(ctx context.Context, q model.SavedQuery) ([]model.SavedJob, error) {
	db, err := s.matching(s.db.WithContext(ctx), q)
	if err != nil {
		return nil, err
	}
	db = db.Order("name").Limit(q.Limit)
	if q.After != "" {
		db = db.Where("name > ?", q.After)
	}
	var rows []Job
	if err := db.Find(&rows).Error; err != nil {
		return nil, err
	}
	return savedJobs(s.db.WithContext(ctx), rows)
}

// QueueSaved makes the idle, enabled jobs that match due now, and says how
// many. The schedule starts them as there is room.
func (s *Store) QueueSaved(ctx context.Context, q model.SavedQuery) (int64, error) {
	db, err := s.matching(s.db.WithContext(ctx).Model(&Job{}), q)
	if err != nil {
		return 0, err
	}
	res := db.Where("enabled = ? AND status = ?", true, idle).
		Update("next", time.Now().UnixNano())
	return res.RowsAffected, res.Error
}

// MakeDue has an enabled job run as soon as there is room, and once more if it
// is under way. It reports false for a job that is disabled.
func (s *Store) MakeDue(ctx context.Context, name string) (bool, error) {
	res := s.db.WithContext(ctx).Model(&Job{}).Where("name = ? AND enabled = ?", name, true).
		Update("next", time.Now().UnixNano())
	return res.RowsAffected == 1, res.Error
}

// matching narrows a query to the jobs q describes, whatever their name.
func (s *Store) matching(db *gorm.DB, q model.SavedQuery) (*gorm.DB, error) {
	if q.Text != "" {
		esc := like(strings.ToLower(q.Text))
		var in []string
		var args []any
		for _, x := range []string{"name", "title", "COALESCE(CAST(hosts AS TEXT), '')"} {
			in, args = append(in, s.lower(x)+` LIKE ? ESCAPE '!'`), append(args, "%"+esc+"%")
		}
		db = db.Where(strings.Join(in, " OR "), args...)
	}
	if len(q.Names) > 0 {
		db = db.Where("name IN ?", q.Names)
	}
	if q.Country != "" {
		db = db.Where("place ->> 'country' = ?", strings.ToUpper(q.Country))
	}
	if q.Topic != "" {
		l, err := allTopics(s.db.WithContext(db.Statement.Context))
		if err != nil {
			return nil, err
		}
		db = db.Where(has("topics"), codeOf(l, q.Topic))
	}
	if q.Status != "" {
		db = db.Where("status = ?", q.Status)
	}
	if q.Enabled != nil {
		db = db.Where("enabled = ?", *q.Enabled)
	}
	return db, nil
}

// DeleteSaved forgets a saved job with its runs, and returns the ids
// of the runs.
func (s *Store) DeleteSaved(ctx context.Context, name string) (runs []string, err error) {
	return runs, s.db.WithContext(ctx).Transaction(func(tx *gorm.DB) error {
		r, found, err := locked(tx, name)
		if err != nil {
			return err
		}
		if !found {
			return noJob(name)
		}
		if r.Status != idle {
			h, err := histories(tx, []uint64{r.ID})
			if err != nil {
				return err
			}
			return model.Errorf(model.KindConflict, "job %q is %s; cancel run %s first", name, r.Status, model.ID(h[r.ID].current))
		}
		var ids []uint64
		if err := tx.Model(&Run{}).Where("job_id = ?", r.ID).Pluck("id", &ids).Error; err != nil {
			return err
		}
		for _, n := range ids {
			runs = append(runs, model.ID(n))
		}
		var sites []uint64
		if err := tx.Model(&Domains{}).Where("job_id = ?", r.ID).Pluck("domain_id", &sites).Error; err != nil {
			return err
		}
		mine := ownExtractors(tx.Model(&Extractor{}), r.Name).Select("id")
		for _, step := range []func() error{
			func() error {
				return tx.Where(`"table" = 'extractor' AND "row" IN (?)`, mine).Delete(&Correction{}).Error
			},
			func() error { return tx.Where(`"table" = 'job' AND "row" = ?`, r.ID).Delete(&Correction{}).Error },
			func() error { return tx.Delete(&Job{ID: r.ID}).Error }, // and all that is below it
			func() error { return ownExtractors(tx, r.Name).Delete(&Extractor{}).Error },
			func() error { return dropDomains(tx, sites) },
		} {
			if err := step(); err != nil {
				return err
			}
		}
		return nil
	})
}

// Limits of one ClaimDue, in jobs and in bytes.
const (
	maxClaims  = 200
	maxClaimed = 4 << 20
)

// ClaimDue takes the jobs whose schedule is due, while fewer than most jobs
// are under way. It also returns the claims made over a minute ago that never
// became a run, as when the claimer died; starting a run twice does nothing.
// The specs of one call have to fit in a message, so there may be more.
func (s *Store) ClaimDue(ctx context.Context, most int) ([]model.Claim, error) {
	now := time.Now()
	db := s.db.WithContext(ctx)
	var busy int64
	if err := db.Model(&Job{}).Where("status <> ?", idle).Count(&busy).Error; err != nil {
		return nil, err
	}
	var rows []Job
	if err := db.Where("status = ? AND updated < ?", queued, now.Add(-time.Minute).UnixNano()).Order("updated").Limit(maxClaims).Find(&rows).Error; err != nil {
		return nil, err
	}
	again := len(rows)
	if room := min(most-int(busy), maxClaims); room > 0 {
		var due []Job
		if err := db.Where("enabled = ? AND status = ? AND next > 0 AND next <= ?", true, idle, now.UnixNano()).
			Order("priority DESC, next").Limit(room).Find(&due).Error; err != nil {
			return nil, err
		}
		rows = append(rows, due...)
	}
	specs, err := specsOf(db, rows)
	if err != nil {
		return nil, err
	}
	out, size := []model.Claim{}, 0
	for i, r := range rows {
		if size += len(written(specs[i])); size > maxClaimed && len(out) > 0 {
			break
		}
		c := model.Claim{Run: model.NewID(), Spec: specs[i]}
		if i < again {
			h, err := histories(db, []uint64{r.ID})
			if err != nil {
				return nil, err
			}
			if h[r.ID].current == 0 { // its run was deleted
				if err := db.Model(&Job{ID: r.ID}).Update("status", idle).Error; err != nil {
					return nil, err
				}
				continue
			}
			c.Run = model.ID(h[r.ID].current)
		} else if mine, err := claim(db, r, c.Run, now); err != nil {
			return nil, err
		} else if !mine {
			continue // another instance was first
		}
		out = append(out, c)
	}
	return out, nil
}

func claim(db *gorm.DB, r Job, run string, now time.Time) (mine bool, err error) {
	id, _ := model.ParseID(run)
	return mine, db.Transaction(func(tx *gorm.DB) error {
		res := tx.Model(&Job{}).Where("id = ? AND status = ? AND next = ?", r.ID, idle, r.Next).Updates(map[string]any{"status": queued, "next": r.after(now)})
		if mine = res.Error == nil && res.RowsAffected == 1; !mine {
			return res.Error
		}
		return tx.Create(&Run{ID: id, JobID: r.ID, Status: queued, Trigger: "schedule", StartTime: now.UnixNano()}).Error
	})
}

// Refuse ends a claim whose run could not be started.
func (s *Store) Refuse(ctx context.Context, c model.Claim, why error) error {
	id, _ := model.ParseID(c.Run)
	return s.db.WithContext(ctx).Transaction(func(tx *gorm.DB) error {
		r, found, err := locked(tx, c.Spec.Name)
		if err != nil || !found {
			return err
		}
		run, found, err := lockedRun(tx, id)
		if err != nil || !found || run.Status != queued {
			return err
		}
		now := time.Now().UTC()
		run.Status, run.Error, run.EndTime = string(model.Failed), why.Error(), new(now.UnixNano())
		run.State.Job = &model.Job{ID: c.Run, Spec: model.Spec{Name: r.Name}, State: model.Failed, Reason: why.Error(), Trigger: run.Trigger, Created: when(run.StartTime), Finished: &now}
		if err := tx.Save(&run).Error; err != nil {
			return err
		}
		return ended(tx, r, model.Failed)
	})
}
