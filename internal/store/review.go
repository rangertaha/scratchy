package store

import (
	"cmp"
	"context"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"maps"
	"reflect"
	"slices"
	"strings"
	"time"

	"gorm.io/gorm"
	"gorm.io/gorm/clause"

	"github.com/rangertaha/scratchy/internal/embed"
	"github.com/rangertaha/scratchy/internal/extract"
	"github.com/rangertaha/scratchy/internal/learn"
	"github.com/rangertaha/scratchy/internal/model"
)

// correctionRow is a value that was extracted wrongly from a page and what it
// should have been, in JSON. The id is of the page, the extractor, the prop and
// the wrong value, so the next run that reads the same gets it right.
type correctionRow struct {
	ID      string `gorm:"primaryKey;size:64"`
	Job     string `gorm:"index;size:32"`
	Item    string
	URL     string
	Prop    string
	Was     string
	Now     string
	By      *string
	Created int64 `gorm:"index"`
}

func (correctionRow) TableName() string { return "correction" }

// verdictRow is what was said of an item, by its page, extractor and values. It
// goes for the same item in later runs too.
type verdictRow struct {
	ID      string `gorm:"primaryKey;size:64"`
	Status  string
	By      *string
	Created int64
}

func (verdictRow) TableName() string { return "verdict" }

func hash(parts ...string) string {
	h := sha256.New()
	for _, p := range parts {
		_, _ = h.Write([]byte(p))
		_, _ = h.Write([]byte{0})
	}
	return hex.EncodeToString(h.Sum(nil))
}

func written(v any, ok bool) string {
	if !ok {
		return ""
	}
	data, _ := json.Marshal(v)
	return string(data)
}

// recall applies what is known of an item from reviews of the same page.
func recall(db *gorm.DB, r *itemRow, values map[string]any) error {
	var ids []string
	for _, k := range slices.Sorted(maps.Keys(values)) {
		ids = append(ids, hash(r.URL, r.Item, k, written(values[k], true)))
	}
	if len(ids) > 0 {
		var fixes []correctionRow
		if err := db.Where("id IN ?", ids).Find(&fixes).Error; err != nil {
			return err
		}
		if len(fixes) > 0 {
			values = maps.Clone(values)
		}
		for _, f := range fixes {
			if err := set(values, f.Prop, f.Now); err != nil {
				return err
			}
		}
		if len(fixes) > 0 {
			r.Data = written(values, true)
		}
	}
	var v verdictRow
	err := db.Where("id = ?", hash(r.URL, r.Item, r.Data)).Take(&v).Error
	if errors.Is(err, gorm.ErrRecordNotFound) {
		return nil
	}
	r.Status, r.ReviewedBy, r.Reviewed = v.Status, v.By, v.Created
	return err
}

func set(values map[string]any, prop, now string) error {
	if now == "" {
		delete(values, prop)
		return nil
	}
	var v any
	if err := json.Unmarshal([]byte(now), &v); err != nil {
		return err
	}
	values[prop] = v
	return nil
}

func noItem(seq uint64) error { return model.Errorf(model.KindNotFound, "no item %d", seq) }

// Item returns an item with its corrections and the types of its props.
func (s *Store) Item(ctx context.Context, seq uint64) (model.Reviewed, error) {
	db := s.db.WithContext(ctx)
	var r itemRow
	if err := db.Omit("vector").Where("seq = ?", seq).Take(&r).Error; err != nil {
		if errors.Is(err, gorm.ErrRecordNotFound) {
			err = noItem(seq)
		}
		return model.Reviewed{}, err
	}
	rec, err := r.record()
	if err != nil {
		return model.Reviewed{}, err
	}
	out := model.Reviewed{Record: rec, Types: map[string]string{}}
	props, _, err := propsOf(db, r)
	if err != nil {
		return out, err
	}
	for _, p := range props {
		out.Types[p.Name] = cmp.Or(p.Type, "string")
	}
	if r.Fixes == "" {
		return out, nil
	}
	err = json.Unmarshal([]byte(r.Fixes), &out.Corrections)
	return out, err
}

// typeOf returns the type of an item, if it has one.
func typeOf(db *gorm.DB, r itemRow) (t model.ItemType, ok bool, err error) {
	if r.Type == "" {
		return t, false, nil
	}
	var row itemTypeRow
	if err := db.Select("body").Where("name = ?", r.Type).Take(&row).Error; err != nil {
		if errors.Is(err, gorm.ErrRecordNotFound) {
			err = nil
		}
		return t, false, err
	}
	return t, true, json.Unmarshal([]byte(row.Body), &t)
}

// propsOf returns the props of an item's extractor, as its run had them, with
// those its type has besides, and the saved job. The extractor that takes everything has none.
func propsOf(db *gorm.DB, r itemRow) (props []model.Prop, job string, err error) {
	var run runRow
	if err := db.Select("job", "data").Where("id = ?", r.Job).Take(&run).Error; err != nil {
		if errors.Is(err, gorm.ErrRecordNotFound) {
			err = nil
		}
		return nil, "", err
	}
	var j model.Job
	if run.Data != "" {
		if err := json.Unmarshal([]byte(run.Data), &j); err != nil {
			return nil, "", err
		}
	}
	for _, e := range j.Spec.Extractors {
		if e.Name != r.Item {
			continue
		}
		props := slices.Clone(e.Props)
		t, _, err := typeOf(db, r)
		if err != nil {
			return nil, "", err
		}
		for _, p := range t.Props {
			if !slices.ContainsFunc(props, func(x model.Prop) bool { return x.Name == p.Name }) {
				props = append(props, model.Prop{Name: p.Name, Type: p.Type, Required: p.Required})
			}
		}
		return props, run.Job, nil
	}
	return nil, run.Job, nil
}

// Review says whether an item is right and corrects its values; a nil value
// takes a prop away. Correcting an item makes it valid unless told otherwise.
// An agent cannot overrule a person.
func (s *Store) Review(ctx context.Context, seq uint64, in model.Review, by string) (out model.Reviewed, err error) {
	if !slices.Contains([]string{"", model.Valid, model.Bad}, in.Status) || (in.Status == "" && len(in.Values) == 0) {
		return out, model.Invalid("status should be %s or %s", model.Valid, model.Bad)
	}
	err = s.db.WithContext(ctx).Transaction(func(tx *gorm.DB) error {
		var r itemRow
		q := tx.Omit("vector")
		if tx.Name() == "postgres" {
			q = q.Clauses(clause.Locking{Strength: "UPDATE"})
		}
		if err := q.Where("seq = ?", seq).Take(&r).Error; err != nil {
			if errors.Is(err, gorm.ErrRecordNotFound) {
				err = noItem(seq)
			}
			return err
		}
		if by == Agent && r.Reviewed > 0 && r.ReviewedBy == nil {
			return model.Errorf(model.KindConflict, "a person has reviewed item %d; only a person can change that", seq)
		}
		values := map[string]any{}
		if err := json.Unmarshal([]byte(r.Data), &values); err != nil {
			return err
		}
		props, job, err := propsOf(tx, r)
		if err != nil {
			return err
		}
		kind, ok, err := typeOf(tx, r)
		if err != nil {
			return err
		}
		var fixes []model.Correction
		if r.Fixes != "" {
			if err := json.Unmarshal([]byte(r.Fixes), &fixes); err != nil {
				return err
			}
		}
		now := time.Now().UTC()
		for _, name := range slices.Sorted(maps.Keys(in.Values)) {
			v := in.Values[name]
			i := slices.IndexFunc(props, func(p model.Prop) bool { return p.Name == name })
			was, had := values[name]
			switch {
			case i < 0 && len(props) > 0:
				names := make([]string, len(props))
				for j, p := range props {
					names[j] = p.Name
				}
				return model.Invalid("%s has no prop %q; it has %s", r.Item, name, strings.Join(names, ", "))
			case i < 0 && !had:
				return model.Invalid("the item has no %q", name)
			case v == nil && i >= 0 && props[i].Required:
				return model.Invalid("%s is required; if there is none on the page, mark the item %s", name, model.Bad)
			case v != nil && i >= 0:
				if v, err = extract.Conform(props[i], v); err != nil {
					return err
				}
			}
			if (v == nil && !had) || (had && reflect.DeepEqual(was, v)) {
				continue
			}
			if v == nil {
				delete(values, name)
			} else {
				values[name] = v
			}
			// What counts is the value from the page, not one put in between.
			first := was
			if j := slices.IndexFunc(fixes, func(c model.Correction) bool { return c.Prop == name }); j >= 0 {
				first = fixes[j].Was
				fixes = slices.Delete(fixes, j, j+1)
			}
			id := hash(r.URL, r.Item, name, written(first, first != nil))
			if reflect.DeepEqual(first, v) { // back to what the page gave
				if err := tx.Where("id = ?", id).Delete(&correctionRow{}).Error; err != nil {
					return err
				}
				continue
			}
			fixes = append(fixes, model.Correction{Prop: name, Was: first, Now: v, By: by, At: now})
			if err := tx.Clauses(clause.OnConflict{UpdateAll: true}).Create(&correctionRow{
				ID: id, Job: job, Item: r.Item, URL: r.URL, Prop: name,
				Was: written(first, first != nil), Now: written(v, v != nil), By: opt(by), Created: now.UnixMicro(),
			}).Error; err != nil {
				return err
			}
		}
		status := cmp.Or(in.Status, model.Valid)
		if ok && status == model.Valid && len(in.Values) > 0 {
			for _, p := range kind.Props {
				_, changed := in.Values[p.Name]
				if wrong := extract.Problems(model.ItemType{Props: []model.TypeProp{p}}, values); changed && len(wrong) > 0 {
					return model.Invalid("%s: %s", kind.Name, wrong[0])
				}
			}
		}
		data := written(values, true)
		change := map[string]any{"status": status, "reviewed_by": opt(by), "reviewed": now.UnixMicro(), "data": data, "fixes": written(fixes, len(fixes) > 0)}
		if data != r.Data {
			change["embedding"], change["vector"], change["typed"] = "", nil, 0
		}
		if err := tx.Model(&itemRow{}).Where("seq = ?", seq).Updates(change).Error; err != nil {
			return err
		}
		if err := tx.Clauses(clause.OnConflict{UpdateAll: true}).Create(&verdictRow{hash(r.URL, r.Item, data), status, opt(by), now.UnixMicro()}).Error; err != nil {
			return err
		}
		return mark(tx, []string{r.Domain})
	})
	if err != nil {
		return out, err
	}
	return s.Item(ctx, seq)
}

// oddFrom is how many of the latest items are compared to find odd ones.
const oddFrom = 2000

// ToReview lists items nobody has reviewed, the latest first or, for odd, those
// least like the rest of their site.
func (s *Store) ToReview(ctx context.Context, f model.ReviewFilter) ([]model.Hit, error) {
	db := s.db.WithContext(ctx)
	q := db.Model(&itemRow{}).Where("status = ''")
	if f.Job != "" {
		q = q.Where("job IN (?)", db.Model(&runRow{}).Select("run.id").Joins("JOIN job ON job.id = run.job").Where("job.name = ?", f.Job))
	}
	if f.Domain != "" {
		q = q.Where("domain = ?", f.Domain)
	}
	if f.Item != "" {
		q = q.Where("item = ?", f.Item)
	}
	if f.Type != "" {
		q = q.Where("type = ?", f.Type)
	}
	if f.Problems {
		q = q.Where("problems <> ''")
	}
	if f.Before > 0 {
		q = q.Where("seq < ?", f.Before)
	}
	var rows []itemRow
	scores := map[uint64]float32{}
	if f.Odd {
		var near []itemRow
		if err := q.Select("seq", "domain", "vector", "embedding").Where("vector IS NOT NULL").Order("seq DESC").Limit(oddFrom).Find(&near).Error; err != nil {
			return nil, err
		}
		sites := map[string][]float32{}
		for _, r := range near {
			v, ok := sites[r.Domain]
			if !ok {
				var d domainRow
				if err := db.Where("name = ? AND embedding = ?", r.Domain, r.Embedding).Limit(1).Find(&d).Error; err != nil {
					return nil, err
				}
				v = unblob(d.Vector)
				sites[r.Domain] = v
			}
			if v != nil {
				scores[r.Seq] = embed.Dot(v, unblob(r.Vector))
			}
		}
		seqs := slices.SortedFunc(maps.Keys(scores), func(a, b uint64) int { return cmp.Or(cmp.Compare(scores[a], scores[b]), cmp.Compare(a, b)) })
		if err := db.Omit("vector").Where("seq IN ?", seqs[:min(len(seqs), f.Limit)]).Find(&rows).Error; err != nil {
			return nil, err
		}
		slices.SortFunc(rows, func(a, b itemRow) int {
			return cmp.Or(cmp.Compare(scores[a.Seq], scores[b.Seq]), cmp.Compare(a.Seq, b.Seq))
		})
	} else if err := q.Omit("vector").Order("seq DESC").Limit(f.Limit).Find(&rows).Error; err != nil {
		return nil, err
	}
	out := make([]model.Hit, len(rows))
	for i, r := range rows {
		rec, err := r.record()
		if err != nil {
			return nil, err
		}
		out[i] = model.Hit{Score: scores[r.Seq], Record: rec}
	}
	return out, nil
}

// Corrections lists the latest corrections of a saved job's items, by its id.
func (s *Store) Corrections(ctx context.Context, job string, limit int) ([]learn.Correction, error) {
	var rows []correctionRow
	if err := s.db.WithContext(ctx).Where("job = ? AND job <> ''", job).Order("created DESC").Limit(limit).Find(&rows).Error; err != nil {
		return nil, err
	}
	out := make([]learn.Correction, len(rows))
	for i, r := range rows {
		out[i] = learn.Correction{URL: r.URL, Extractor: r.Item, Prop: r.Prop}
		for text, v := range map[*string]*any{&r.Was: &out[i].Was, &r.Now: &out[i].Now} {
			if *text != "" {
				if err := json.Unmarshal([]byte(*text), v); err != nil {
					return nil, err
				}
			}
		}
	}
	return out, nil
}

// CorrectionsOf is Corrections for the job that a run belongs to.
func (s *Store) CorrectionsOf(ctx context.Context, run string, limit int) ([]learn.Correction, error) {
	var jobs []string
	if err := s.db.WithContext(ctx).Model(&runRow{}).Where("id = ?", run).Pluck("job", &jobs).Error; err != nil || len(jobs) == 0 {
		return nil, err
	}
	return s.Corrections(ctx, jobs[0], limit)
}
