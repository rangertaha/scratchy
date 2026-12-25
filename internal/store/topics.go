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

	"github.com/rangertaha/scratchy/internal/model"
	"github.com/rangertaha/scratchy/internal/topics"
)

func (r topicRow) topic() (model.Topic, error) {
	t := model.Topic{Code: r.Code, Name: r.Name, Definition: r.Definition, Level: r.Level, Retired: r.Retired}
	if r.Parent != nil {
		t.Parent = *r.Parent
	}
	return t, json.Unmarshal([]byte(r.Labels), &t.Labels)
}

const jobSource = "job:"

// firstTopics fills the table of topics, and again when there is a newer
// release. The first time it tags the sites of the jobs there are.
func firstTopics(db *gorm.DB) error {
	const name = "iptc"
	l := topics.IPTC()
	var have settingRow
	if err := db.Where("name = ?", name).Limit(1).Find(&have).Error; err != nil || have.Value >= l.Released {
		return err
	}
	return db.Transaction(func(tx *gorm.DB) error {
		if err := putTopics(tx, l.Topics); err != nil {
			return err
		}
		if have.Value == "" {
			var jobs []jobRow
			if err := tx.Select("id", "spec").FindInBatches(&jobs, 200, func(*gorm.DB, int) error {
				for _, j := range jobs {
					var spec model.Spec
					if err := json.Unmarshal([]byte(j.Spec), &spec); err != nil {
						return err
					}
					if err := tagByJob(tx, j.ID, &spec, sitesOf(&spec)); err != nil {
						return err
					}
				}
				return nil
			}).Error; err != nil {
				return err
			}
		}
		return tx.Clauses(clause.OnConflict{UpdateAll: true}).Create(&settingRow{name, l.Released}).Error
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

// OwnTopics lists the topics that are not from IPTC, parents first.
func (s *Store) OwnTopics(ctx context.Context) ([]model.Topic, error) {
	return ownTopics(s.db.WithContext(ctx))
}

func ownTopics(db *gorm.DB) ([]model.Topic, error) {
	var rows []topicRow
	if err := db.Where("code LIKE ?", model.OwnTopic+"%").Order("level, code").Find(&rows).Error; err != nil {
		return nil, err
	}
	out := make([]model.Topic, len(rows))
	for i, r := range rows {
		var err error
		if out[i], err = r.topic(); err != nil {
			return nil, err
		}
	}
	return out, nil
}

func allTopics(db *gorm.DB) (*topics.List, error) {
	own, err := ownTopics(db)
	return topics.With(own), err
}

func putTopics(tx *gorm.DB, l []model.Topic) error {
	rows := make([]topicRow, len(l))
	for i, t := range l {
		if t.Labels == nil {
			t.Labels = map[string]string{}
		}
		labels, err := json.Marshal(t.Labels)
		if err != nil {
			return err
		}
		rows[i] = topicRow{Code: t.Code, Name: t.Name, Definition: t.Definition, Parent: opt(t.Parent), Level: t.Level, Retired: t.Retired, Labels: string(labels)}
	}
	return tx.Clauses(clause.OnConflict{UpdateAll: true}).CreateInBatches(rows, 200).Error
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

// tagByJob gives a job's sites the topics that the job names.
func tagByJob(tx *gorm.DB, job string, spec *model.Spec, sites []string) error {
	if err := tx.Where("source = ?", jobSource+job).Delete(&domainTopicRow{}).Error; err != nil {
		return err
	}
	l, err := allTopics(tx)
	if err != nil {
		return err
	}
	now := time.Now().UnixMicro()
	var codes []string
	for _, name := range spec.Topics {
		if t, ok := l.Find(name); ok && !slices.Contains(codes, t.Code) {
			codes = append(codes, t.Code)
		}
	}
	var rows []domainTopicRow
	for _, d := range sites {
		for _, c := range codes {
			rows = append(rows, domainTopicRow{Domain: d, Topic: c, Source: jobSource + job, Updated: now})
		}
	}
	if len(rows) == 0 {
		return nil
	}
	return tx.CreateInBatches(rows, 500).Error
}

// TagByItems replaces the topics that sites have because their items name them.
func (s *Store) TagByItems(ctx context.Context, sites map[string][]model.SiteTopic) error {
	return s.db.WithContext(ctx).Transaction(func(tx *gorm.DB) error {
		now := time.Now().UnixMicro()
		names := make([]string, 0, len(sites))
		for d := range sites {
			names = append(names, d)
		}
		slices.Sort(names)
		for _, d := range names {
			if err := tx.Where("domain = ? AND source = ?", d, model.TopicByItems).Delete(&domainTopicRow{}).Error; err != nil {
				return err
			}
			for _, t := range sites[d] {
				if err := tx.Create(&domainTopicRow{Domain: d, Topic: t.Code, Source: model.TopicByItems, Share: t.Share, Updated: now}).Error; err != nil {
					return err
				}
			}
		}
		return nil
	})
}

// TagSite says which topics a site is about, and which not, by code or name. by
// is agent, or empty for a person, whose word is final.
func (s *Store) TagSite(ctx context.Context, name string, add, remove []string, by string) error {
	source := cmp.Or(by, model.TopicByPerson)
	return s.db.WithContext(ctx).Transaction(func(tx *gorm.DB) error {
		l, err := allTopics(tx)
		if err != nil {
			return err
		}
		var n int64
		if err := tx.Model(&domainRow{}).Where("name = ?", name).Count(&n).Error; err != nil {
			return err
		}
		if n == 0 {
			return model.Errorf(model.KindNotFound, "no site %q", name)
		}
		for not, list := range map[bool][]string{false: add, true: remove} {
			for _, text := range list {
				t, ok := l.Find(text)
				if !ok {
					return model.Invalid("no topic %q; list_topics or scratchy topics finds them", text)
				}
				if t.Retired != "" && !not {
					return model.Invalid("topic %q was retired", text)
				}
				if by != "" {
					var said domainTopicRow
					if err := tx.Where("domain = ? AND topic = ? AND source = ?", name, t.Code, model.TopicByPerson).Limit(1).Find(&said).Error; err != nil {
						return err
					}
					if said.Domain != "" && said.Not != not {
						return model.Errorf(model.KindConflict, "a person has decided about topic %q of %s", t.Name, name)
					}
				}
				row := domainTopicRow{Domain: name, Topic: t.Code, Source: source, Not: not, Updated: time.Now().UnixMicro()}
				if err := tx.Clauses(clause.OnConflict{UpdateAll: true}).Create(&row).Error; err != nil {
					return err
				}
			}
		}
		return nil
	})
}

// topicsOf returns what some sites are about, by site.
func topicsOf(db *gorm.DB, sites []string) (map[string][]model.SiteTopic, error) {
	out := map[string][]model.SiteTopic{}
	l, err := allTopics(db)
	if err != nil {
		return nil, err
	}
	for part := range slices.Chunk(sites, 500) {
		var rows []domainTopicRow
		if err := db.Where("domain IN ?", part).Order("domain, topic, source").Find(&rows).Error; err != nil {
			return nil, err
		}
		for len(rows) > 0 {
			n := 1
			for n < len(rows) && rows[n].Domain == rows[0].Domain && rows[n].Topic == rows[0].Topic {
				n++
			}
			if t, ok := merge(l, rows[:n]); ok {
				out[rows[0].Domain] = append(out[rows[0].Domain], t)
			}
			rows = rows[n:]
		}
	}
	return out, nil
}

// merge settles what is said of one topic of a site. A person overrules an
// agent, and an agent the rest.
func merge(l *topics.List, rows []domainTopicRow) (t model.SiteTopic, ok bool) {
	x, known := l.Get(rows[0].Topic)
	if !known {
		return t, false
	}
	t = model.SiteTopic{Code: x.Code, Name: x.Name, Levels: l.Path(x.Code)}
	for _, who := range []string{model.TopicByAgent, model.TopicByPerson} {
		for _, r := range rows {
			if r.Source == who {
				ok = r.Not
			}
		}
	}
	if ok {
		return t, false // the last of the two that spoke said no
	}
	for _, r := range rows {
		by := r.Source
		if strings.HasPrefix(by, jobSource) {
			by = model.TopicByJob
		}
		if !r.Not && !slices.Contains(t.By, by) {
			t.By = append(t.By, by)
		}
		t.Share = max(t.Share, r.Share)
	}
	return t, len(t.By) > 0
}

// tagged selects the sites that are about a topic or one below it.
func tagged(db *gorm.DB, l *topics.List, code string) *gorm.DB {
	overruled := db.Table("domain_topic AS o").Select("1").Where("o.domain = domain_topic.domain AND o.topic = domain_topic.topic AND o.denied = ?", true).
		Where("o.source = ? OR (o.source = ? AND NOT EXISTS (?))", model.TopicByPerson, model.TopicByAgent,
			db.Table("domain_topic AS p").Select("1").Where("p.domain = o.domain AND p.topic = o.topic AND p.source = ? AND p.denied = ?", model.TopicByPerson, false))
	return db.Model(&domainTopicRow{}).Select("domain").Where("topic IN ? AND domain_topic.denied = ? AND NOT EXISTS (?)", l.Under(code), false, overruled)
}

// Topics lists the topics under one, or at the top, or everywhere those whose
// name has a text in it.
func (s *Store) Topics(ctx context.Context, parent, search string, limit int) ([]model.Topic, error) {
	db := s.db.WithContext(ctx)
	q := db.Where("retired = ''").Order("level, name").Limit(limit)
	switch {
	case search != "":
		q = q.Where("LOWER(name) LIKE ? ESCAPE '!'", "%"+strings.NewReplacer("!", "!!", "%", "!%", "_", "!_").Replace(strings.ToLower(search))+"%")
	case parent != "":
		q = q.Where("parent = ?", parent)
	default:
		q = q.Where("parent IS NULL")
	}
	var rows []topicRow
	if err := q.Find(&rows).Error; err != nil {
		return nil, err
	}
	l, err := allTopics(db)
	if err != nil {
		return nil, err
	}
	out := make([]model.Topic, len(rows))
	for i, r := range rows {
		t, err := r.topic()
		if err != nil {
			return nil, err
		}
		t.Labels = nil // twelve languages make a long list
		if err := errors.Join(
			db.Model(&domainRow{}).Where("name IN (?)", tagged(db, l, r.Code)).Count(&t.Sites).Error,
			db.Model(&topicRow{}).Where("parent = ? AND retired = ''", r.Code).Count(&t.Below).Error,
		); err != nil {
			return nil, err
		}
		out[i] = t
	}
	return out, nil
}
