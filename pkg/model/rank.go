package model

import (
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
)

// Belief is how likely a selector fits the pages of one kind of a site.
type Belief struct {
	Site  string `json:"site"`
	Shape string `json:"shape"`
	Prop  string `json:"prop"`
	// Selector is its key, and Text what it says.
	Selector string  `json:"selector"`
	Text     string  `json:"text"`
	Fits     float64 `json:"fits"`
	Seen     int     `json:"seen"`
}

// Ranking is the order in which a run tries the selectors of a prop on one kind
// of page.
type Ranking struct {
	Site      string   `json:"site"`
	Shape     string   `json:"shape"`
	Extractor string   `json:"extractor"`
	Prop      string   `json:"prop"`
	Order     []string `json:"order"`
}

// Key is the same for selectors that find the same, whatever their priority and weight.
func (s Selector) Key() string {
	s.Prop, s.Field, s.Priority, s.Weight = "", "", 0, nil
	b, _ := json.Marshal(s)
	h := sha256.Sum256(b)
	return hex.EncodeToString(h[:8])
}
