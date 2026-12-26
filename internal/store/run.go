package store

import (
	"cmp"
	"context"
	"maps"
	"slices"
	"time"

	"gorm.io/gorm"
	"gorm.io/gorm/clause"

	"github.com/rangertaha/scratchy/internal/model"
)

// underWay are the statuses of runs that are not over.
var underWay = []string{queued, string(model.Running), string(model.Paused)}

func locking(tx *gorm.DB) *gorm.DB { return tx.Clauses(clause.Locking{Strength: "UPDATE"}) }

// lockedRun reads a run and keeps others from changing it until the transaction ends.
func lockedRun(tx *gorm.DB, id uint64) (r Run, found bool, err error) {
	err = locking(tx).Where("id = ?", id).Take(&r).Error
	if r.State == nil {
		r.State = &RunState{}
	}
	if missing(err) {
		return r, false, nil
	}
	return r, err == nil, err
}

// Unknown returns those of the runs that are not stored. Nothing can be stored of them
// until PutJob has.
func (s *Store) Unknown(ctx context.Context, ids ...string) (out []string, err error) {
	numbers := map[string]uint64{}
	for _, id := range ids {
		numbers[id], _ = model.ParseID(id)
	}
	var have []uint64
	if err := s.db.WithContext(ctx).Model(&Run{}).Where("id IN ?", slices.Collect(maps.Values(numbers))).Pluck("id", &have).Error; err != nil {
		return nil, err
	}
	for _, id := range ids {
		if !slices.Contains(have, numbers[id]) && !slices.Contains(out, id) {
			out = append(out, id)
		}
	}
	return out, nil
}

// note changes the copy of what NATS holds of a run, unless change says that it is old.
func (s *Store) note(ctx context.Context, id string, change func(*Run) bool) (stored bool, err error) {
	n, _ := model.ParseID(id)
	return stored, s.db.WithContext(ctx).Transaction(func(tx *gorm.DB) error {
		r, found, err := lockedRun(tx, n)
		if err != nil {
			return err
		}
		if !found {
			return noRun(id)
		}
		if r.Metrics == nil {
			r.Metrics = map[string]float64{}
		}
		if stored = change(&r); !stored {
			return nil
		}
		return tx.Model(&Run{ID: n}).Select("state", "metrics").Updates(Run{State: r.State, Metrics: r.Metrics}).Error
	})
}

// PutStats stores a run's progress.
func (s *Store) PutStats(ctx context.Context, st model.Stats, rev uint64) error {
	_, err := s.note(ctx, st.Job, func(r *Run) bool {
		if r.State.StatsRev >= rev {
			return false
		}
		r.State.Stats, r.State.StatsRev, r.Metrics["pages"] = &st, rev, float64(st.Done)
		return true
	})
	return err
}

// PutReport stores a run's report, and what its kinds of URL gave.
func (s *Store) PutReport(ctx context.Context, rep model.Report, rev uint64) error {
	stored, err := s.note(ctx, rep.Job, func(r *Run) bool {
		if r.State.ReportRev >= rev {
			return false
		}
		n := 0
		for _, i := range rep.Items {
			n += i.Accepted
		}
		r.State.Report, r.State.ReportRev, r.Metrics["items"] = &rep, rev, float64(n)
		return true
	})
	if err != nil || !stored {
		return err
	}
	return putPatterns(s.db.WithContext(ctx), rep.Shapes)
}

// PutJob stores a run unless a newer copy is stored, and moves the saved job that it is
// of along. The spec of a job that was submitted is saved with it.
func (s *Store) PutJob(ctx context.Context, j model.Job) error {
	id, ok := model.ParseID(j.ID)
	if !ok {
		return model.Invalid("%q is not the id of a run", j.ID)
	}
	return s.db.WithContext(ctx).Transaction(func(tx *gorm.DB) error {
		run, known, err := lockedRun(tx, id)
		if err != nil || run.State.JobRev >= j.Revision && known {
			return err
		}
		first := run.State.Job == nil
		if first && j.Source != "" {
			spec, err := model.DecodeSpec(j.Spec.Name, []byte(j.Source))
			if err != nil {
				return err
			}
			// The run goes on with what it started from, so it is stored even when
			// the types have changed since and its spec no longer fits them.
			if _, err := save(tx, spec, ""); err != nil && model.AsError(err).Kind != model.KindInvalid {
				return err
			}
		}
		r, found, err := locked(tx, j.Spec.Name)
		if err != nil {
			return err
		}
		if !found { // a run always has a job, and this one is not to run again
			if r, err = keep(tx, j.Spec); err != nil {
				return err
			}
		}
		if !known { // another instance may have been first
			if run, known, err = lockedRun(tx, id); err != nil || known && run.State.JobRev >= j.Revision {
				return err
			}
		}
		over := model.State(run.Status).Terminal()
		run.ID, run.JobID, run.Status, run.Trigger, run.StartTime, run.Error = id, r.ID, string(j.State), j.Trigger, nanos(j.Created), j.Reason
		if j.Finished != nil {
			run.EndTime = new(nanos(*j.Finished))
		} else if j.State.Terminal() && run.EndTime == nil {
			run.EndTime = new(time.Now().UnixNano())
		}
		if first {
		}
		run.State.Job, run.State.JobRev = &j, j.Revision
		if err := tx.Save(&run).Error; err != nil {
			return err
		}
		switch {
		case j.State.Terminal() && !over:
			if err := renewed(tx, r.ID, &j.Spec); err != nil {
				return err
			}
			return ended(tx, r, j.State)
		case first && !j.State.Terminal():
			return tx.Model(&Job{ID: r.ID}).Update("status", running).Error
		}
		return nil
	})
}

// renewed has the vectors made again that go by the items of a run.
func renewed(tx *gorm.DB, job uint64, spec *model.Spec) error {
	var sites []uint64
	if err := tx.Model(&Domains{}).Where("job_id = ?", job).Pluck("domain_id", &sites).Error; err != nil {
		return err
	}
	if err := mark(tx, sites); err != nil {
		return err
	}
	var kinds []string
	for _, e := range spec.Extractors {
		kinds = append(kinds, cmp.Or(e.ItemType, e.Name))
	}
	return staleTypes(tx, kinds)
}

// failLimit is how many runs may fail in a row before the job is disabled. After it is
// enabled again, it may fail as often.
const failLimit = 10

// ended moves a job on after one of its runs. After one that failed, the schedule waits
// longer each time.
func ended(tx *gorm.DB, r Job, state model.State) error {
	change := map[string]any{}
	var others int64
	if err := tx.Model(&Run{}).Where("job_id = ? AND status IN ?", r.ID, underWay).Count(&others).Error; err != nil {
		return err
	}
	if others == 0 {
		change["status"] = idle
	}
	if state == model.Failed {
		h, err := histories(tx, []uint64{r.ID})
		if err != nil {
			return err
		}
		n := h[r.ID].streak
		if r.Next > 0 {
			wait := min(time.Minute<<min((max(n, 1)-1)%failLimit+1, 12), 24*time.Hour)
			change["next"] = max(r.Next, time.Now().Add(wait).UnixNano())
		}
		if n > 0 && n%failLimit == 0 {
			change["enabled"] = false
		}
	}
	if len(change) == 0 {
		return nil
	}
	return tx.Model(&Job{ID: r.ID}).Updates(change).Error
}

// history is what the runs of a job came to. Streak counts the failed ones since the
// last that did not.
type history struct {
	ok, bad, streak, last int64
	current               uint64
	why                   string
}

func histories(db *gorm.DB, jobs []uint64) (map[uint64]history, error) {
	out := map[uint64]history{}
	for part := range slices.Chunk(jobs, 500) {
		var rows []struct {
			JobID  uint64
			Status string
			N, Top int64
			Last   *int64
		}
		if err := db.Model(&Run{}).Select("job_id, status, COUNT(*) AS n, MAX(id) AS top, MAX(end_time) AS last").Where("job_id IN ?", part).
			Group("job_id, status").Scan(&rows).Error; err != nil {
			return nil, err
		}
		good, failed := map[uint64]int64{}, map[uint64]int64{}
		for _, r := range rows {
			h := out[r.JobID]
			if r.Last != nil {
				h.last = max(h.last, *r.Last)
			}
			switch {
			case r.Status == string(model.Completed):
				h.ok, good[r.JobID] = r.N, r.Top
			case r.Status == string(model.Failed):
				h.bad, failed[r.JobID] = r.N, r.Top
			case slices.Contains(underWay, r.Status):
				h.current = max(h.current, uint64(r.Top))
			}
			out[r.JobID] = h
		}
		for id, top := range failed {
			if top < good[id] {
				continue
			}
			h := out[id]
			if err := db.Model(&Run{}).Where("job_id = ? AND status = ? AND id > ?", id, string(model.Failed), good[id]).Count(&h.streak).Error; err != nil {
				return nil, err
			}
			if err := db.Model(&Run{}).Where("id = ?", top).Select("error").Scan(&h.why).Error; err != nil {
				return nil, err
			}
			out[id] = h
		}
	}
	return out, nil
}

func (r Run) view() model.JobView {
	var v model.JobView
	if r.State != nil {
		if r.State.Job != nil {
			v.Job = *r.State.Job
		}
		v.Revision, v.Stats, v.Report = r.State.JobRev, r.State.Stats, r.State.Report
	}
	return v
}

// started leaves out the runs that are only claimed.
const started = "status <> '" + queued + "'"

// Job returns one run.
func (s *Store) Job(ctx context.Context, id string) (model.JobView, error) {
	n, _ := model.ParseID(id)
	var r Run
	err := s.db.WithContext(ctx).Where(started).Where("id = ?", n).Take(&r).Error
	if missing(err) {
		return model.JobView{}, noRun(id)
	}
	return r.view(), err
}

// Jobs lists runs, newest first, starting below the id before when it is set.
func (s *Store) Jobs(ctx context.Context, before string, limit int) ([]model.JobView, error) {
	q := s.db.WithContext(ctx).Where(started).Order("id DESC").Limit(limit)
	if before != "" {
		n, ok := model.ParseID(before)
		if !ok {
			return nil, noRun(before)
		}
		q = q.Where("id < ?", n)
	}
	return views(q)
}

func views(q *gorm.DB) ([]model.JobView, error) {
	var rows []Run
	if err := q.Find(&rows).Error; err != nil {
		return nil, err
	}
	out := make([]model.JobView, len(rows))
	for i, r := range rows {
		out[i] = r.view()
	}
	return out, nil
}

// DeleteJob removes a run.
func (s *Store) DeleteJob(ctx context.Context, id string) error {
	n, _ := model.ParseID(id)
	return s.db.WithContext(ctx).Where("id = ?", n).Delete(&Run{}).Error
}

// Unfinished lists the runs that are not over, as far as the database knows.
func (s *Store) Unfinished(ctx context.Context) ([]string, error) {
	var ids []uint64
	if err := s.db.WithContext(ctx).Model(&Run{}).
		Where("status IN ?", []string{string(model.Running), string(model.Paused)}).Order("id").Pluck("id", &ids).Error; err != nil {
		return nil, err
	}
	out := make([]string, len(ids))
	for i, n := range ids {
		out[i] = model.ID(n)
	}
	return out, nil
}

// Lose ends a run nobody else will end, as failed.
func (s *Store) Lose(ctx context.Context, id, why string) error {
	v, err := s.Job(ctx, id)
	if err != nil || v.State.Terminal() {
		return err
	}
	j := v.Job
	j.State, j.Reason, j.Finished, j.Cleanup = model.Failed, why, new(time.Now().UTC()), nil
	j.Revision++ // newer than what is stored
	return s.PutJob(ctx, j)
}
