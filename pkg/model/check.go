package model

// Check says how a saved job's latest run went, and what to do about it.
type Check struct {
	Job      string `json:"job"`
	Revision int64  `json:"revision"`
	Run      string `json:"run,omitempty"`
	State    State  `json:"state,omitempty"`
	// Final is false while the run goes on: more may be found then.
	Final bool `json:"final"`
	// OK is true when a run found items and nothing is broken. There may still
	// be warnings.
	OK    bool `json:"ok"`
	Pages int  `json:"pages"`
	Items int  `json:"items"`
	// Findings are what is wrong, errors first.
	Findings []Finding `json:"findings"`
	// Learned is what the analyzer changed after the run by itself.
	Learned []string `json:"learned,omitempty"`
	// Sample is a few items to compare with their pages.
	Sample []Record `json:"sample,omitempty"`
}

// How bad a finding is.
const (
	Broken  = "error"
	Warning = "warning"
)

// Finding is one thing that is wrong with a job.
type Finding struct {
	Severity  string `json:"severity"`
	Problem   string `json:"problem"`
	Extractor string `json:"extractor,omitempty"`
	Prop      string `json:"prop,omitempty"`
	// Examples are pages that show it.
	Examples []string `json:"examples,omitempty"`
	Fix      string   `json:"fix"`
}
