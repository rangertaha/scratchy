package store

import (
	"context"
	"encoding/json"
	"maps"
	"slices"
	"strings"
	"time"

	"gorm.io/gorm"

	"github.com/rangertaha/scratchy/internal/model"
)

// kept is how many corrections there are of one field, the latest.
const kept = 10

// part is a field of a job, or of one of its extractors: a prop by its name, and anything
// else, such as the root, with a dot before it.
type part struct{ extractor, field string }

// partsOf takes the text of a spec apart.
func partsOf(spec string) (map[part]string, error) {
	out := map[part]string{}
	var job map[string]any
	if err := json.Unmarshal([]byte(spec), &job); err != nil {
		return nil, err
	}
	for k, v := range job {
		if k != "name" && k != "extractors" {
			out[part{"", k}] = written(v)
		}
	}
	for _, e := range objects(job["extractors"]) {
		name, _ := e["name"].(string)
		for k, v := range e {
			if k != "name" && k != "props" {
				out[part{name, "." + k}] = written(v)
			}
		}
		for _, p := range objects(e["props"]) {
			prop, _ := p["name"].(string)
			out[part{name, prop}] = written(p)
		}
	}
	return out, nil
}

func objects(v any) (out []map[string]any) {
	l, _ := v.([]any)
	for _, x := range l {
		if m, ok := x.(map[string]any); ok {
			out = append(out, m)
		}
	}
	return out
}

// correct writes down what is different in a job.
func correct(tx *gorm.DB, r Job, was, now, by string) error {
	before, err := partsOf(was)
	if err != nil {
		return err
	}
	after, err := partsOf(now)
	if err != nil {
		return err
	}
	var own []Extractor
	if err := ownExtractors(tx, r.Name).Select("id", "name").Find(&own).Error; err != nil {
		return err
	}
	ids := map[string]uint64{}
	for _, e := range own {
		ids[plain(e.Name)] = e.ID
	}
	all := maps.Clone(before)
	maps.Copy(all, after)
	at := time.Now().UnixNano()
	for _, p := range slices.SortedFunc(maps.Keys(all), func(a, b part) int {
		return strings.Compare(a.extractor+"/"+a.field, b.extractor+"/"+b.field)
	}) {
		if before[p] == after[p] {
			continue
		}
		c := Correction{Table: "job", Row: r.ID, Field: p.field, Previous: before[p], Current: after[p], Weight: 1, By: by, Created: at}
		if p.extractor != "" {
			c.Table, c.Row = "extractor", ids[p.extractor]
		}
		if err := tx.Create(&c).Error; err != nil {
			return err
		}
		var old []uint64
		q := tx.Model(&Correction{}).Where(map[string]any{"table": c.Table, "row": c.Row, "field": c.Field})
		if err := q.Order("id DESC").Offset(kept).Limit(1000).Pluck("id", &old).Error; err != nil {
			return err
		}
		if len(old) > 0 {
			if err := tx.Delete(&Correction{}, old).Error; err != nil {
				return err
			}
		}
	}
	return nil
}

// undo gives the fields that were corrected the values they had.
func undo(spec model.Spec, rows []Correction, names map[uint64]string) (out model.Spec, err error) {
	var job map[string]any
	if err := json.Unmarshal([]byte(written(lean(spec))), &job); err != nil {
		return out, err
	}
	set := func(m map[string]any, key, text string) error {
		delete(m, key)
		if text == "" {
			return nil
		}
		var v any
		err := json.Unmarshal([]byte(text), &v)
		m[key] = v
		return err
	}
	for _, c := range rows {
		if c.Table == "job" {
			if err := set(job, c.Field, c.Previous); err != nil {
				return out, err
			}
			continue
		}
		e := named(job, "extractors", names[c.Row])
		if field, ok := strings.CutPrefix(c.Field, "."); ok {
			if err := set(e, field, c.Previous); err != nil {
				return out, err
			}
			continue
		}
		p := named(e, "props", c.Field)
		clear(p)
		if c.Previous != "" {
			if err := json.Unmarshal([]byte(c.Previous), &p); err != nil {
				return out, err
			}
		}
	}
	// What has nothing left was not there before.
	for _, e := range objects(job["extractors"]) {
		filter(e, "props", 0)
	}
	filter(job, "extractors", 1)
	return out, json.Unmarshal([]byte(written(job)), &out)
}

// named finds an object in a list by its name, or adds it.
func named(in map[string]any, list, name string) map[string]any {
	for _, x := range objects(in[list]) {
		if x["name"] == name {
			return x
		}
	}
	x := map[string]any{"name": name}
	l, _ := in[list].([]any)
	in[list] = append(l, x)
	return x
}

// filter drops the objects of a list that have no more than so many fields.
func filter(in map[string]any, list string, fields int) {
	var left []any
	for _, x := range objects(in[list]) {
		if len(x) > fields {
			left = append(left, x)
		}
	}
	delete(in, list)
	if len(left) > 0 {
		in[list] = left
	}
}

// Revert undoes the last change of a job, or the last Revert.
func (s *Store) Revert(ctx context.Context, name string) (out model.SavedJob, err error) {
	err = s.db.WithContext(ctx).Transaction(func(tx *gorm.DB) error {
		r, found, err := locked(tx, name)
		if err != nil {
			return err
		}
		if !found {
			return noJob(name)
		}
		rows, _, err := corrections(tx, r, 1)
		if err != nil {
			return err
		}
		if len(rows) == 0 {
			return model.Errorf(model.KindNotFound, "job %q was not changed", name)
		}
		rows, names, err := corrections(tx.Where("created = ?", rows[0].Created), r, -1)
		if err != nil {
			return err
		}
		spec, err := specOf(tx, r)
		if err != nil {
			return err
		}
		if spec, err = undo(spec, rows, names); err != nil {
			return err
		}
		spec.Enabled = nil // whether it runs is not a matter of its rules
		if r, err = save(tx, spec, ""); err != nil {
			return err
		}
		out, err = savedJob(tx, r)
		return err
	})
	return out, err
}

// Corrections lists the latest changes of a saved job, by its id, and of its extractors.
func (s *Store) Corrections(ctx context.Context, job string, limit int) ([]model.Correction, error) {
	db := s.db.WithContext(ctx)
	var jobs []Job
	if err := db.Select("id", "name").Where("id = ?", number(job)).Find(&jobs).Error; err != nil || len(jobs) == 0 {
		return nil, err
	}
	rows, names, err := corrections(db, jobs[0], limit)
	if err != nil {
		return nil, err
	}
	out := make([]model.Correction, len(rows))
	for i, r := range rows {
		out[i] = model.Correction{Prop: r.Field, By: r.By, At: when(r.Created)}
		if r.Table == "extractor" {
			out[i].Extractor = names[r.Row]
		}
		for text, v := range map[string]*any{r.Previous: &out[i].Was, r.Current: &out[i].Now} {
			if text != "" {
				if err := json.Unmarshal([]byte(text), v); err != nil {
					return nil, err
				}
			}
		}
	}
	return out, nil
}

// corrections reads those of a job and its extractors, whose names it returns by their ids.
func corrections(db *gorm.DB, r Job, limit int) (rows []Correction, names map[uint64]string, err error) {
	var own []Extractor
	if err := ownExtractors(db.Session(&gorm.Session{NewDB: true}), r.Name).Select("id", "name").Find(&own).Error; err != nil {
		return nil, nil, err
	}
	names, ids := map[uint64]string{}, []uint64{}
	for _, e := range own {
		names[e.ID] = plain(e.Name)
		ids = append(ids, e.ID)
	}
	err = db.Where(`("table" = 'job' AND "row" = ?) OR ("table" = 'extractor' AND "row" IN ?)`, r.ID, ids).Order("id DESC").Limit(limit).Find(&rows).Error
	return rows, names, err
}
