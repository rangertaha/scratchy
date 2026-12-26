package service

import (
	"math"
	"sync"

	"github.com/rangertaha/scratchy/internal/extract"
	"github.com/rangertaha/scratchy/internal/model"
)

const (
	certain = 1.0 // of start URLs and what they redirect to
	even    = 0.5 // of a page that no rule tells anything of
	// trust is how many pages the chance that a rule states is worth. After as many the
	// pages of the run count as much as it does.
	trust = 10
)

// chances say how likely a page is to hold an item. Each starts from what its rule states,
// and moves with what the rule's pages give.
type chances struct {
	own, common *extract.Rules
	odds        []odds
}

// odds are those of one rule.
type odds struct {
	rule        int // of the job, or of the common ones
	id          string
	common      bool
	start       float64
	pages, gave int
}

func (o odds) chance() float64 {
	return (o.start*trust + float64(o.gave)) / float64(trust+o.pages)
}

var common = sync.OnceValues(func() ([]model.Rule, *extract.Rules) {
	rules, err := model.Chances()
	if err != nil {
		return nil, nil
	}
	compiled, err := extract.Compile(&model.Spec{Rules: rules, Settings: &model.Settings{}})
	if err != nil {
		return nil, nil
	}
	return rules, compiled
})

func newChances(s *model.Spec) *chances {
	c := &chances{}
	add := func(rules []model.Rule, common, open bool) {
		for i, r := range rules {
			if r.Chance != nil && r.Active() && open == (len(r.Allow) == 0) {
				c.odds = append(c.odds, odds{rule: i, id: r.ID, common: common, start: *r.Chance})
			}
		}
	}
	// A rule that names its pages knows more of them than one for all pages.
	add(s.Rules, false, false)
	add(s.Rules, false, true)
	if len(c.odds) > 0 {
		c.own, _ = extract.Compile(s) // the spider says what is wrong with it
	}
	rules, compiled := common()
	c.common = compiled
	add(rules, true, false)
	c.odds = append(c.odds, odds{rule: -1, start: even})
	return c
}

// of is the place in odds of the rule that a page goes by.
func (c *chances) of(link string) int {
	for i, o := range c.odds {
		rules := c.own
		if o.common {
			rules = c.common
		}
		if o.rule >= 0 && rules != nil && rules.RuleAt(o.rule, link) {
			return i
		}
	}
	return len(c.odds) - 1
}

// saw notes whether a page gave an item. It is true when enough has been learned since the
// last time to order the queue again: after 10 pages of a rule, 20, 40 and so on.
func (c *chances) saw(i int, gave bool) bool {
	o := &c.odds[i]
	o.pages++
	if gave {
		o.gave++
	}
	n := o.pages / trust
	return o.pages%trust == 0 && n&(n-1) == 0
}

func (c *chances) stats() (out []model.RuleStats) {
	for _, o := range c.odds {
		if !o.common && o.rule >= 0 && o.pages > 0 {
			out = append(out, model.RuleStats{Rule: o.rule, ID: o.id, Pages: o.pages, Gave: o.gave, Chance: math.Round(100*o.chance()) / 100})
		}
	}
	return out
}

// tenth is the list of weak pages that a chance belongs to.
func tenth(chance float64) int { return int(math.Round(chance * 10)) }
