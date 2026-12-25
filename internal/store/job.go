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

	"github.com/rangertaha/scratchy/internal/extract"
	"github.com/rangertaha/scratchy/internal/model"
)

// The tables of saved jobs have the columns gns gives its spiders, under the
// same names and types: times are microseconds since 1970, and JSON is text.
// What scratchy has no use for (By, TTL, RunsScored to Restarts but Stats) keeps
// its default.

// jobRow is a job: what it crawls (Spec, and the columns copied from it), and
// where its schedule and its runs are.
type jobRow struct {
	ID       string `gorm:"primaryKey;size:32"`
	Name     string `gorm:"uniqueIndex;not null"`
	Revision int64
	Created  int64
	Updated  int64
	By       *string
	Spec     string
	Enabled  bool `gorm:"index"`
	Priority int64
	TTL      *int64  `gorm:"column:ttl;index"`
	Country  *string `gorm:"index"`
	City     *string `gorm:"index"`
	// Stext is what a search looks in: name, title and domains.
	Stext  string
	Status string `gorm:"index"`
	Queued *int64
	// Scheduled says the current run was started by the schedule.
	Scheduled bool
	Claim     *string
	// Backoff is when the schedule may start the job again after a failure.
	Backoff *int64 `gorm:"index"`
	// Streak counts the failed runs in a row.
	Streak         int64
	Error          *string
	DisabledReason *string `gorm:"index"`
	Disabled       *int64
	Last           *int64
	// Run is the current run's id.
	Run            *string
	Next           *int64 `gorm:"index"`
	ScheduleLast   *int64
	ScheduleOk     int64
	ScheduleFailed int64
	RunsOk         int64
	RunsFailed     int64
	RunsScored     int64
	Dirty          bool `gorm:"index"`
	Stats          *string
	Score          *float64
	Budget         string `gorm:"not null;default:'{}'"`
	LearnError     *string
	LearnedAt      *int64
	Restarts       int64
}

func (jobRow) TableName() string { return "job" }

type jobTopicRow struct {
	Job   string `gorm:"primaryKey;size:32"`
	Topic string `gorm:"primaryKey;index"`
}

func (jobTopicRow) TableName() string { return "job_topic" }

type jobRuleRow struct {
	Job       string `gorm:"primaryKey;size:32"`
	ID        string `gorm:"primaryKey"`
	Status    string `gorm:"index"`
	Origin    string
	Extractor *string `gorm:"index"`
	Rule      string
}

func (jobRuleRow) TableName() string { return "job_rule" }

// revisionRow is a job's spec as it was once written.
type revisionRow struct {
	Kind     string `gorm:"primaryKey;size:16"`
	Subject  string `gorm:"primaryKey;size:32"`
	Revision int64  `gorm:"primaryKey;autoIncrement:false"`
	Body     string
	Created  int64
	By       *string
}

func (revisionRow) TableName() string { return "revision" }

// Statuses of a saved job.
const (
	idle    = "idle"
	queued  = "queued"
	running = "running"
)

// failLimit is how many runs may fail in a row before the job is disabled.
const failLimit = 10

func opt(s string) *string {
	if s == "" {
		return nil
	}
	return &s
}

func micros(t time.Time) *int64 {
	if t.IsZero() {
		return nil
	}
	return new(t.UnixMicro())
}

func instant(m *int64) *time.Time {
	if m == nil {
		return nil
	}
	return new(time.UnixMicro(*m).UTC())
}

func text(s *string) string {
	if s == nil {
		return ""
	}
	return *s
}

func (r jobRow) saved() (out model.SavedSpec, err error) {
	if err := json.Unmarshal([]byte(r.Spec), &out.Spec); err != nil {
		return out, err
	}
	spec := &out.Spec
	out.SavedJob = model.SavedJob{
		ID: r.ID, Name: r.Name, Title: spec.Title, Revision: r.Revision, Enabled: r.Enabled, Priority: int(r.Priority),
		Country: text(r.Country), City: text(r.City), Schedule: spec.Schedule, Status: r.Status, Run: text(r.Run),
		Next: instant(r.Next), Last: instant(r.Last), RunsOK: r.RunsOk, RunsBad: r.RunsFailed, Streak: r.Streak,
		Error: text(r.Error), DisabledReason: text(r.DisabledReason),
		Created: time.UnixMicro(r.Created).UTC(), Updated: time.UnixMicro(r.Updated).UTC(),
	}
	return out, nil
}

// locked reads a job by name and keeps others from changing it until the
// transaction ends.
func locked(tx *gorm.DB, name string) (r jobRow, found bool, err error) {
	err = tx.Clauses(clause.Locking{Strength: "UPDATE"}).Where("name = ?", name).Take(&r).Error
	if errors.Is(err, gorm.ErrRecordNotFound) {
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
		j, err := r.saved()
		out = j.SavedJob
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

func save(tx *gorm.DB, spec model.Spec, by string) (jobRow, error) {
	r, found, err := locked(tx, spec.Name)
	if err != nil {
		return r, err
	}
	data, err := json.Marshal(spec)
	if err != nil {
		return r, err
	}
	now := time.Now()
	if !found {
		r = jobRow{ID: model.NewID(), Name: spec.Name, Created: now.UnixMicro(), Status: idle, Budget: "{}"}
	}
	was := struct {
		Schedule string `json:"schedule"`
	}{}
	if found {
		if err := json.Unmarshal([]byte(r.Spec), &was); err != nil {
			return r, err
		}
	}
	on := spec.On()
	if found && spec.Enabled == nil {
		on = r.Enabled // only a spec that says so enables a disabled job
	}
	changed := r.Spec != string(data)
	if !changed && r.Enabled == on {
		return r, nil
	}
	if changed {
		if err := verify(tx, spec); err != nil {
			return r, err
		}
	}
	if on && !r.Enabled {
		r.Streak, r.Backoff, r.Next = 0, nil, micros(spec.Next(now))
	}
	if on || r.DisabledReason == nil {
		r.Enabled, r.DisabledReason, r.Disabled = on, nil, nil
	}
	if changed {
		r.Revision++
		r.Updated, r.By = now.UnixMicro(), opt(by)
		r.Spec, r.Priority = string(data), int64(spec.Priority)
		r.Country, r.City = nil, nil
		if spec.Place != nil {
			r.Country, r.City = opt(spec.Place.Country), opt(spec.Place.City)
		}
		r.Stext = strings.ToLower(strings.Join(append([]string{spec.Name, spec.Title}, spec.Domains...), " "))
		if !found || was.Schedule != spec.Schedule {
			r.Next = micros(spec.Next(now))
		}
	}
	if err := tx.Save(&r).Error; err != nil || !changed {
		return r, err
	}
	if err := tx.Create(&revisionRow{Kind: "job", Subject: r.ID, Revision: r.Revision, Body: r.Spec, Created: r.Updated, By: r.By}).Error; err != nil {
		return r, err
	}
	if err := tx.Where("job = ?", r.ID).Delete(&jobTopicRow{}).Error; err != nil {
		return r, err
	}
	if err := tx.Where("job = ?", r.ID).Delete(&jobRuleRow{}).Error; err != nil {
		return r, err
	}
	if err := link(tx, r.ID, &spec); err != nil {
		return r, err
	}
	if err := linkDomains(tx, r.ID, &spec); err != nil {
		return r, err
	}
	topics := slices.Compact(slices.Sorted(slices.Values(spec.Topics)))
	for _, t := range topics {
		if err := tx.Create(&jobTopicRow{r.ID, t}).Error; err != nil {
			return r, err
		}
	}
	ids := map[string]bool{}
	for i, x := range spec.Rules {
		id := x.ID
		if id == "" || ids[id] {
			id = model.Errorf("", "rule[%d]", i).Message
		}
		ids[id] = true
		body, err := json.Marshal(x)
		if err != nil {
			return r, err
		}
		if err := tx.Create(&jobRuleRow{r.ID, id, cmp.Or(x.Status, model.Active), cmp.Or(x.Origin, model.Manual), opt(strings.Join(x.Takes(), ",")), string(body)}).Error; err != nil {
			return r, err
		}
	}
	return r, nil
}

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
		var spec model.Spec
		if err := json.Unmarshal([]byte(r.Spec), &spec); err != nil {
			return err
		}
		if on && !r.Enabled {
			r.Streak, r.Backoff = 0, nil
			r.Next = micros(spec.Next(time.Now()))
		}
		r.Enabled, r.DisabledReason, r.Disabled = on, nil, nil
		if err := tx.Save(&r).Error; err != nil {
			return err
		}
		j, err := r.saved()
		out = j.SavedJob
		return err
	})
	return out, err
}

func noJob(name string) error { return model.Errorf(model.KindNotFound, "no saved job %q", name) }

// SavedJob returns one saved job with its spec.
func (s *Store) SavedJob(ctx context.Context, name string) (model.SavedSpec, error) {
	var r jobRow
	err := s.db.WithContext(ctx).Where("name = ?", name).Take(&r).Error
	if errors.Is(err, gorm.ErrRecordNotFound) {
		return model.SavedSpec{}, noJob(name)
	}
	if err != nil {
		return model.SavedSpec{}, err
	}
	return r.saved()
}

// Missing lists those of the names that no job is saved under.
func (s *Store) Missing(ctx context.Context, names []string) ([]string, error) {
	var have []string
	if err := s.db.WithContext(ctx).Model(&jobRow{}).Where("name IN ?", names).Pluck("name", &have).Error; err != nil {
		return nil, err
	}
	return slices.DeleteFunc(slices.Clone(names), func(n string) bool { return slices.Contains(have, n) }), nil
}

// Runs returns a saved job's latest runs, newest first.
func (s *Store) Runs(ctx context.Context, job string, limit int) ([]model.JobView, error) {
	return views(s.db.WithContext(ctx).Where("job = ? AND data <> ''", job).Order("id DESC").Limit(limit))
}

// SavedJobs lists saved jobs by name, without their specs.
func (s *Store) SavedJobs(ctx context.Context, q model.SavedQuery) ([]model.SavedJob, error) {
	db := s.matching(s.db.WithContext(ctx), q).Order("name").Limit(q.Limit)
	if q.After != "" {
		db = db.Where("name > ?", q.After)
	}
	var rows []jobRow
	if err := db.Find(&rows).Error; err != nil {
		return nil, err
	}
	out := make([]model.SavedJob, 0, len(rows))
	for _, r := range rows {
		j, err := r.saved()
		if err != nil {
			return nil, err
		}
		out = append(out, j.SavedJob)
	}
	return out, nil
}

// QueueSaved makes the idle, enabled jobs that match due now, and says how
// many. The schedule starts them as there is room.
func (s *Store) QueueSaved(ctx context.Context, q model.SavedQuery) (int64, error) {
	res := s.matching(s.db.WithContext(ctx).Model(&jobRow{}), q).Where("enabled = ? AND status = ?", true, idle).
		Updates(map[string]any{"next": time.Now().UnixMicro(), "backoff": nil})
	return res.RowsAffected, res.Error
}

// MakeDue has an enabled job run as soon as there is room, and once more if it
// is under way. It reports false for a job that is disabled.
func (s *Store) MakeDue(ctx context.Context, name string) (bool, error) {
	res := s.db.WithContext(ctx).Model(&jobRow{}).Where("name = ? AND enabled = ?", name, true).
		Updates(map[string]any{"next": time.Now().UnixMicro(), "backoff": nil})
	return res.RowsAffected == 1, res.Error
}

// matching narrows a query to the jobs q describes, whatever their name.
func (s *Store) matching(db *gorm.DB, q model.SavedQuery) *gorm.DB {
	if q.Text != "" {
		esc := strings.NewReplacer(`\`, `\\`, "%", `\%`, "_", `\_`).Replace(strings.ToLower(q.Text))
		db = db.Where(`stext LIKE ? ESCAPE '\'`, "%"+esc+"%")
	}
	if len(q.Names) > 0 {
		db = db.Where("name IN ?", q.Names)
	}
	if q.Country != "" {
		db = db.Where("country = ?", strings.ToUpper(q.Country))
	}
	if q.Topic != "" {
		db = db.Where("id IN (?)", s.db.Model(&jobTopicRow{}).Select("job").Where("topic = ?", q.Topic))
	}
	if q.Status != "" {
		db = db.Where("status = ?", q.Status)
	}
	if q.Enabled != nil {
		db = db.Where("enabled = ?", *q.Enabled)
	}
	return db
}

// DeleteSaved forgets a saved job. Its past runs and their items stay.
func (s *Store) DeleteSaved(ctx context.Context, name string) error {
	return s.db.WithContext(ctx).Transaction(func(tx *gorm.DB) error {
		r, found, err := locked(tx, name)
		if err != nil {
			return err
		}
		if !found {
			return noJob(name)
		}
		if r.Status != idle {
			return model.Errorf(model.KindConflict, "job %q is %s; cancel run %s first", name, r.Status, text(r.Run))
		}
		for _, err := range []error{
			tx.Where("job = ?", r.ID).Delete(&jobTopicRow{}).Error,
			tx.Where("job = ?", r.ID).Delete(&jobRuleRow{}).Error,
			unlink(tx, r.ID),
			dropDomains(tx, r.ID),
			tx.Where("job = ?", r.ID).Delete(&lessonRow{}).Error,
			tx.Where("kind = 'job' AND subject = ?", r.ID).Delete(&revisionRow{}).Error,
			tx.Delete(&r).Error,
		} {
			if err != nil {
				return err
			}
		}
		return nil
	})
}

// ClaimDue takes the jobs whose schedule is due, while fewer than most jobs
// are under way. It also returns the claims made over a minute ago that never
// became a run, as when the claimer died; starting a run twice does nothing.
// The specs of one call have to fit in a message, so there may be more.
func (s *Store) ClaimDue(ctx context.Context, most int) ([]model.Claim, error) {
	now := time.Now()
	db := s.db.WithContext(ctx)
	var busy int64
	if err := db.Model(&jobRow{}).Where("status <> ?", idle).Count(&busy).Error; err != nil {
		return nil, err
	}
	var rows []jobRow
	if err := db.Where("status = ? AND queued < ?", queued, now.Add(-time.Minute).UnixMicro()).Order("queued").Limit(maxClaims).Find(&rows).Error; err != nil {
		return nil, err
	}
	size := 0
	for i, r := range rows {
		if size += len(r.Spec); size > maxClaimed && i > 0 {
			return claims(rows[:i])
		}
	}
	if room := min(most-int(busy), maxClaims); room > 0 {
		var due []jobRow
		err := db.Where("enabled = ? AND status = ? AND next <= ? AND (backoff IS NULL OR backoff <= ?)", true, idle, now.UnixMicro(), now.UnixMicro()).
			Order("priority DESC, next").Limit(room).Find(&due).Error
		if err != nil {
			return nil, err
		}
		for _, r := range due {
			if size += len(r.Spec); size > maxClaimed && len(rows) > 0 {
				break
			}
			var spec model.Spec
			if err := json.Unmarshal([]byte(r.Spec), &spec); err != nil {
				return nil, err
			}
			r.Run = new(model.NewID())
			res := db.Model(&jobRow{}).Where("id = ? AND status = ? AND next = ?", r.ID, idle, *r.Next).Updates(map[string]any{
				"status": queued, "queued": now.UnixMicro(), "scheduled": true, "run": *r.Run, "claim": *r.Run, "next": micros(spec.Next(now)),
			})
			if res.Error != nil {
				return nil, res.Error
			}
			if res.RowsAffected == 1 { // else another instance was first
				rows = append(rows, r)
			}
		}
	}
	return claims(rows)
}

// Limits of one ClaimDue, in jobs and in bytes.
const (
	maxClaims  = 200
	maxClaimed = 4 << 20
)

func claims(rows []jobRow) ([]model.Claim, error) {
	out := make([]model.Claim, 0, len(rows))
	for _, r := range rows {
		c := model.Claim{Run: text(r.Run)}
		if err := json.Unmarshal([]byte(r.Spec), &c.Spec); err != nil {
			return nil, err
		}
		out = append(out, c)
	}
	return out, nil
}

// Refuse ends a claim whose run could not be started.
func (s *Store) Refuse(ctx context.Context, c model.Claim, why error) error {
	return s.db.WithContext(ctx).Transaction(func(tx *gorm.DB) error {
		r, found, err := locked(tx, c.Spec.Name)
		if err != nil || !found || text(r.Run) != c.Run {
			return err
		}
		r.end(model.Failed, why.Error(), true)
		return tx.Save(&r).Error
	})
}

// end settles a run of the job.
func (r *jobRow) end(state model.State, why string, scheduled bool) {
	now := time.Now()
	r.Last = micros(now)
	if scheduled {
		r.ScheduleLast = r.Last
	}
	switch state {
	case model.Completed:
		r.RunsOk++
		if scheduled {
			r.ScheduleOk++
		}
		r.Streak, r.Error, r.Backoff = 0, nil, nil
	case model.Failed:
		r.RunsFailed++
		if scheduled {
			r.ScheduleFailed++
		}
		r.Streak++
		r.Error = opt(why)
		r.Backoff = micros(now.Add(min(time.Minute<<min(r.Streak, 12), 24*time.Hour)))
		if r.Streak >= failLimit && r.Enabled {
			r.Enabled, r.DisabledReason, r.Disabled = false, new("failed"), micros(now)
		}
	}
	r.Status, r.Queued, r.Claim, r.Run, r.Scheduled = idle, nil, nil, nil, false
}

// PutJob stores a run unless a newer copy is stored, and moves the saved job
// it is of along. The spec of a job that was submitted is saved with it.
func (s *Store) PutJob(ctx context.Context, j model.Job) error {
	data, err := json.Marshal(j)
	if err != nil {
		return err
	}
	return s.db.WithContext(ctx).Transaction(func(tx *gorm.DB) error {
		if err := tx.Clauses(clause.OnConflict{DoNothing: true}).Create(&runRow{ID: j.ID}).Error; err != nil {
			return err
		}
		var run runRow
		if err := tx.Clauses(clause.Locking{Strength: "UPDATE"}).Where("id = ?", j.ID).Take(&run).Error; err != nil {
			return err
		}
		if run.DataRev >= j.Revision {
			return nil
		}
		first := run.Data == ""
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
		if found {
			if first {
				run.Job, run.Revision = r.ID, r.Revision
			}
			switch over := model.State(run.Status).Terminal(); {
			case j.State.Terminal() && !over:
				if r.Run == nil || *r.Run == j.ID {
					r.end(j.State, j.Reason, j.Trigger == model.Scheduled)
				}
			case first:
				r.Status, r.Run, r.Queued, r.Claim = running, &j.ID, nil, nil
				r.Scheduled = j.Trigger == model.Scheduled
			}
			if err := tx.Save(&r).Error; err != nil {
				return err
			}
		}
		run.Status, run.Trigger, run.Started, run.Error = string(j.State), j.Trigger, j.Created.UnixMicro(), opt(j.Reason)
		if j.Finished != nil {
			run.Finished = micros(*j.Finished)
		}
		if st := j.Spec.Settings; st != nil && st.PageLimit != nil {
			run.PageLimit = int64(*st.PageLimit)
		}
		run.Data, run.DataRev = string(data), j.Revision
		return tx.Omit("pages", "items", "progress", "progress_rev", "report", "report_rev").Save(&run).Error
	})
}

// Unfinished lists the runs that are not over, as far as the database knows.
func (s *Store) Unfinished(ctx context.Context) (ids []string, err error) {
	err = s.db.WithContext(ctx).Model(&runRow{}).
		Where("status IN ? AND data <> ''", []string{string(model.Running), string(model.Paused)}).Order("id").Pluck("id", &ids).Error
	return ids, err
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
