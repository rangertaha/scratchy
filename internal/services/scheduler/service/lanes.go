package service

import (
	"github.com/rangertaha/scratchy/internal/extract"
	"github.com/rangertaha/scratchy/internal/model"
)

// lanes share page_limit out between the rules that take items. A start page often links to
// more articles than the limit has room for, and to no author: without a share, the rule for
// authors would never get a page. It is nil when there is nothing to share.
type lanes struct {
	rules *extract.Rules
	order []int // of the rules, those that name their pages first
	owed  int   // pages that each may have, whatever the others found
	pages []int
	// waiting are the pages of a rule that may be dropped, the last one found last.
	waiting [][]*entry
}

func newLanes(s *model.Spec) *lanes {
	l := &lanes{pages: make([]int, len(s.Rules)), waiting: make([][]*entry, len(s.Rules))}
	var open []int
	for i, r := range s.Rules {
		switch {
		case !r.Active() || len(r.Takes()) == 0:
		case len(r.Allow) > 0:
			l.order = append(l.order, i)
		default:
			open = append(open, i)
		}
	}
	l.order = append(l.order, open...)
	if len(l.order) < 2 {
		return nil
	}
	// Half of the limit is shared out evenly, and the rest goes to the best pages.
	if l.owed = *s.Settings.PageLimit / (2 * len(l.order)); l.owed == 0 {
		return nil
	}
	var err error
	if l.rules, err = extract.Compile(s); err != nil {
		return nil // the spider says so
	}
	return l
}

// of is the rule that takes items from a page, or -1.
func (l *lanes) of(url string) int {
	if l != nil {
		for _, i := range l.order {
			if l.rules.RuleAt(i, url) {
				return i
			}
		}
	}
	return -1
}

func (l *lanes) count(lane, n int) {
	if l != nil && lane >= 0 {
		l.pages[lane] += n
	}
}

func (l *lanes) push(e *entry) {
	if l != nil && e.lane >= 0 {
		l.waiting[e.lane] = append(l.waiting[e.lane], e)
	}
}

// spare reports whether a rule can lose a page and still have what it is owed.
func (l *lanes) spare(lane int) bool { return l == nil || lane < 0 || l.pages[lane] > l.owed }

// owing is the rule with the most pages, which owes one to a rule that has too few, or -1.
func (l *lanes) owing(lane int) int {
	if l == nil || lane < 0 || l.pages[lane] >= l.owed {
		return -1
	}
	most := -1
	for _, i := range l.order {
		if i != lane && l.spare(i) && len(l.waiting[i]) > 0 && (most < 0 || l.pages[i] > l.pages[most]) {
			most = i
		}
	}
	return most
}
