package store

import (
	"cmp"
	"context"
	"encoding/json"
	"maps"
	"slices"
	"strings"
	"time"

	"gorm.io/gorm"

	"github.com/rangertaha/scratchy/internal/model"
)

// Measure keeps the numbers of a run with its sites, in place of those of the run
// before. Servers that are not a site of a job, such as those of images, are left
// out.
func (s *Store) Measure(ctx context.Context, sites map[string]model.SiteCounts) error {
	now := time.Now().UTC()
	return s.db.WithContext(ctx).Transaction(func(tx *gorm.DB) error {
		for _, name := range slices.Sorted(maps.Keys(sites)) { // in order, so that two runs do not wait for each other
			// The vector is not concerned, so updated stays.
			m := model.Measured(name, now, sites[name])
			if err := tx.Model(&Domain{}).Where("name = ?", name).Select("metrics").UpdateColumns(Domain{Metrics: numbers(m)}).Error; err != nil {
				return err
			}
		}
		return nil
	})
}

// numbers are a site's numbers by name, and metricsOf the other way round.
func numbers(m model.SiteMetrics) map[string]float64 {
	out := map[string]float64{}
	var all map[string]any
	_ = json.Unmarshal([]byte(written(m)), &all)
	for k, v := range all {
		if n, ok := v.(float64); ok {
			out[k] = n
		}
	}
	out["at"] = float64(m.At.UnixMilli())
	return out
}

func metricsOf(r Domain) model.SiteMetrics {
	m := maps.Clone(r.Metrics)
	at := m["at"]
	delete(m, "at")
	var out model.SiteMetrics
	_ = json.Unmarshal([]byte(written(m)), &out)
	out.Site, out.At = r.Name, time.UnixMilli(int64(at)).UTC()
	return out
}

// orders are the numbers that sites can be sorted by.
var orders = map[string]func(model.SiteMetrics) float64{
	"fetches":   func(m model.SiteMetrics) float64 { return float64(m.Fetches) },
	"bytes":     func(m model.SiteMetrics) float64 { return float64(m.Bytes) },
	"items":     func(m model.SiteMetrics) float64 { return float64(m.Items) },
	"throttled": func(m model.SiteMetrics) float64 { return float64(m.Throttled) },
	"slow":      func(m model.SiteMetrics) float64 { return m.AvgMillis },
	"errors":    func(m model.SiteMetrics) float64 { return float64(m.ClientErrors + m.ServerErrors + m.Failed) },
}

// SiteMetrics returns the numbers of the sites with the most of one of them.
func (s *Store) SiteMetrics(ctx context.Context, by string, limit int) ([]model.SiteMetrics, error) {
	order, ok := orders[by]
	if !ok {
		return nil, model.Invalid("sort by one of %s", strings.Join(slices.Sorted(maps.Keys(orders)), ", "))
	}
	var rows []Domain
	if err := s.db.WithContext(ctx).Select("name", "metrics").Where("metrics IS NOT NULL").Find(&rows).Error; err != nil {
		return nil, err
	}
	out := make([]model.SiteMetrics, len(rows))
	for i, r := range rows {
		out[i] = metricsOf(r)
	}
	slices.SortFunc(out, func(a, b model.SiteMetrics) int {
		return cmp.Or(cmp.Compare(order(b), order(a)), cmp.Compare(a.Site, b.Site))
	})
	return out[:min(limit, len(out))], nil
}
