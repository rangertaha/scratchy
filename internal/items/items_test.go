package items

import (
	"context"
	"crypto/sha256"
	"encoding/base32"
	"encoding/hex"
	"errors"
	"fmt"
	"log/slog"
	"slices"
	"strings"
	"testing"
	"time"

	"github.com/rangertaha/scratchy/internal/bus"
	"github.com/rangertaha/scratchy/internal/config"
	"github.com/rangertaha/scratchy/internal/model"
)

func open(t *testing.T, limits *config.Items) *Items {
	t.Helper()
	b, err := bus.Open(t.Context(), &config.NATS{Listen: config.Off, Replicas: 1, Items: limits}, t.TempDir(), slog.New(slog.DiscardHandler))
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(b.Close)
	return New(b)
}

func item(job, run, kind string, n int) model.Record {
	return model.Record{JobName: job, Job: run, Type: kind, Item: "x", URL: fmt.Sprintf("https://www.%s.example/%d", run, n), Data: map[string]any{"n": n}}
}

func numbers(l []model.Record) (out []int) {
	for _, r := range l {
		out = append(out, int(r.Data["n"].(float64)))
	}
	return out
}

func TestItems(t *testing.T) {
	ctx, s := t.Context(), open(t, nil)
	fail := func(err error) {
		t.Helper()
		if err != nil {
			t.Fatal(err)
		}
	}
	const odd = "a job.of * > names"
	for n := range 300 {
		fail(s.Add(ctx, fmt.Sprint(n), item(odd, "r1", "article", n)))
		if n%100 == 0 {
			fail(s.Add(ctx, fmt.Sprint(n), item("b", "r2", "price", n)))
		}
	}
	// The key counts, even when the content, the type or the page is another.
	again := item(odd, "r1", "price", 7)
	again.URL, again.Data = "https://other.example/", map[string]any{"n": 1000}
	fail(s.Add(ctx, "7", again))
	for f, want := range map[Filter]uint64{
		{}: 303, {Job: odd}: 300, {Job: "a"}: 0, {Run: "r2"}: 3, {Type: "price"}: 3, {Site: "r1.example"}: 300, {Job: "b", Type: "article"}: 0, {Extractor: "x"}: 303,
	} {
		if n, err := s.Count(ctx, f); err != nil || n != want {
			t.Errorf("%+v: %d, %v, want %d", f, n, err, want)
		}
	}
	l, err := s.List(ctx, Filter{Run: "r1"}, 0, 120)
	if err != nil || len(l) != 120 || l[0].Data["n"] != 0.0 || l[119].Data["n"] != 119.0 {
		t.Fatalf("%v, %v", numbers(l), err)
	}
	if rest, err := s.List(ctx, Filter{Run: "r1"}, l[119].Seq, 1000); err != nil || len(rest) != 180 || rest[0].Data["n"] != 120.0 {
		t.Errorf("the rest: %v, %v", numbers(rest), err)
	}
	for _, c := range []struct {
		f      Filter
		before uint64
		limit  int
		want   []int
	}{
		{Filter{Job: odd}, 0, 3, []int{299, 298, 297}},
		{Filter{Job: odd}, l[5].Seq, 3, []int{4, 3, 2}},
		{Filter{Job: odd}, l[2].Seq, 9, []int{1, 0}},
		{Filter{Job: odd}, l[0].Seq, 9, nil},
		{Filter{Run: "r2"}, 0, 2, []int{200, 100}},
		{Filter{Run: "r2"}, 0, 9, []int{200, 100, 0}},
		{Filter{Run: "none"}, 0, 9, nil},
		{Filter{Site: "r2.example"}, 1 << 40, 1, []int{200}},
	} {
		if l, err := s.Latest(ctx, c.f, c.before, c.limit); err != nil || !slices.Equal(numbers(l), c.want) {
			t.Errorf("latest %d of %+v before %d: %v, %v", c.limit, c.f, c.before, numbers(l), err)
		}
	}
	one, err := s.Get(ctx, l[3].Seq)
	if err != nil || one.ID != l[3].ID || one.Seq != l[3].Seq || one.JobName != odd {
		t.Errorf("one = %+v, %v", one, err)
	}
	if _, err := s.Get(ctx, 1<<40); model.AsError(err).Kind != model.KindNotFound {
		t.Errorf("none: %v", err)
	}
	if by, err := s.Latest(ctx, Filter{ID: one.ID}, 0, 5); err != nil || len(by) != 1 || by[0].Seq != one.Seq {
		t.Errorf("by its id: %+v, %v", by, err)
	}
	fail(s.Drop(ctx, Filter{Job: odd}))
	if n, err := s.Count(ctx, Filter{}); err != nil || n != 3 {
		t.Errorf("%d are left, %v", n, err)
	}
	fail(s.Drop(ctx, Filter{Run: "r2"}))
	if l, err := s.Latest(ctx, Filter{}, 0, 5); err != nil || len(l) != 0 {
		t.Errorf("left: %v, %v", numbers(l), err)
	}
}

// TestFollow reads what is there and what comes, of some jobs only.
func TestFollow(t *testing.T) {
	ctx, s := t.Context(), open(t, nil)
	add := func(job string, n int) {
		if err := s.Add(ctx, fmt.Sprint(n), item(job, job+"1", "", n)); err != nil {
			t.Error(err)
		}
	}
	add("a", 0)
	add("b", 1)
	go func() {
		for n := 2; n < 200; n++ {
			add([]string{"a", "b", "c"}[n%3], n)
		}
	}()
	enough := errors.New("enough")
	var got []int
	short, cancel := context.WithTimeout(ctx, 30*time.Second)
	defer cancel()
	err := s.Follow(short, []Filter{{Job: "a"}, {Job: "c"}}, 0, func(r model.Record) error {
		if got = append(got, numbers([]model.Record{r})...); len(got) == 133 {
			return enough
		}
		return nil
	}, func() error { return nil })
	if !errors.Is(err, enough) || !slices.IsSorted(got) || slices.ContainsFunc(got, func(n int) bool { return n%3 == 1 }) {
		t.Errorf("%v, %v", got, err)
	}
}

// TestFull has the oldest go when there is no more room.
func TestFull(t *testing.T) {
	ctx, s := t.Context(), open(t, &config.Items{Age: "0", Size: "64KB"})
	for n := range 100 {
		r := item("a", "a1", "", n)
		sum := sha256.Sum256([]byte{byte(n)})
		r.Data["text"] = strings.Repeat(hex.EncodeToString(sum[:]), 40)
		if err := s.Add(ctx, fmt.Sprint(n), r); err != nil {
			t.Fatal(err)
		}
	}
	l, err := s.Latest(ctx, Filter{Job: "a"}, 0, 200)
	if err != nil || len(l) == 0 || len(l) > 60 || l[0].Data["n"] != 99.0 {
		t.Errorf("%v, %v", numbers(l), err)
	}
}

func TestID(t *testing.T) {
	id := func(url string, data map[string]any) string {
		t.Helper()
		id, err := ID(model.Record{URL: url, Data: data, Job: fmt.Sprint(time.Now().UnixNano()), FetchedAt: time.Now()})
		if err != nil {
			t.Fatal(err)
		}
		return id
	}
	// {"url": "u", "data": {"b": [true, null, 1.5], "a": 1}} by hand: short keys first.
	block := "a2" + "6375726c" + "6175" + "6464617461" + "a2" + "6161" + "01" + "6162" + "83" + "f5" + "f6" + "fb3ff8000000000000"
	raw, err := hex.DecodeString(block)
	if err != nil {
		t.Fatal(err)
	}
	sum := sha256.Sum256(raw)
	want := "b" + strings.ToLower(base32.StdEncoding.WithPadding(base32.NoPadding).EncodeToString(append([]byte{1, 0x71, 0x12, 32}, sum[:]...)))
	data := map[string]any{"a": 1, "b": []any{true, nil, 1.5}}
	if got := id("u", data); got != want {
		t.Errorf("%s, want %s", got, want)
	}
	if id("u", data) != id("u", map[string]any{"b": []any{true, nil, 1.5}, "a": 1.0}) {
		t.Error("the same content has two ids")
	}
	for _, other := range []string{id("v", data), id("u", map[string]any{"a": 1}), id("u", map[string]any{"a": "1", "b": []any{true, nil, 1.5}})} {
		if other == want {
			t.Error("other content has the same id")
		}
	}
	if id("u", map[string]any{"/": "not a link", "x": 1e300}) == "" {
		t.Error("no id")
	}
}
