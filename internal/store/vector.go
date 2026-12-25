package store

import (
	"cmp"
	"context"
	"encoding/binary"
	"encoding/json"
	"errors"
	"fmt"
	"math"
	"slices"
	"strings"
	"time"

	"gorm.io/gorm"
	"gorm.io/gorm/clause"

	"github.com/rangertaha/scratchy/internal/embed"
	"github.com/rangertaha/scratchy/internal/model"
	"github.com/rangertaha/scratchy/internal/topics"
	"github.com/rangertaha/scratchy/internal/weburl"
)

// domainRow is a site. Its vector says what it writes about: Seed is what its
// jobs say of it, and Vector is that together with its latest items.
type domainRow struct {
	Name      string `gorm:"primaryKey"`
	Seed      []byte
	Vector    []byte
	Items     int64
	Embedding string `gorm:"not null;default:''"`
	// Stale says the vector is to be made again. Marks counts the reasons, so
	// that one that comes up meanwhile is not lost.
	Stale   bool `gorm:"index"`
	Marks   int64
	Created int64
	Updated int64 `gorm:"index"`
}

func (domainRow) TableName() string { return "domain" }

type jobDomainRow struct {
	Job    string `gorm:"primaryKey;size:32"`
	Domain string `gorm:"primaryKey;index"`
}

func (jobDomainRow) TableName() string { return "job_domain" }

// urlPatternRow is a kind of URL that a site has, and what its pages gave in
// the latest run that read some. The vector is of the words in it.
type urlPatternRow struct {
	Domain    string `gorm:"primaryKey"`
	Pattern   string `gorm:"primaryKey"`
	Example   string
	Pages     int64
	Items     int64
	Updated   int64
	Vector    []byte
	Embedding string `gorm:"not null;default:'';index"`
}

func (urlPatternRow) TableName() string { return "url_pattern" }

func site(raw string) string { return weburl.Site(weburl.Host(raw)) }

func blob(v []float32) []byte {
	if v == nil {
		return nil
	}
	b := make([]byte, 0, 4*len(v))
	for _, x := range v {
		b = binary.LittleEndian.AppendUint32(b, math.Float32bits(x))
	}
	return b
}

func unblob(b []byte) []float32 {
	if len(b) == 0 {
		return nil
	}
	v := make([]float32, len(b)/4)
	for i := range v {
		v[i] = math.Float32frombits(binary.LittleEndian.Uint32(b[4*i:]))
	}
	return v
}

// mark has the vectors of sites made again, and adds those that are new. They
// go in order, so that two of these cannot block each other.
func mark(tx *gorm.DB, names []string) error {
	names = slices.DeleteFunc(slices.Compact(slices.Sorted(slices.Values(names))), func(n string) bool { return n == "" })
	rows := make([]domainRow, len(names))
	now := time.Now().UnixMicro()
	for i, n := range names {
		rows[i] = domainRow{Name: n, Stale: true, Marks: 1, Created: now}
	}
	if len(rows) == 0 {
		return nil
	}
	return tx.Clauses(clause.OnConflict{
		Columns:   []clause.Column{{Name: "name"}},
		DoUpdates: clause.Assignments(map[string]any{"stale": true, "marks": gorm.Expr("domain.marks + 1")}),
	}).CreateInBatches(rows, 500).Error
}

// sitesOf lists the sites that a job is for.
func sitesOf(spec *model.Spec) (names []string) {
	for _, d := range spec.Domains {
		names = append(names, weburl.Site(d))
	}
	for _, u := range spec.StartURLs {
		names = append(names, site(u))
	}
	return slices.DeleteFunc(slices.Compact(slices.Sorted(slices.Values(names))), func(n string) bool { return n == "" })
}

// linkDomains writes down which sites a job is for.
func linkDomains(tx *gorm.DB, job string, spec *model.Spec) error {
	if err := tx.Where("job = ?", job).Delete(&jobDomainRow{}).Error; err != nil {
		return err
	}
	names := sitesOf(spec)
	if err := tagByJob(tx, job, spec, names); err != nil {
		return err
	}
	rows := make([]jobDomainRow, len(names))
	for i, n := range names {
		rows[i] = jobDomainRow{job, n}
	}
	if len(rows) == 0 {
		return nil
	}
	if err := tx.CreateInBatches(rows, 500).Error; err != nil {
		return err
	}
	return mark(tx, names)
}

// dropDomains forgets the sites of a job that is going, but for those another
// job or an item has.
func dropDomains(tx *gorm.DB, job string) error {
	var names []string
	if err := tx.Model(&jobDomainRow{}).Where("job = ?", job).Pluck("domain", &names).Error; err != nil {
		return err
	}
	if err := tx.Where("source = ?", jobSource+job).Delete(&domainTopicRow{}).Error; err != nil {
		return err
	}
	if err := tx.Where("job = ?", job).Delete(&jobDomainRow{}).Error; err != nil {
		return err
	}
	for part := range slices.Chunk(names, 500) {
		var gone []string
		if err := tx.Model(&domainRow{}).Where("name IN ?", part).
			Where("NOT EXISTS (SELECT 1 FROM job_domain WHERE job_domain.domain = domain.name)").
			Where("NOT EXISTS (SELECT 1 FROM items WHERE items.domain = domain.name)").Pluck("name", &gone).Error; err != nil {
			return err
		}
		if len(gone) == 0 {
			continue
		}
		if err := errors.Join(tx.Where("name IN ?", gone).Delete(&domainRow{}).Error, tx.Where("domain IN ?", gone).Delete(&urlPatternRow{}).Error, tx.Where("domain IN ?", gone).Delete(&selectorFitRow{}).Error, tx.Where("domain IN ?", gone).Delete(&domainTopicRow{}).Error); err != nil {
			return err
		}
	}
	return nil
}

func putPatterns(tx *gorm.DB, shapes []model.Shape) error {
	now := time.Now().UnixMicro()
	var rows []urlPatternRow
	for _, s := range shapes {
		if d := site(s.Example); s.Pattern != "" && d != "" {
			rows = append(rows, urlPatternRow{Domain: d, Pattern: s.Pattern, Example: s.Example, Pages: int64(s.Pages), Items: int64(s.Items), Updated: now})
		}
	}
	if len(rows) == 0 {
		return nil
	}
	slices.SortFunc(rows, func(a, b urlPatternRow) int {
		return cmp.Or(cmp.Compare(a.Domain, b.Domain), cmp.Compare(a.Pattern, b.Pattern))
	})
	rows = slices.CompactFunc(rows, func(a, b urlPatternRow) bool { return a.Domain == b.Domain && a.Pattern == b.Pattern })
	return tx.Clauses(clause.OnConflict{
		Columns:   []clause.Column{{Name: "domain"}, {Name: "pattern"}},
		DoUpdates: clause.AssignmentColumns([]string{"example", "pages", "items", "updated"}),
	}).Create(&rows).Error
}

// Embedded says that vectors are now made by a model. Those of another are
// made again. It also finds the sites of jobs from before there was a table of
// them.
func (s *Store) Embedded(ctx context.Context, name string) error {
	db := s.db.WithContext(ctx)
	if err := errors.Join(
		db.Model(&itemRow{}).Where("embedding NOT IN ?", []string{"", name}).Update("embedding", "").Error,
		db.Model(&urlPatternRow{}).Where("embedding NOT IN ?", []string{"", name}).Update("embedding", "").Error,
		db.Model(&domainRow{}).Where("embedding NOT IN ?", []string{"", name}).Updates(map[string]any{"stale": true, "embedding": ""}).Error,
	); err != nil {
		return err
	}
	for {
		var rows []jobRow
		if err := db.Select("id", "spec").Where("id NOT IN (?)", db.Model(&jobDomainRow{}).Select("job")).
			Where("spec LIKE ? OR spec LIKE ?", `%"domains":["%`, `%"start_urls":["%`).Limit(500).Find(&rows).Error; err != nil || len(rows) == 0 {
			return err
		}
		done := 0
		for _, r := range rows {
			var spec model.Spec
			if json.Unmarshal([]byte(r.Spec), &spec) != nil {
				continue
			}
			if err := db.Transaction(func(tx *gorm.DB) error { return linkDomains(tx, r.ID, &spec) }); err != nil {
				return err
			}
			done++
		}
		if done < len(rows) {
			return nil
		}
	}
}

// ItemsToEmbed lists items without a vector.
func (s *Store) ItemsToEmbed(ctx context.Context, limit int) ([]model.Unembedded, error) {
	var rows []itemRow
	if err := s.db.WithContext(ctx).Select("seq", "url", "data", "reviewed").Where("embedding = ''").Limit(limit).Find(&rows).Error; err != nil {
		return nil, err
	}
	out := make([]model.Unembedded, len(rows))
	for i, r := range rows {
		out[i] = model.Unembedded{Seq: r.Seq, Name: site(r.URL), Version: r.Reviewed}
		var values map[string]any
		if json.Unmarshal([]byte(r.Data), &values) == nil {
			out[i].Text = embed.ItemText(values)
		}
	}
	return out, nil
}

// PatternsToEmbed lists URL patterns without a vector.
func (s *Store) PatternsToEmbed(ctx context.Context, limit int) ([]model.Unembedded, error) {
	var rows []urlPatternRow
	if err := s.db.WithContext(ctx).Select("domain", "pattern").Where("embedding = ''").Limit(limit).Find(&rows).Error; err != nil {
		return nil, err
	}
	out := make([]model.Unembedded, len(rows))
	for i, r := range rows {
		out[i] = model.Unembedded{Name: r.Domain, Pattern: r.Pattern, Text: weburl.PatternText(r.Pattern)}
	}
	return out, nil
}

// DomainsToEmbed lists sites whose vector is out of date, with what their jobs
// say of them. A busy site waits a while in between.
func (s *Store) DomainsToEmbed(ctx context.Context, limit int, wait time.Duration) ([]model.Unembedded, error) {
	db := s.db.WithContext(ctx)
	var rows []domainRow
	if err := db.Select("name", "marks").Where("stale = ? AND updated < ?", true, time.Now().Add(-wait).UnixMicro()).
		Order("updated").Limit(limit).Find(&rows).Error; err != nil {
		return nil, err
	}
	out := make([]model.Unembedded, len(rows))
	for i, r := range rows {
		out[i] = model.Unembedded{Name: r.Name, Version: r.Marks}
		var jobs []jobRow
		if err := db.Select("spec").Where("id IN (?)", db.Model(&jobDomainRow{}).Select("job").Where("domain = ?", r.Name)).
			Order("name").Limit(5).Find(&jobs).Error; err != nil {
			return nil, err
		}
		about := []string{weburl.PatternText(r.Name)}
		for _, j := range jobs {
			var spec model.Spec
			if json.Unmarshal([]byte(j.Spec), &spec) == nil && len(spec.Domains) < 10 { // one for many sites says little of each
				about = append(about, spec.Title, spec.Description, strings.Join(spec.Topics, ", "))
			}
		}
		out[i].Text = strings.Join(slices.DeleteFunc(about, func(t string) bool { return t == "" }), "\n")
	}
	return out, nil
}

// SetItemVectors stores the vectors of items, nil for those that have none.
func (s *Store) SetItemVectors(ctx context.Context, name string, rows []model.Unembedded, vectors [][]float32) error {
	return s.db.WithContext(ctx).Transaction(func(tx *gorm.DB) error {
		var sites []string
		for i, r := range rows {
			if err := tx.Model(&itemRow{}).Where("seq = ? AND reviewed = ?", r.Seq, r.Version).
				Updates(map[string]any{"vector": blob(vectors[i]), "embedding": name, "domain": r.Name}).Error; err != nil {
				return err
			}
			sites = append(sites, r.Name)
		}
		return mark(tx, sites)
	})
}

// SetPatternVectors stores the vectors of URL patterns.
func (s *Store) SetPatternVectors(ctx context.Context, name string, rows []model.Unembedded, vectors [][]float32) error {
	return s.db.WithContext(ctx).Transaction(func(tx *gorm.DB) error {
		for i, r := range rows {
			if err := tx.Model(&urlPatternRow{}).Where("domain = ? AND pattern = ?", r.Name, r.Pattern).
				Updates(map[string]any{"vector": blob(vectors[i]), "embedding": name}).Error; err != nil {
				return err
			}
		}
		return nil
	})
}

// SetDomainVectors stores the vectors of sites, given those of what their jobs
// say.
func (s *Store) SetDomainVectors(ctx context.Context, name string, rows []model.Unembedded, seeds [][]float32) error {
	return s.db.WithContext(ctx).Transaction(func(tx *gorm.DB) error {
		for i, r := range rows {
			var raw [][]byte
			if err := tx.Model(&itemRow{}).Where("domain = ? AND embedding = ? AND vector IS NOT NULL AND status <> ?", r.Name, name, model.Bad).
				Order("seq DESC").Limit(500).Pluck("vector", &raw).Error; err != nil {
				return err
			}
			items := make([][]float32, len(raw))
			for j, v := range raw {
				items[j] = unblob(v)
			}
			q := tx.Model(&domainRow{}).Where("name = ?", r.Name)
			if err := q.Updates(map[string]any{
				"seed": blob(seeds[i]), "vector": blob(embed.Blend(seeds[i], items)), "items": len(items), "embedding": name, "updated": time.Now().UnixMicro(),
			}).Error; err != nil {
				return err
			}
			if err := tx.Model(&domainRow{}).Where("name = ? AND marks = ?", r.Name, r.Version).Update("stale", false).Error; err != nil {
				return err
			}
		}
		return nil
	})
}

type scored[K any] struct {
	key   K
	score float32
}

// nearest reads every row of q, a key and a vector each, and keeps the k most
// like v.
func nearest[K any](q *gorm.DB, v []float32, k int) ([]scored[K], error) {
	rows, err := q.Rows()
	if err != nil {
		return nil, err
	}
	defer func() { _ = rows.Close() }()
	var best []scored[K]
	var raw []byte
	other := make([]float32, len(v))
	for rows.Next() {
		var key K
		if err := rows.Scan(&key, &raw); err != nil {
			return nil, err
		}
		if len(raw) != 4*len(v) {
			continue
		}
		for i := range other {
			other[i] = math.Float32frombits(binary.LittleEndian.Uint32(raw[4*i:]))
		}
		s := embed.Dot(v, other)
		if s <= 0 || (len(best) == k && s <= best[k-1].score) {
			continue
		}
		at, _ := slices.BinarySearchFunc(best, s, func(b scored[K], s float32) int {
			if b.score >= s {
				return -1
			}
			return 1
		})
		best = slices.Insert(best, at, scored[K]{key, s})
		best = best[:min(len(best), k)]
	}
	return best, rows.Err()
}

// SearchItems returns the items most like a vector, of one extractor or site
// if those are given.
func (s *Store) SearchItems(ctx context.Context, name string, v []float32, extractor, domain string, limit int) ([]model.Hit, error) {
	db := s.db.WithContext(ctx)
	q := db.Model(&itemRow{}).Select("seq", "vector").Where("embedding = ? AND vector IS NOT NULL AND status <> ?", name, model.Bad)
	if extractor != "" {
		q = q.Where("item = ?", extractor)
	}
	if domain != "" {
		q = q.Where("domain = ?", domain)
	}
	// The same page is often read by many runs, and counts once.
	best, err := nearest[uint64](q, v, 5*limit)
	if err != nil {
		return nil, err
	}
	seqs := make([]uint64, len(best))
	for i, b := range best {
		seqs[i] = b.key
	}
	var rows []itemRow
	if err := db.Omit("vector").Where("seq IN ?", seqs).Find(&rows).Error; err != nil {
		return nil, err
	}
	bySeq := map[uint64]itemRow{}
	for _, r := range rows {
		bySeq[r.Seq] = r
	}
	out, seen := []model.Hit{}, map[string]bool{}
	for _, b := range best {
		r, ok := bySeq[b.key]
		if !ok {
			continue
		}
		rec, err := r.record()
		if err != nil {
			return nil, err
		}
		same := r.Item + "\n" + r.URL + "\n" + embed.ItemText(rec.Data)
		if seen[same] || len(out) == limit {
			continue
		}
		seen[same] = true
		out = append(out, model.Hit{Score: b.score, Record: rec})
	}
	return out, nil
}

// Sites lists the sites there are, by name after another.
func (s *Store) Sites(ctx context.Context, search, after, topic string, limit int) ([]model.Site, error) {
	db := s.db.WithContext(ctx)
	q := db.Model(&domainRow{}).Select("name", "items", "updated").Where("name > ?", after).Order("name").Limit(limit)
	if search != "" {
		q = q.Where("name LIKE ? ESCAPE '!'", "%"+strings.NewReplacer("!", "!!", "%", "!%", "_", "!_").Replace(strings.ToLower(search))+"%")
	}
	if topic != "" {
		t, ok := topics.IPTC().Find(topic)
		if !ok {
			return nil, model.Errorf(model.KindNotFound, "no topic %q", topic)
		}
		q = q.Where("name IN (?)", tagged(db, t.Code))
	}
	var rows []domainRow
	if err := q.Find(&rows).Error; err != nil {
		return nil, err
	}
	names := make([]string, len(rows))
	for i, r := range rows {
		names[i] = r.Name
	}
	about, err := topicsOf(db, names)
	if err != nil {
		return nil, err
	}
	out := make([]model.Site, len(rows))
	for i, r := range rows {
		out[i] = model.Site{Name: r.Name, Items: r.Items, Topics: about[r.Name]}
	}
	return out, nil
}

// Site returns a site with its jobs, its kinds of URL and the sites most like
// it.
func (s *Store) Site(ctx context.Context, name string, limit int) (model.Site, error) {
	db := s.db.WithContext(ctx)
	var r domainRow
	if err := db.Where("name = ?", name).Take(&r).Error; err != nil {
		if errors.Is(err, gorm.ErrRecordNotFound) {
			err = model.Errorf(model.KindNotFound, "no site %q", name)
		}
		return model.Site{}, err
	}
	about, err := topicsOf(db, []string{name})
	if err != nil {
		return model.Site{}, err
	}
	out := model.Site{Name: r.Name, Items: r.Items, Topics: about[name]}
	if err := db.Model(&jobRow{}).Where("id IN (?)", db.Model(&jobDomainRow{}).Select("job").Where("domain = ?", name)).
		Order("name").Limit(20).Pluck("name", &out.Jobs).Error; err != nil {
		return out, err
	}
	var patterns []urlPatternRow
	if err := db.Omit("vector").Where("domain = ?", name).Order("pages DESC, pattern").Limit(40).Find(&patterns).Error; err != nil {
		return out, err
	}
	for _, p := range patterns {
		out.Patterns = append(out.Patterns, model.URLPattern{Shape: p.shape()})
	}
	if r.Vector == nil {
		return out, nil
	}
	best, err := nearest[string](db.Model(&domainRow{}).Select("name", "vector").Where("name <> ? AND embedding = ? AND vector IS NOT NULL", name, r.Embedding), unblob(r.Vector), limit)
	for _, b := range best {
		out.Similar = append(out.Similar, model.Near{Name: b.key, Score: b.score})
	}
	return out, err
}

func (r urlPatternRow) shape() model.Shape {
	return model.Shape{Pattern: r.Pattern, Example: r.Example, Pages: int(r.Pages), Items: int(r.Items)}
}

// SimilarPatterns returns the URL patterns most like a vector, but for those
// of one site.
func (s *Store) SimilarPatterns(ctx context.Context, name string, v []float32, but string, limit int) ([]model.URLPattern, error) {
	db := s.db.WithContext(ctx)
	// The key is both columns: neither has a line break in it.
	best, err := nearest[string](db.Model(&urlPatternRow{}).Select("domain || ? || pattern, vector", "\n").
		Where("domain <> ? AND embedding = ? AND vector IS NOT NULL", but, name), v, limit)
	if err != nil {
		return nil, err
	}
	out := []model.URLPattern{}
	for _, b := range best {
		domain, pattern, _ := strings.Cut(b.key, "\n")
		var r urlPatternRow
		if err := db.Omit("vector").Where("domain = ? AND pattern = ?", domain, pattern).Take(&r).Error; err != nil {
			if errors.Is(err, gorm.ErrRecordNotFound) {
				continue
			}
			return nil, fmt.Errorf("read a pattern: %w", err)
		}
		out = append(out, model.URLPattern{Domain: domain, Score: b.score, Shape: r.shape()})
	}
	return out, nil
}
