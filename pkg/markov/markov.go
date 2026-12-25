// Package markov follows something that is hidden and rarely changes, such as
// whether a selector fits a site's pages, by what is seen of it.
package markov

// Chain is a hidden Markov model with two states: it holds, or it does not. At
// each step the state may change, and then something is seen that tells which it
// is, though not for certain.
type Chain struct {
	// Keep is how likely it goes on holding, and Return how likely it comes to
	// hold when it did not.
	Keep, Return float64
	// Good is how likely a good sign is while it holds, and Luck while it does
	// not.
	Good, Luck float64
}

// Unknown is the belief before anything was seen.
const Unknown = 0.5

// See returns how likely it is that the thing holds, given how likely that was
// before and what is seen now.
func (c Chain) See(before float64, good bool) float64 {
	holds := before*c.Keep + (1-before)*c.Return
	a, b := c.Good, c.Luck
	if !good {
		a, b = 1-a, 1-b
	}
	return holds * a / (holds*a + (1-holds)*b)
}
