package store

import (
	"context"
	"maps"
	"slices"
	"strings"
	"time"

	"gorm.io/gorm"
	"gorm.io/gorm/clause"

	"github.com/rangertaha/scratchy/internal/model"
)

// metricDays is how long the numbers of a day are kept.
const metricDays = 90

// domainMetricRow is what happened on a site in one day, by UTC.
type domainMetricRow struct {
	Domain           string `gorm:"primaryKey"`
	Day              string `gorm:"primaryKey;size:10;index"`
	model.SiteCounts `gorm:"embedded"`
}

func (domainMetricRow) TableName() string { return "domain_metric" }

var countColumns = []string{"fetches", "cache_hits", "files", "rendered", "bytes", "millis", "ok", "redirects", "client_errors", "server_errors", "throttled", "failed", "skipped", "items", "rejected"}

// Measure adds to the numbers of sites today, and drops those that are too old.
func (s *Store) Measure(ctx context.Context, sites map[string]model.SiteCounts) error {
	now := time.Now().UTC()
	add := map[string]any{"max_millis": gorm.Expr("CASE WHEN excluded.max_millis > domain_metric.max_millis THEN excluded.max_millis ELSE domain_metric.max_millis END")}
	for _, c := range countColumns {
		add[c] = gorm.Expr("domain_metric." + c + " + excluded." + c)
	}
	var rows []domainMetricRow
	for _, d := range slices.Sorted(maps.Keys(sites)) {
		rows = append(rows, domainMetricRow{d, now.Format(time.DateOnly), sites[d]})
	}
	if len(rows) == 0 {
		return nil
	}
	return s.db.WithContext(ctx).Transaction(func(tx *gorm.DB) error {
		if err := tx.Clauses(clause.OnConflict{Columns: []clause.Column{{Name: "domain"}, {Name: "day"}}, DoUpdates: clause.Assignments(add)}).CreateInBatches(rows, 200).Error; err != nil {
			return err
		}
		return tx.Where("day < ?", now.AddDate(0, 0, -metricDays).Format(time.DateOnly)).Delete(&domainMetricRow{}).Error
	})
}

// SiteDays returns the numbers of a site for each of the last days that has any,
// the newest first.
func (s *Store) SiteDays(ctx context.Context, site string, days int) ([]model.SiteMetrics, error) {
	var rows []domainMetricRow
	if err := s.db.WithContext(ctx).Where("domain = ? AND day > ?", site, since(days)).Order("day DESC").Find(&rows).Error; err != nil {
		return nil, err
	}
	out := make([]model.SiteMetrics, len(rows))
	for i, r := range rows {
		out[i] = model.Measured(r.Domain, r.Day, r.SiteCounts)
	}
	return out, nil
}

// orders are the ways to sort sites by their numbers.
var orders = map[string]string{
	"fetches": "fetches DESC", "bytes": "bytes DESC", "items": "items DESC", "throttled": "throttled DESC", "slow": "(millis * 1.0) / (CASE WHEN fetches > cache_hits THEN fetches - cache_hits ELSE 1 END) DESC",
	"errors": "(client_errors + server_errors + failed) DESC",
}

// SiteTotals returns the numbers of sites over the last days, sorted by one of
// them: those with the most, or the slowest, first.
func (s *Store) SiteTotals(ctx context.Context, days int, by string, limit int) ([]model.SiteMetrics, error) {
	order, ok := orders[by]
	if !ok {
		return nil, model.Invalid("sort by one of %s", strings.Join(slices.Sorted(maps.Keys(orders)), ", "))
	}
	cols := []string{"domain", "MAX(max_millis) AS max_millis"}
	for _, c := range countColumns {
		cols = append(cols, "SUM("+c+") AS "+c)
	}
	db := s.db.WithContext(ctx)
	var rows []domainMetricRow
	if err := db.Table("(?) AS t", db.Model(&domainMetricRow{}).Select(strings.Join(cols, ", ")).Where("day > ?", since(days)).Group("domain")).
		Order(order).Order("domain").Limit(limit).Find(&rows).Error; err != nil {
		return nil, err
	}
	out := make([]model.SiteMetrics, len(rows))
	for i, r := range rows {
		out[i] = model.Measured(r.Domain, "", r.SiteCounts)
	}
	return out, nil
}

func since(days int) string { return time.Now().UTC().AddDate(0, 0, -days).Format(time.DateOnly) }
