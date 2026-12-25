package model

// Statistical is a model that decisions are made by, such as the one that ranks
// selectors: a few numbers that people and agents may tune.
type Statistical struct {
	Name        string             `json:"name"`
	Description string             `json:"description,omitempty"`
	Values      map[string]float64 `json:"values"`
	// Revision is 0 while the values are the built-in ones.
	Revision int64 `json:"revision"`
}
