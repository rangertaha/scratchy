package store

import (
	"cmp"
	"context"
	"encoding/json"
	"maps"
	"slices"
	"strings"

	"gorm.io/gorm"
	"gorm.io/gorm/clause"

	"github.com/rangertaha/scratchy/internal/model"
	"github.com/rangertaha/scratchy/internal/topics"
)

func (r Topic) topic() model.Topic {
	return model.Topic{Code: r.Code, Name: r.Name, Definition: r.Definition, Level: r.Level, Retired: r.Retired, Labels: r.Labels}
}

// topicsWhere reads topics with their parents, those above first.
func topicsWhere(db *gorm.DB, where string, args ...any) ([]model.Topic, error) {
	var rows []Topic
	if err := db.Omit("vector").Where(where, args...).Order("level, code").Find(&rows).Error; err != nil {
		return nil, err
	}
	var ids []uint64
	for _, r := range rows {
		if r.ParentID != nil {
			ids = append(ids, *r.ParentID)
		}
	}
	slices.Sort(ids)
	parents := map[uint64]string{}
	for part := range slices.Chunk(slices.Compact(ids), 500) {
		var l []Topic
		if err := db.Select("id", "code").Where("id IN ?", part).Find(&l).Error; err != nil {
			return nil, err
		}
		for _, r := range l {
			parents[r.ID] = r.Code
		}
	}
	out := make([]model.Topic, len(rows))
	for i, r := range rows {
		out[i] = r.topic()
		if r.ParentID != nil {
			out[i].Parent = parents[*r.ParentID]
		}
	}
	return out, nil
}

// firstTopics brings the IPTC topics in the table up to those in the program.
func firstTopics(db *gorm.DB) error {
	return db.Transaction(func(tx *gorm.DB) error {
		rows, err := topicsWhere(tx, "code NOT LIKE ?", model.OwnTopic+"%")
		if err != nil {
			return err
		}
		have := map[string]string{}
		for _, t := range rows {
			have[t.Code] = written(t)
		}
		var add []model.Topic
		for _, t := range topics.IPTC().Topics {
			if have[t.Code] != written(t) {
				add = append(add, t)
			}
		}
		return putTopics(tx, add)
	})
}

// AddTopics adds the topics in a folder's files to those of IPTC. It is only for
// the start of the program: nothing else can add a topic.
func (s *Store) AddTopics(ctx context.Context, dir string) error {
	return s.db.WithContext(ctx).Transaction(func(tx *gorm.DB) error {
		have, err := ownTopics(tx)
		if err != nil {
			return err
		}
		add, err := topics.Read(dir, have)
		if err != nil || len(add) == 0 {
			return err
		}
		return putTopics(tx, add)
	})
}

// ownTopics lists the topics that are not from IPTC, parents first.
func ownTopics(db *gorm.DB) ([]model.Topic, error) {
	return topicsWhere(db, "code LIKE ?", model.OwnTopic+"%")
}

func allTopics(db *gorm.DB) (*topics.List, error) {
	own, err := ownTopics(db)
	return topics.With(own), err
}

// putTopics adds topics or changes them, a level at a time, as each points to its parent.
func putTopics(tx *gorm.DB, l []model.Topic) error {
	l = slices.SortedStableFunc(slices.Values(l), func(a, b model.Topic) int { return cmp.Compare(a.Level, b.Level) })
	for len(l) > 0 {
		n := slices.IndexFunc(l, func(t model.Topic) bool { return t.Level != l[0].Level })
		if n < 0 {
			n = len(l)
		}
		var codes []string
		for _, t := range l[:n] {
			codes = append(codes, t.Parent)
		}
		var above []Topic
		if err := tx.Select("id", "code").Where("code IN ?", sorted(codes)).Find(&above).Error; err != nil {
			return err
		}
		rows := make([]Topic, n)
		for i, t := range l[:n] {
			rows[i] = Topic{Code: t.Code, Name: t.Name, Definition: t.Definition, Level: t.Level, Retired: t.Retired, Labels: t.Labels}
			for _, p := range above {
				if p.Code == t.Parent {
					rows[i].ParentID = new(p.ID)
				}
			}
		}
		if err := tx.Clauses(clause.OnConflict{Columns: []clause.Column{{Name: "code"}},
			DoUpdates: clause.AssignmentColumns([]string{"parent_id", "name", "definition", "level", "retired", "labels", "vector", "vector_model"})}).
			CreateInBatches(rows, 200).Error; err != nil {
			return err
		}
		l = l[n:]
	}
	return nil
}

// knownTopics refuses topics that there are not. A job keeps those it had from
// before.
func knownTopics(l *topics.List, names, had []string) error {
	for _, name := range names {
		if _, ok := l.Find(name); !ok && !slices.Contains(had, name) {
			return model.Invalid("no topic %q, and a job cannot add one: list_topics or scratchy topics shows them", name)
		}
	}
	return nil
}

// tagged reads sites, by name, with the topics that their jobs name.
func tagged(db *gorm.DB, each func(site string, topics []string) (more bool)) error {
	rows, err := db.Model(&Domain{}).Select("domain.name, job.topics").Joins("JOIN domains ON domains.domain_id = domain.id").
		Joins("JOIN job ON job.id = domains.job_id").Where("job.topics IS NOT NULL").Order("domain.name").Rows()
	if err != nil {
		return err
	}
	defer func() { _ = rows.Close() }()
	last, codes := "", map[string]float64{}
	for rows.Next() {
		var name string
		var about []byte
		if err := rows.Scan(&name, &about); err != nil {
			return err
		}
		if name != last {
			if last != "" && !each(last, slices.Sorted(maps.Keys(codes))) {
				return nil
			}
			last, codes = name, map[string]float64{}
		}
		if err := json.Unmarshal(about, &codes); err != nil {
			return err
		}
	}
	if last != "" {
		each(last, slices.Sorted(maps.Keys(codes)))
	}
	return rows.Err()
}

func topicsOf(l *topics.List, codes []string) (out []model.SiteTopic) {
	for _, code := range codes {
		if t, ok := l.Get(code); ok {
			out = append(out, model.SiteTopic{Code: t.Code, Name: t.Name, Levels: l.Path(t.Code)})
		}
	}
	return out
}

// TopicsToEmbed lists topics without a vector.
func (s *Store) TopicsToEmbed(ctx context.Context, limit int) ([]model.Unembedded, error) {
	db := s.db.WithContext(ctx)
	var rows []Topic
	if err := db.Where("vector_model = '' AND retired = ''").Limit(limit).Find(&rows).Error; err != nil || len(rows) == 0 {
		return nil, err
	}
	l, err := allTopics(db)
	if err != nil {
		return nil, err
	}
	out := make([]model.Unembedded, len(rows))
	for i, r := range rows {
		out[i] = model.Unembedded{Seq: r.ID, Text: l.Text(model.Topic{Code: r.Code, Definition: r.Definition})}
	}
	return out, nil
}

// SetTopicVectors stores the vectors of topics.
func (s *Store) SetTopicVectors(ctx context.Context, name string, rows []model.Unembedded, vectors [][]float32) error {
	return s.setVectors(ctx, &Topic{}, name, rows, vectors)
}

// Topics lists the topics under one, or at the top, or everywhere those whose
// name has a text in it.
func (s *Store) Topics(ctx context.Context, parent, search string, limit int) ([]model.Topic, error) {
	db := s.db.WithContext(ctx)
	q := db.Omit("vector").Where("retired = ''").Order("level, name").Limit(limit)
	switch {
	case search != "":
		q = q.Where("LOWER(name) LIKE ? ESCAPE '!'", "%"+like(strings.ToLower(search))+"%")
	case parent != "":
		q = q.Where("parent_id IN (?)", db.Model(&Topic{}).Select("id").Where("code = ?", parent))
	default:
		q = q.Where("parent_id IS NULL")
	}
	var rows []Topic
	if err := q.Find(&rows).Error; err != nil {
		return nil, err
	}
	l, err := allTopics(db)
	if err != nil {
		return nil, err
	}
	sites := map[string]int64{}
	if err := tagged(db, func(_ string, codes []string) bool {
		seen := map[string]bool{}
		for _, code := range codes {
			for _, p := range l.Path(code) {
				if !seen[p.Code] {
					seen[p.Code] = true
					sites[p.Code]++
				}
			}
		}
		return true
	}); err != nil {
		return nil, err
	}
	out := make([]model.Topic, len(rows))
	for i, r := range rows {
		t := r.topic()
		if r.ParentID != nil {
			if err := db.Model(&Topic{}).Where("id = ?", *r.ParentID).Select("code").Scan(&t.Parent).Error; err != nil {
				return nil, err
			}
		}
		t.Labels = nil // twelve languages make a long list
		t.Sites = sites[r.Code]
		if err := db.Model(&Topic{}).Where("parent_id = ? AND retired = ''", r.ID).Count(&t.Below).Error; err != nil {
			return nil, err
		}
		out[i] = t
	}
	return out, nil
}
