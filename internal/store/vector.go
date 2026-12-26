package store

import (
	"cmp"
	"context"
	"database/sql/driver"
	"encoding/binary"
	"fmt"
	"maps"
	"math"
	"slices"
	"strings"
	"time"

	"gorm.io/gorm"
	"gorm.io/gorm/clause"

	"github.com/rangertaha/scratchy/internal/embed"
	"github.com/rangertaha/scratchy/internal/model"
	"github.com/rangertaha/scratchy/internal/weburl"
)

func site(raw string) string { return weburl.Site(weburl.Host(raw)) }

// Vector is a vector as it is stored: nil is NULL and waits, and an empty one is of what
// has nothing to make one of.
type Vector []byte

// Value implements driver.Valuer. SQLite would take nil for an empty one.
func (v Vector) Value() (driver.Value, error) {
	if v == nil {
		return nil, nil
	}
	return []byte(v), nil
}

// GormDataType says which kind of column it needs.
func (Vector) GormDataType() string { return "bytes" }

func blob(v []float32) Vector {
	b := make(Vector, 0, 4*len(v))
	for _, x := range v {
		b = binary.LittleEndian.AppendUint32(b, math.Float32bits(x))
	}
	return b
}

// embedded is a condition that there is a vector.
const embedded = "vector IS NOT NULL AND LENGTH(vector) > 0"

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

func sorted(names []string) []string {
	return slices.DeleteFunc(slices.Compact(slices.Sorted(slices.Values(names))), func(n string) bool { return n == "" })
}

// mark has the vectors of sites made again. They go in order, so that two of these
// cannot block each other.
func mark(tx *gorm.DB, ids []uint64) error {
	for _, id := range slices.Compact(slices.Sorted(slices.Values(ids))) {
		if err := tx.Model(&Domain{}).Where("id = ?", id).UpdateColumns(map[string]any{"vector": nil, "updated": time.Now().UnixNano()}).Error; err != nil {
			return err
		}
	}
	return nil
}

// addDomains adds the sites that are not there yet, and returns the ids of all.
func addDomains(tx *gorm.DB, names []string) (map[string]uint64, error) {
	names = sorted(names)
	out := map[string]uint64{}
	for part := range slices.Chunk(names, 500) {
		for again := range 2 {
			var rows []Domain
			if err := tx.Select("id", "name").Where("name IN ?", part).Find(&rows).Error; err != nil {
				return nil, err
			}
			for _, r := range rows {
				out[r.Name] = r.ID
			}
			var add []Domain
			for _, n := range part {
				if out[n] == 0 {
					add = append(add, Domain{Name: n})
				}
			}
			if len(add) == 0 || again == 1 {
				break
			}
			if err := tx.Clauses(clause.OnConflict{DoNothing: true}).Create(&add).Error; err != nil {
				return nil, err
			}
		}
	}
	return out, nil
}

// sitesOf lists the sites that a job is for.
func sitesOf(spec *model.Spec) (names []string) {
	for _, d := range spec.Domains {
		names = append(names, weburl.Site(d))
	}
	for _, u := range spec.StartURLs {
		names = append(names, site(u))
	}
	return sorted(names)
}

// linkDomains writes down which sites a job is for.
func linkDomains(tx *gorm.DB, job uint64, spec *model.Spec) error {
	names := sitesOf(spec)
	ids, err := addDomains(tx, names)
	if err != nil {
		return err
	}
	if err := mark(tx, slices.Collect(maps.Values(ids))); err != nil {
		return err
	}
	if err := tx.Where("job_id = ?", job).Delete(&Domains{}).Error; err != nil {
		return err
	}
	rows := make([]Domains, len(names))
	for i, n := range names {
		rows[i] = Domains{JobID: job, DomainID: ids[n], Weight: 1}
	}
	if len(rows) == 0 {
		return nil
	}
	return tx.CreateInBatches(rows, 500).Error
}

// dropDomains forgets those sites that have no job.
func dropDomains(tx *gorm.DB, ids []uint64) error {
	for part := range slices.Chunk(ids, 500) {
		if err := tx.Where("NOT EXISTS (SELECT 1 FROM domains WHERE domains.domain_id = domain.id)").
			Where("id IN ?", part).Delete(&Domain{}).Error; err != nil {
			return err
		}
	}
	return nil
}

func putPatterns(tx *gorm.DB, shapes []model.Shape) error {
	var names []string
	for _, s := range shapes {
		if s.Pattern != "" {
			names = append(names, site(s.Example))
		}
	}
	ids, err := addDomains(tx, names)
	if err != nil {
		return err
	}
	var rows []URLPattern
	for _, s := range shapes {
		if id := ids[site(s.Example)]; s.Pattern != "" && id > 0 {
			rows = append(rows, URLPattern{DomainID: id, Pattern: s.Pattern, Example: s.Example, Metrics: map[string]float64{"pages": float64(s.Pages), "items": float64(s.Items)}})
		}
	}
	if len(rows) == 0 {
		return nil
	}
	same := func(a, b URLPattern) int {
		return cmp.Or(cmp.Compare(a.DomainID, b.DomainID), cmp.Compare(a.Pattern, b.Pattern))
	}
	slices.SortFunc(rows, same)
	rows = slices.CompactFunc(rows, func(a, b URLPattern) bool { return same(a, b) == 0 })
	return tx.Clauses(clause.OnConflict{
		Columns:   []clause.Column{{Name: "domain_id"}, {Name: "pattern"}},
		DoUpdates: clause.AssignmentColumns([]string{"example", "metrics", "updated"}),
	}).Create(&rows).Error
}

// Embedded says that vectors are now made by a model. If those there are by another,
// all are made again.
func (s *Store) Embedded(ctx context.Context, name string) error {
	return s.db.WithContext(ctx).Transaction(func(tx *gorm.DB) error {
		other := false
		for _, of := range []any{&Topic{}, &URLPattern{}} {
			var n int64
			if err := tx.Model(of).Where("vector_model NOT IN ?", []string{"", name}).Limit(1).Count(&n).Error; err != nil {
				return err
			}
			other = other || n > 0
		}
		if !other {
			return nil
		}
		for _, err := range []error{
			tx.Model(&ItemType{}).Where("vector IS NOT NULL").UpdateColumn("vector", nil).Error,
			tx.Model(&Domain{}).Where("vector IS NOT NULL").UpdateColumn("vector", nil).Error,
			tx.Model(&URLPattern{}).Where("vector_model <> ''").UpdateColumns(map[string]any{"vector": nil, "vector_model": ""}).Error,
			tx.Model(&Topic{}).Where("vector_model <> ''").UpdateColumns(map[string]any{"vector": nil, "vector_model": ""}).Error,
		} {
			if err != nil {
				return err
			}
		}
		return nil
	})
}

// PatternsToEmbed lists URL patterns without a vector.
func (s *Store) PatternsToEmbed(ctx context.Context, limit int) ([]model.Unembedded, error) {
	var rows []URLPattern
	if err := s.db.WithContext(ctx).Select("id", "pattern").Where("vector_model = ''").Limit(limit).Find(&rows).Error; err != nil {
		return nil, err
	}
	out := make([]model.Unembedded, len(rows))
	for i, r := range rows {
		out[i] = model.Unembedded{Seq: r.ID, Text: weburl.PatternText(r.Pattern)}
	}
	return out, nil
}

// DomainsToEmbed lists sites without a vector, with what their jobs say of them. A busy
// site waits until nothing new came for a while.
func (s *Store) DomainsToEmbed(ctx context.Context, limit int, wait time.Duration) ([]model.Unembedded, error) {
	var rows []Domain
	if err := s.db.WithContext(ctx).Select("id", "name", "updated").Preload("Jobs", func(q *gorm.DB) *gorm.DB {
		return q.Select("id", "name", "title", "description", "topics", "hosts").Order("name")
	}).Where("vector IS NULL AND updated < ?", time.Now().Add(-wait).UnixNano()).Order("updated").Limit(limit).Find(&rows).Error; err != nil {
		return nil, err
	}
	l, err := allTopics(s.db.WithContext(ctx))
	if err != nil {
		return nil, err
	}
	out := make([]model.Unembedded, len(rows))
	for i, r := range rows {
		about := []string{weburl.PatternText(r.Name)}
		for _, j := range r.Jobs[:min(len(r.Jobs), 5)] {
			if len(j.Hosts) < 10 { // one for many sites says little of each
				about = append(about, j.Title, j.Description)
				for _, code := range slices.Sorted(maps.Keys(j.Topics)) {
					about = append(about, nameOf(l, code))
				}
			}
		}
		out[i] = model.Unembedded{Seq: r.ID, Name: r.Name, Version: r.Updated, Text: strings.Join(slices.DeleteFunc(about, func(t string) bool { return t == "" }), "\n")}
	}
	return out, nil
}

// SetPatternVectors stores the vectors of URL patterns.
func (s *Store) SetPatternVectors(ctx context.Context, name string, rows []model.Unembedded, vectors [][]float32) error {
	return s.setVectors(ctx, &URLPattern{}, name, rows, vectors)
}

func (s *Store) setVectors(ctx context.Context, of any, name string, rows []model.Unembedded, vectors [][]float32) error {
	return s.db.WithContext(ctx).Transaction(func(tx *gorm.DB) error {
		for i, r := range rows {
			if err := tx.Model(of).Where("id = ?", r.Seq).UpdateColumns(map[string]any{"vector": blob(vectors[i]), "vector_model": name}).Error; err != nil {
				return err
			}
		}
		return nil
	})
}

// SetDomainVectors stores the vectors of sites.
func (s *Store) SetDomainVectors(ctx context.Context, rows []model.Unembedded, vectors [][]float32) error {
	return renew(s.db.WithContext(ctx).Model(&Domain{}), rows, vectors)
}

// renew stores vectors that wait to be made again. What came up meanwhile has changed the
// time, and then they go on waiting.
func renew(of *gorm.DB, rows []model.Unembedded, vectors [][]float32) error {
	for i, r := range rows {
		if err := of.Session(&gorm.Session{}).Where("id = ? AND updated = ?", r.Seq, r.Version).UpdateColumn("vector", blob(vectors[i])).Error; err != nil {
			return err
		}
	}
	return nil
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

// Sites lists the sites there are, by name after another.
func (s *Store) Sites(ctx context.Context, search, after, topic string, limit int) ([]model.Site, error) {
	db := s.db.WithContext(ctx)
	l, err := allTopics(db)
	if err != nil {
		return nil, err
	}
	find := func() *gorm.DB {
		q := db.Where("domain.name > ?", after)
		if search != "" {
			q = q.Where("domain.name LIKE ? ESCAPE '!'", "%"+like(strings.ToLower(search))+"%")
		}
		return q
	}
	out := []model.Site{}
	if topic != "" {
		t, ok := l.Find(topic)
		if !ok {
			return nil, model.Errorf(model.KindNotFound, "no topic %q", topic)
		}
		under := l.Under(t.Code)
		return out, tagged(find(), func(site string, codes []string) bool {
			if slices.ContainsFunc(codes, func(c string) bool { return c == t.Code || slices.Contains(under, c) }) {
				out = append(out, model.Site{Name: site, Topics: topicsOf(l, codes)})
			}
			return len(out) < limit
		})
	}
	var names []string
	if err := find().Model(&Domain{}).Order("domain.name").Limit(limit).Pluck("name", &names).Error; err != nil {
		return nil, err
	}
	about := map[string][]string{}
	if err := tagged(db.Where("domain.name IN ?", names), func(site string, codes []string) bool {
		about[site] = codes
		return true
	}); err != nil {
		return nil, err
	}
	for _, n := range names {
		out = append(out, model.Site{Name: n, Topics: topicsOf(l, about[n])})
	}
	return out, nil
}

// Site returns a site with its jobs, its kinds of URL and the sites most like
// it.
func (s *Store) Site(ctx context.Context, name string, limit int) (model.Site, error) {
	db := s.db.WithContext(ctx)
	var r Domain
	if err := db.Preload("Jobs", func(q *gorm.DB) *gorm.DB { return q.Select("id", "name").Order("name").Limit(20) }).
		Preload("Patterns", func(q *gorm.DB) *gorm.DB { return q.Omit("vector") }).
		Where("name = ?", name).Take(&r).Error; err != nil {
		if missing(err) {
			err = model.Errorf(model.KindNotFound, "no site %q", name)
		}
		return model.Site{}, err
	}
	l, err := allTopics(db)
	if err != nil {
		return model.Site{}, err
	}
	out := model.Site{Name: r.Name}
	if err := tagged(db.Where("domain.id = ?", r.ID), func(_ string, codes []string) bool {
		out.Topics = topicsOf(l, codes)
		return true
	}); err != nil {
		return out, err
	}
	if r.Metrics != nil {
		out.Metrics = new(metricsOf(r))
	}
	for _, j := range r.Jobs {
		out.Jobs = append(out.Jobs, j.Name)
	}
	for _, p := range r.Patterns {
		out.Patterns = append(out.Patterns, model.URLPattern{Shape: shapeOf(p)})
	}
	slices.SortFunc(out.Patterns, func(a, b model.URLPattern) int {
		return cmp.Or(cmp.Compare(b.Pages, a.Pages), cmp.Compare(a.Pattern, b.Pattern))
	})
	out.Patterns = out.Patterns[:min(len(out.Patterns), 40)]
	if len(r.Vector) == 0 {
		return out, nil
	}
	best, err := nearest[string](db.Model(&Domain{}).Select("name", "vector").Where("name <> ?", name).Where(embedded), unblob(r.Vector), limit)
	for _, b := range best {
		out.Similar = append(out.Similar, model.Near{Name: b.key, Score: b.score})
	}
	return out, err
}

func shapeOf(r URLPattern) model.Shape {
	return model.Shape{Pattern: r.Pattern, Example: r.Example, Pages: int(r.Metrics["pages"]), Items: int(r.Metrics["items"])}
}

// SimilarPatterns returns the URL patterns most like a vector, but for those
// of one site.
func (s *Store) SimilarPatterns(ctx context.Context, name string, v []float32, but string, limit int) ([]model.URLPattern, error) {
	db := s.db.WithContext(ctx)
	best, err := nearest[uint64](db.Model(&URLPattern{}).Select("id", "vector").Where("vector_model = ?", name).Where(embedded).
		Where("domain_id NOT IN (?)", db.Model(&Domain{}).Select("id").Where("name = ?", but)), v, limit)
	if err != nil {
		return nil, err
	}
	out := []model.URLPattern{}
	for _, b := range best {
		var r URLPattern
		if err := db.Omit("vector").Where("id = ?", b.key).Take(&r).Error; err != nil {
			if missing(err) {
				continue
			}
			return nil, fmt.Errorf("read a pattern: %w", err)
		}
		p := model.URLPattern{Score: b.score, Shape: shapeOf(r)}
		if err := db.Model(&Domain{}).Where("id = ?", r.DomainID).Select("name").Scan(&p.Domain).Error; err != nil {
			return nil, err
		}
		out = append(out, p)
	}
	return out, nil
}
