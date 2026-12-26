package store

import (
	"encoding/json"
	"slices"
	"strings"

	"gorm.io/gorm"

	"github.com/rangertaha/scratchy/internal/model"
	"github.com/rangertaha/scratchy/internal/topics"
)

// written is a value in JSON.
func written(v any) string {
	data, _ := json.Marshal(v)
	return string(data)
}

// codeOf is the code of a topic. A name that is no longer known stays as it is.
func codeOf(l *topics.List, name string) string {
	if t, ok := l.Find(name); ok {
		return t.Code
	}
	return name
}

// nameOf is the other way round. A code stays when its name finds another topic.
func nameOf(l *topics.List, code string) string {
	if t, ok := l.Get(code); ok && codeOf(l, t.Name) == code {
		return t.Name
	}
	return code
}

// tidy brings a spec into the form that the database gives back, so that two can be
// compared. Whether the job is enabled is no part of it.
func tidy(l *topics.List, s model.Spec) model.Spec {
	s.Enabled = nil
	names := make([]string, len(s.Topics))
	for i, n := range s.Topics {
		names[i] = nameOf(l, codeOf(l, n))
	}
	slices.Sort(names)
	s.Topics = slices.Compact(names)
	if s.Settings != nil && *s.Settings == (model.Settings{}) {
		s.Settings = nil
	}
	if s.Place != nil && *s.Place == (model.Place{}) {
		s.Place = nil
	}
	return s
}

// textOf is a spec in JSON, the same for all that mean the same.
func textOf(l *topics.List, s model.Spec) string { return written(lean(tidy(l, s))) }

// lean leaves out what is empty.
func lean(v any) any {
	var x any
	if json.Unmarshal([]byte(written(v)), &x) != nil {
		return v
	}
	var strip func(any) any
	strip = func(x any) any {
		switch x := x.(type) {
		case map[string]any:
			for k, v := range x {
				v = strip(v)
				l, list := v.([]any)
				if v == nil || (list && len(l) == 0) {
					delete(x, k)
				} else {
					x[k] = v
				}
			}
		case []any:
			for i, v := range x {
				x[i] = strip(v)
			}
		}
		return x
	}
	return strip(x)
}

// fill takes a spec over into the job's columns.
func (r *Job) fill(l *topics.List, s model.Spec) {
	s = tidy(l, s)
	r.Name, r.Title, r.Description, r.Lang, r.Place = s.Name, s.Title, s.Description, s.Lang, s.Place
	r.Priority, r.Schedule, r.Hosts, r.DomainLists = int64(s.Priority), s.Schedule, s.Domains, s.DomainLists
	r.StartURLs, r.Rules, r.Settings, r.Topics = s.StartURLs, s.Rules, s.Settings, nil
	for _, n := range s.Topics {
		if r.Topics == nil {
			r.Topics = map[string]float64{}
		}
		r.Topics[codeOf(l, n)] = 1
	}
}

// specsOf puts the specs of jobs together again, with their own extractors.
func specsOf(db *gorm.DB, jobs []Job) ([]model.Spec, error) {
	l, err := allTopics(db)
	if err != nil {
		return nil, err
	}
	out, at, ids := make([]model.Spec, len(jobs)), map[uint64]int{}, make([]uint64, len(jobs))
	for i, r := range jobs {
		at[r.ID], ids[i] = i, r.ID
		s := model.Spec{Name: r.Name, Title: r.Title, Description: r.Description, Lang: r.Lang, Place: r.Place, Priority: int(r.Priority), Schedule: r.Schedule,
			Domains: r.Hosts, DomainLists: r.DomainLists, StartURLs: r.StartURLs, Rules: r.Rules, Settings: r.Settings}
		if !r.Enabled {
			s.Enabled = new(false)
		}
		for code := range r.Topics {
			s.Topics = append(s.Topics, nameOf(l, code))
		}
		on := s.Enabled
		s = tidy(l, s)
		s.Enabled = on
		out[i] = s
	}
	for part := range slices.Chunk(ids, 500) {
		var rows []struct {
			Extractor `gorm:"embedded"`
			JobID     uint64
		}
		if err := db.Table("extractor").Select("extractor.*, extractors.job_id AS job_id").Joins("JOIN extractors ON extractors.extractor_id = extractor.id").
			Where("extractors.job_id IN ? AND extractor.name LIKE '%/%'", part).Order("extractors.job_id, extractors.weight DESC").Find(&rows).Error; err != nil {
			return nil, err
		}
		for _, x := range rows {
			s := &out[at[x.JobID]]
			s.Extractors = append(s.Extractors, x.extractor())
		}
	}
	return out, nil
}

func specOf(db *gorm.DB, r Job) (model.Spec, error) {
	l, err := specsOf(db, []Job{r})
	if err != nil {
		return model.Spec{}, err
	}
	return l[0], nil
}

// own is the name in the database of an extractor of a job, and plain what the job
// calls it.
func own(job, name string) string { return job + "/" + name }

func plain(name string) string { return name[strings.LastIndex(name, "/")+1:] }

func (r Extractor) extractor() model.Extractor {
	return model.Extractor{Name: plain(r.Name), ItemType: r.ItemType, Extends: r.Extends, Root: r.Root, Unique: r.Unique, Use: r.Use, Selectors: r.Steps, Props: r.Props}
}

func (r *Extractor) fill(e model.Extractor) {
	r.ItemType, r.Extends, r.Root, r.Unique, r.Use, r.Steps, r.Props = e.ItemType, e.Extends, e.Root, e.Unique, e.Use, e.Selectors, e.Props
}

// putExtractors saves the extractors of a job and links them, the first with the most
// weight. One that the job no longer has loses its link, and stays for its corrections.
func putExtractors(tx *gorm.DB, r Job, list []model.Extractor, by string) error {
	var old []Extractor
	if err := ownExtractors(tx, r.Name).Find(&old).Error; err != nil {
		return err
	}
	var links []Extractors
	for i, e := range list {
		x := Extractor{Name: own(r.Name, e.Name)}
		if j := slices.IndexFunc(old, func(o Extractor) bool { return o.Name == x.Name }); j >= 0 {
			x = old[j]
		}
		if x.ID == 0 || written(lean(x.extractor())) != written(lean(e)) {
			x.Revision++
			x.By = opt(by)
			x.fill(e)
			if err := tx.Save(&x).Error; err != nil {
				return err
			}
		}
		links = append(links, Extractors{JobID: r.ID, ExtractorID: x.ID, Weight: float64(1 + len(list) - i)})
	}
	if err := tx.Where("job_id = ?", r.ID).Delete(&Extractors{}).Error; err != nil {
		return err
	}
	if len(links) == 0 {
		return nil
	}
	return tx.Create(&links).Error
}

// ownExtractors selects the extractors of a job. Names go by the index: / comes before 0.
func ownExtractors(tx *gorm.DB, job string) *gorm.DB {
	if tx.Name() == "sqlite" {
		return tx.Where("name > ? AND name < ?", job+"/", job+"0")
	}
	return tx.Where("name LIKE ? ESCAPE '!'", like(job+"/")+"%")
}

// like escapes a text for LIKE ... ESCAPE '!'.
func like(s string) string { return strings.NewReplacer("!", "!!", "%", "!%", "_", "!_").Replace(s) }
