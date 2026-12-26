package store

import (
	"encoding/json"
	"fmt"
	"slices"
	"strconv"
	"strings"
	"time"

	"gorm.io/gorm"

	"github.com/rangertaha/scratchy/internal/model"
)

// oldTables are the tables that a database had when its items were in a table items.
var oldTables = []string{
	"job", "job_topic", "job_rule", "revision", "pattern", "selector", "extractor", "job_selector", "job_extractor", "job_pattern",
	"run", "items", "item_type", "correction", "verdict", "domain", "job_domain", "url_pattern", "domain_metric", "topic", "domain_topic",
	"file", "file_url", "item_file", "lesson", "selector_fit", "model", "setting", "standard", "standard_type", "standard_prop",
}

// aside is the schema in PostgreSQL that the old tables are left in.
const aside = "scratchy_old"

// keepCopy copies an SQLite database to a file next to it, before it is changed. In
// PostgreSQL the old tables stay.
func keepCopy(db *gorm.DB) error {
	if db.Name() != "sqlite" {
		return nil
	}
	var file string
	if err := db.Raw("SELECT file FROM pragma_database_list WHERE name = 'main'").Scan(&file).Error; err != nil || file == "" {
		return err
	}
	return db.Exec("VACUUM INTO ?", file+".before-upgrade-"+time.Now().Format("20060102-150405")).Error
}

// upgrade makes the tables of today and copies what there was, but for the
// items, what was corrected in them, and older versions. Vectors are made again behind
// the crawl.
func upgrade(tx *gorm.DB) error {
	u := upgrader{tx: tx, prefix: "old_", jobs: map[string]Job{}}
	if tx.Name() == "postgres" {
		if err := tx.Exec("SELECT pg_advisory_xact_lock(7411)").Error; err != nil {
			return err
		}
		if !tx.Migrator().HasTable("items") { // another instance was first
			return nil
		}
		u.prefix = aside + "."
		if err := tx.Exec("CREATE SCHEMA IF NOT EXISTS " + aside).Error; err != nil {
			return err
		}
	}
	for _, t := range oldTables {
		if !tx.Migrator().HasTable(t) {
			continue
		}
		if err := u.moveAside(t); err != nil {
			return err
		}
		u.have = append(u.have, t)
	}
	if err := tx.AutoMigrate(tables...); err != nil {
		return err
	}
	for _, step := range []struct {
		what string
		do   func() error
	}{
		{"id", u.id}, {"topics", u.topics}, {"types", u.types}, {"shared parts", u.shared}, {"sites", u.sites},
		{"jobs", u.savedJobs}, {"runs", u.pastRuns},
	} {
		if err := step.do(); err != nil {
			return fmt.Errorf("upgrade the %s: %w", step.what, err)
		}
	}
	if tx.Name() == "postgres" {
		return nil // they stay where they are
	}
	for _, t := range u.have {
		if err := tx.Exec("DROP TABLE " + u.prefix + t).Error; err != nil {
			return err
		}
	}
	return nil
}

type upgrader struct {
	tx     *gorm.DB
	prefix string
	have   []string
	jobs   map[string]Job // by their old ids
}

func (u upgrader) moveAside(t string) error {
	if u.tx.Name() == "postgres" {
		return u.tx.Exec(fmt.Sprintf(`ALTER TABLE "%s" SET SCHEMA %s`, t, aside)).Error
	}
	var indexes []string
	if err := u.tx.Raw("SELECT name FROM sqlite_master WHERE type = 'index' AND tbl_name = ? AND sql IS NOT NULL", t).Scan(&indexes).Error; err != nil {
		return err
	}
	for _, i := range indexes { // the new tables have some of the same name
		if err := u.tx.Exec(fmt.Sprintf(`DROP INDEX "%s"`, i)).Error; err != nil {
			return err
		}
	}
	return u.tx.Exec(fmt.Sprintf(`ALTER TABLE "%s" RENAME TO "%s%s"`, t, u.prefix, t)).Error
}

// read reads an old table, or nothing if there was none.
func (u upgrader) read(t string, into any, where ...any) error {
	if !slices.Contains(u.have, t) {
		return nil
	}
	return u.tx.Table(u.prefix+t).Find(into, where...).Error
}

// each reads an old table in parts, by a column that tells its rows apart.
func each[T any](u upgrader, t, by string, last func(T) any, do func([]T) error) error {
	const size = 500
	if !slices.Contains(u.have, t) {
		return nil
	}
	var after any
	for {
		var rows []T
		q := u.tx.Table(u.prefix + t).Order(by).Limit(size)
		if after != nil {
			q = q.Where(by+" > ?", after)
		}
		if err := q.Find(&rows).Error; err != nil {
			return err
		}
		if err := do(rows); err != nil {
			return err
		}
		if len(rows) < size {
			return nil
		}
		after = last(rows[len(rows)-1])
	}
}

// Times were microseconds.
func nanosOf(micros int64) int64 { return micros * 1000 }

// id keeps the end of the database's id, by which a cluster knows it.
func (u upgrader) id() error {
	old, err := u.given("id")
	if err != nil || len(old) == 0 || len(old[0]) < digits || u.tx.Name() != "sqlite" {
		return err
	}
	n, err := strconv.ParseInt(old[0][len(old[0])-digits:], 16, 32)
	if err != nil {
		return nil // it gets a new one
	}
	return setID(u.tx, n)
}

func (u upgrader) topics() error {
	if err := firstTopics(u.tx); err != nil {
		return err
	}
	var rows []struct {
		Code, Name, Definition, Retired, Labels string
		Parent                                  *string
		Level                                   int
	}
	if err := u.read("topic", &rows, "code LIKE ?", model.OwnTopic+"%"); err != nil {
		return err
	}
	l := make([]model.Topic, len(rows))
	for i, r := range rows {
		l[i] = model.Topic{Code: r.Code, Name: r.Name, Definition: r.Definition, Retired: r.Retired, Parent: text(r.Parent), Level: r.Level}
		if r.Labels != "" && r.Labels != "{}" {
			if err := json.Unmarshal([]byte(r.Labels), &l[i].Labels); err != nil {
				return err
			}
		}
	}
	return putTopics(u.tx, l)
}

// oldPart is a type or a shared part as it was stored.
type oldPart struct {
	Name, Body                 string
	Revision, Created, Updated int64
	By                         *string
}

// given are the names of what came with scratchy and was added once.
func (u upgrader) given(setting string) ([]string, error) {
	var rows []struct{ Value string }
	if err := u.read("setting", &rows, "name = ?", setting); err != nil || len(rows) == 0 {
		return nil, err
	}
	return strings.Fields(rows[0].Value), nil
}

func (u upgrader) types() error {
	var rows []oldPart
	if err := u.read("item_type", &rows); err != nil {
		return err
	}
	names, err := u.given("types")
	if err != nil {
		return err
	}
	for _, r := range rows {
		var t model.ItemType
		if err := json.Unmarshal([]byte(r.Body), &t); err != nil {
			return err
		}
		x := ItemType{Revision: max(r.Revision, 1), Created: nanosOf(r.Created), Updated: nanosOf(r.Updated)}
		x.fill(t)
		if err := u.tx.Create(&x).Error; err != nil {
			return err
		}
	}
	for _, n := range names {
		if slices.ContainsFunc(rows, func(r oldPart) bool { return r.Name == n }) {
			continue
		}
		if err := remember(u.tx, "item_type", n, 0); err != nil {
			return err
		}
	}
	return nil
}

func (u upgrader) shared() error {
	made, err := u.given("extractors")
	if err != nil {
		return err
	}
	for _, kind := range kinds {
		var rows []oldPart
		if err := u.read(sharedTables[kind].table, &rows); err != nil {
			return err
		}
		for _, r := range rows {
			var row any
			made = slices.DeleteFunc(made, func(n string) bool { return kind == kindExtractor && n == r.Name })
			created, updated := nanosOf(r.Created), nanosOf(r.Updated)
			switch kind {
			case kindPatterns:
				var p model.PatternSet
				if err := json.Unmarshal([]byte(r.Body), &p); err != nil {
					return err
				}
				row = &Pattern{Name: r.Name, Revision: r.Revision, By: r.By, Description: p.Description, Match: p.Match, Created: created, Updated: updated}
			case kindSelectors:
				var s model.SelectorSet
				if err := json.Unmarshal([]byte(r.Body), &s); err != nil {
					return err
				}
				row = &Selector{Name: r.Name, Revision: r.Revision, By: r.By, Description: s.Description, Steps: s.Selectors, Created: created, Updated: updated}
			default:
				var e model.Extractor
				if err := json.Unmarshal([]byte(r.Body), &e); err != nil {
					return err
				}
				x := &Extractor{Name: r.Name, Revision: r.Revision, By: r.By, Created: created, Updated: updated}
				if strings.Contains(r.Name, "/") {
					return fmt.Errorf("the shared extractor %q cannot have a / in its name any more: rename it with the version you had, and upgrade again", r.Name)
				}
				x.fill(e)
				row = x
			}
			if err := u.tx.Create(row).Error; err != nil {
				return err
			}
		}
	}
	for _, n := range made {
		if err := remember(u.tx, "extractor", n, 0); err != nil {
			return err
		}
	}
	return nil
}

func (u upgrader) sites() error {
	type site struct {
		Name    string
		Created int64
	}
	if err := each(u, "domain", "name", func(r site) any { return r.Name }, func(l []site) error {
		rows := make([]Domain, len(l))
		for i, r := range l {
			rows[i] = Domain{Name: r.Name, Created: nanosOf(r.Created)}
		}
		if len(rows) == 0 {
			return nil
		}
		return u.tx.Create(&rows).Error
	}); err != nil {
		return err
	}
	var names []string
	if !slices.Contains(u.have, "url_pattern") {
		return nil
	}
	if err := u.tx.Table(u.prefix+"url_pattern").Distinct().Pluck("domain", &names).Error; err != nil {
		return err
	}
	for part := range slices.Chunk(names, 200) {
		var l []struct {
			Domain, Pattern, Example string
			Pages, Items, Updated    int64
		}
		if err := u.read("url_pattern", &l, "domain IN ?", part); err != nil {
			return err
		}
		ids, err := addDomains(u.tx, part)
		if err != nil {
			return err
		}
		rows := make([]URLPattern, 0, len(l))
		for _, r := range l {
			if ids[r.Domain] > 0 {
				rows = append(rows, URLPattern{DomainID: ids[r.Domain], Pattern: r.Pattern, Example: r.Example, Updated: nanosOf(r.Updated),
					Metrics: map[string]float64{"pages": float64(r.Pages), "items": float64(r.Items)}})
			}
		}
		if len(rows) == 0 {
			continue
		}
		if err := u.tx.CreateInBatches(rows, 200).Error; err != nil {
			return err
		}
	}
	return nil
}

type oldJob struct {
	ID, Name, Spec, Status     string
	Revision, Created, Updated int64
	By, Run                    *string
	Enabled                    bool
	Next, Backoff              *int64
}

func (u upgrader) savedJobs() error {
	l, err := allTopics(u.tx)
	if err != nil {
		return err
	}
	return each(u, "job", "id", func(r oldJob) any { return r.ID }, func(rows []oldJob) error {
		for _, r := range rows {
			var spec model.Spec
			if err := json.Unmarshal([]byte(r.Spec), &spec); err != nil {
				return fmt.Errorf("job %q: %w", r.Name, err)
			}
			for _, e := range spec.Extractors {
				if e.Name == "" || strings.Contains(e.Name, "/") {
					return fmt.Errorf("the extractor %q of job %q needs a name without /: rename it with the version you had, and upgrade again", e.Name, r.Name)
				}
			}
			j := Job{Revision: r.Revision, Enabled: r.Enabled, Status: r.Status, Created: nanosOf(r.Created), Updated: nanosOf(r.Updated)}
			j.fill(l, spec)
			j.Name = r.Name
			for _, n := range []*int64{r.Next, r.Backoff} {
				if n != nil && r.Next != nil {
					j.Next = max(j.Next, nanosOf(*n))
				}
			}
			if err := u.tx.Omit("Runs", "Domains", "Patterns", "Selectors", "Extractors").Create(&j).Error; err != nil {
				return err
			}
			for _, err := range []error{putExtractors(u.tx, j, spec.Extractors, text(r.By)), link(u.tx, j.ID, &spec), linkDomains(u.tx, j.ID, &spec)} {
				if err != nil {
					return fmt.Errorf("job %q: %w", r.Name, err)
				}
			}
			u.jobs[r.ID] = j
			if r.Status == queued && r.Run != nil {
				if id, ok := model.ParseID(*r.Run); ok {
					if err := u.tx.Create(&Run{ID: id, JobID: j.ID, Status: queued, Trigger: model.Scheduled, StartTime: time.Now().UnixNano()}).Error; err != nil {
						return err
					}
				}
			}
		}
		return nil
	})
}

type oldRun struct {
	ID, Job, Status, Trigger, Data, Progress, Report string
	Revision, Started, Pages, Items                  int64
	Finished                                         *int64
	Error                                            *string
	DataRev, ProgressRev, ReportRev                  uint64
}

func (u upgrader) pastRuns() error {
	kept := map[string]Job{}
	return each(u, "run", "id", func(r oldRun) any { return r.ID }, func(rows []oldRun) error {
		for _, r := range rows {
			id, ok := model.ParseID(r.ID)
			if !ok || r.Data == "" { // it never was one
				continue
			}
			x := Run{ID: id, Status: r.Status, Trigger: r.Trigger, StartTime: nanosOf(r.Started), Error: text(r.Error),
				Metrics: map[string]float64{"pages": float64(r.Pages), "items": float64(r.Items)},
				State:   &RunState{JobRev: r.DataRev, StatsRev: r.ProgressRev, ReportRev: r.ReportRev}}
			if r.Finished != nil {
				x.EndTime = new(nanosOf(*r.Finished))
			}
			for text, part := range map[string]any{r.Data: &x.State.Job, r.Progress: &x.State.Stats, r.Report: &x.State.Report} {
				if text == "" {
					continue
				}
				if err := json.Unmarshal([]byte(text), part); err != nil {
					return fmt.Errorf("run %s: %w", r.ID, err)
				}
			}
			j, ok := u.jobs[r.Job]
			if name := x.State.Job.Spec.Name; !ok {
				if j, ok = kept[name]; !ok {
					var found bool
					var err error
					if j, found, err = locked(u.tx, name); err != nil {
						return err
					}
					if !found {
						if j, err = keep(u.tx, x.State.Job.Spec); err != nil {
							return err
						}
					}
					kept[name] = j
				}
			}
			x.JobID = j.ID
			if err := u.tx.Create(&x).Error; err != nil {
				return fmt.Errorf("run %s: %w", r.ID, err)
			}
		}
		return nil
	})
}
