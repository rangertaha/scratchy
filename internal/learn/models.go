package learn

import (
	"maps"
	"slices"
	"strings"

	"github.com/rangertaha/scratchy/internal/markov"
	"github.com/rangertaha/scratchy/internal/model"
)

// FitModel is the name of the model that ranks selectors.
const FitModel = "selector_fit"

// Models lists the models with their built-in values.
func Models() []model.Statistical {
	return []model.Statistical{{
		Name: FitModel,
		Description: "Whether a selector fits a kind of page. keep: it goes on fitting from one page to the next; " +
			"return: one that did not fits again; good: it finds the right value while it fits; luck: while it does not. " +
			"margin: how much likelier a selector must be to go before an earlier one; pages: on how many each was seen by then.",
		Values: map[string]float64{"keep": 0.99, "return": 0.02, "good": 0.95, "luck": 0.1, "margin": 0.4, "pages": 8},
	}}
}

// Model returns a model with its built-in values.
func Model(name string) (model.Statistical, error) {
	var names []string
	for _, m := range Models() {
		if m.Name == name {
			return m, nil
		}
		names = append(names, m.Name)
	}
	return model.Statistical{}, model.Errorf(model.KindNotFound, "no model %q; there is %s", name, strings.Join(names, ", "))
}

// CheckModel fills in the values that were left out, and refuses those that
// make no sense.
func CheckModel(m *model.Statistical) error {
	b, err := Model(m.Name)
	if err != nil {
		return err
	}
	m.Description = b.Description
	values := b.Values
	for _, k := range slices.Sorted(maps.Keys(m.Values)) {
		if _, ok := values[k]; !ok {
			return model.Invalid("model %q has no value %q; it has %s", m.Name, k, strings.Join(slices.Sorted(maps.Keys(values)), ", "))
		}
		values[k] = m.Values[k]
	}
	for _, k := range []string{"keep", "return", "good", "luck", "margin"} {
		if v := values[k]; !(v > 0 && v < 1) {
			return model.Invalid("model %q: %s must be between 0 and 1, not %v", m.Name, k, v)
		}
	}
	if values["good"] <= values["luck"] {
		return model.Invalid("model %q: good must be more than luck, or a right value would count against a selector", m.Name)
	}
	if values["keep"] <= values["return"] {
		return model.Invalid("model %q: keep must be more than return, or what was seen before would count for nothing", m.Name)
	}
	if p := values["pages"]; !(p >= 1 && p <= 1e6) {
		return model.Invalid("model %q: pages must be from 1 to 1000000, not %v", m.Name, p)
	}
	m.Values = values
	return nil
}

// Chain is the hidden Markov model with a model's values.
func Chain(m model.Statistical) markov.Chain {
	return markov.Chain{Keep: m.Values["keep"], Return: m.Values["return"], Good: m.Values["good"], Luck: m.Values["luck"]}
}
