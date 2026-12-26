package extract

import (
	"testing"
	"time"
)

func TestSpoken(t *testing.T) {
	for in, want := range map[string]string{
		"14. Oktober 2026 10:20":          "2026-10-14T10:20:00Z",
		"Mittwoch, 23. Dezember 2026":     "2026-12-23T00:00:00Z",
		"3. März 2026 um 8:05 Uhr":        "2026-03-03T08:05:00Z",
		"23/12/2026 at 8:57 am":           "2026-12-23T08:57:00Z",
		"12/23/2026 12:05 PM":             "2026-12-23T12:05:00Z",
		"December 24, 2026 at 12:30 a.m.": "2026-12-24T00:30:00Z",
		"2026/12/23, 11:00":               "2026-12-23T11:00:00Z",
		"09.10.2026 - 18:30":              "2026-10-09T18:30:00Z",
		"21 décembre 2026 à 10:51":        "2026-12-21T10:51:00Z",
		"1er janvier 2026":                "",
		"5 de enero de 2026 a las 7:30":   "2026-01-05T07:30:00Z",
		"24 грудня 2026, 09:15":           "2026-12-24T09:15:00Z",
		"24 декабря 2026 г. в 9:15":       "2026-12-24T09:15:00Z",
		"24 Aralık 2026 Perşembe":         "",
		"2026年12月23日 10:20":               "2026-12-23T10:20:00Z",
		"9/10/2026 at 8:57 am":            "",
		"10:20":                           "",
		"21 décembre à 10:51":             "",
		"31 February 2026":                "",
		"25:00 23/12/2026":                "",
		"Chapter 12 May 2026 edition":     "",
		"5 6 May 2026":                    "",
		"":                                "",
	} {
		if got, _ := date(in, dateLayouts, time.UTC); got != want {
			t.Errorf("date(%q) = %q, want %q", in, got, want)
		}
	}
}
