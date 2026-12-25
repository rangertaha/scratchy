package metrics

import (
	"strings"
	"testing"
)

func TestMerge(t *testing.T) {
	m := Merged{}
	for i, name := range []string{"one", "two"} {
		s := New("downloader")
		s.Counter("responses_total", "Responses.", "class").WithLabelValues(Class(200)).Add(float64(i + 1))
		s.Seconds("fetch_seconds", "Time.").WithLabelValues().Observe(0.5)
		s.Common("busy", "Busy.", false, func() float64 { return 3 })
		text, err := s.Text()
		if err != nil {
			t.Fatal(err)
		}
		if err := m.Add(text, map[string]string{"service": "downloader", "instance": name}); err != nil {
			t.Fatal(err)
		}
	}
	text, err := Encode(m.Families())
	if err != nil {
		t.Fatal(err)
	}
	for _, want := range []string{
		`scratchy_downloader_responses_total{class="2xx",instance="two",service="downloader"} 2`,
		`scratchy_downloader_fetch_seconds_count{instance="one",service="downloader"} 1`,
		`scratchy_busy{instance="one",service="downloader"} 3`,
	} {
		if !strings.Contains(text, want) {
			t.Errorf("no %s in\n%s", want, text)
		}
	}
	if strings.Count(text, "# TYPE scratchy_downloader_responses_total") != 1 {
		t.Error("a metric is declared twice")
	}
	if v := m.Values(); len(v) != 6 {
		t.Errorf("%d values: %v", len(v), v)
	}
}
