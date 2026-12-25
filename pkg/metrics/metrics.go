// Package metrics is how a service counts what it does. Each instance of a
// service has a Set; its samples travel as Prometheus text, and Merge puts
// those of all instances together.
package metrics

import (
	"fmt"
	"maps"
	"slices"
	"strings"

	"github.com/prometheus/client_golang/prometheus"
	"github.com/prometheus/client_golang/prometheus/promauto"
	dto "github.com/prometheus/client_model/go"
	"github.com/prometheus/common/expfmt"
	"github.com/prometheus/common/model"
)

// Set holds the metrics of one instance of a service. A metric x of the
// service s is named scratchy_s_x.
type Set struct {
	reg    *prometheus.Registry
	make   promauto.Factory
	prefix string
}

// New returns the set of a service.
func New(service string) *Set {
	reg := prometheus.NewRegistry()
	return &Set{reg, promauto.With(reg), "scratchy_" + service + "_"}
}

// Counter adds a counter. Its name should end in _total.
func (s *Set) Counter(name, help string, labels ...string) *prometheus.CounterVec {
	return s.make.NewCounterVec(prometheus.CounterOpts{Name: s.prefix + name, Help: help}, labels)
}

// Gauge adds a value that goes up and down.
func (s *Set) Gauge(name, help string, labels ...string) *prometheus.GaugeVec {
	return s.make.NewGaugeVec(prometheus.GaugeOpts{Name: s.prefix + name, Help: help}, labels)
}

// Seconds adds a histogram of how long something takes.
func (s *Set) Seconds(name, help string, labels ...string) *prometheus.HistogramVec {
	return s.make.NewHistogramVec(prometheus.HistogramOpts{
		Name: s.prefix + name, Help: help, Buckets: []float64{.005, .025, .1, .25, .5, 1, 2.5, 5, 10, 30},
	}, labels)
}

// Common adds a value every service has, read when a sample is taken.
func (s *Set) Common(name, help string, counter bool, read func() float64) {
	if counter {
		s.make.NewCounterFunc(prometheus.CounterOpts{Name: "scratchy_" + name, Help: help}, read)
		return
	}
	s.make.NewGaugeFunc(prometheus.GaugeOpts{Name: "scratchy_" + name, Help: help}, read)
}

// Text is a sample of the set.
func (s *Set) Text() (string, error) {
	families, err := s.reg.Gather()
	if err != nil {
		return "", err
	}
	return Encode(families)
}

// Encode writes metrics in the Prometheus text format.
func Encode(families []*dto.MetricFamily) (string, error) {
	var b strings.Builder
	enc := expfmt.NewEncoder(&b, expfmt.NewFormat(expfmt.TypeTextPlain))
	for _, f := range families {
		if err := enc.Encode(f); err != nil {
			return "", err
		}
	}
	return b.String(), nil
}

// Merged is metrics from many sets.
type Merged map[string]*dto.MetricFamily

// Add adds a sample, with labels that say where it is from.
func (m Merged) Add(text string, from map[string]string) error {
	p := expfmt.NewTextParser(model.UTF8Validation)
	families, err := p.TextToMetricFamilies(strings.NewReader(text))
	if err != nil {
		return err
	}
	for name, f := range families {
		have := m[name]
		if have == nil {
			have = &dto.MetricFamily{Name: f.Name, Help: f.Help, Type: f.Type}
			m[name] = have
		}
		if have.GetType() != f.GetType() { // two versions of scratchy disagree
			continue
		}
		for _, x := range f.Metric {
			for _, k := range slices.Sorted(maps.Keys(from)) {
				x.Label = append(x.Label, &dto.LabelPair{Name: new(k), Value: new(from[k])})
			}
			have.Metric = append(have.Metric, x)
		}
	}
	return nil
}

// Families returns the metrics by name.
func (m Merged) Families() []*dto.MetricFamily {
	out := make([]*dto.MetricFamily, 0, len(m))
	for _, name := range slices.Sorted(maps.Keys(m)) {
		out = append(out, m[name])
	}
	return out
}

// Value is one metric. Of a histogram Value is the average and Count how many
// there were.
type Value struct {
	Name   string            `json:"name"`
	Type   string            `json:"type"`
	Labels map[string]string `json:"labels,omitempty"`
	Value  float64           `json:"value"`
	Count  uint64            `json:"count,omitempty"`
}

// Values lists the metrics one by one.
func (m Merged) Values() []Value {
	out := []Value{}
	for _, f := range m.Families() {
		for _, x := range f.Metric {
			v := Value{Name: f.GetName(), Type: strings.ToLower(f.GetType().String()), Labels: map[string]string{}}
			for _, l := range x.Label {
				v.Labels[l.GetName()] = l.GetValue()
			}
			switch {
			case x.Counter != nil:
				v.Value = x.Counter.GetValue()
			case x.Gauge != nil:
				v.Value = x.Gauge.GetValue()
			case x.Histogram != nil:
				if v.Count = x.Histogram.GetSampleCount(); v.Count > 0 {
					v.Value = x.Histogram.GetSampleSum() / float64(v.Count)
				}
			}
			out = append(out, v)
		}
	}
	return out
}

// Class is an HTTP status as 2xx, 3xx and so on.
func Class(status int) string { return fmt.Sprintf("%dxx", status/100) }
