package model

// Feed says which items are asked for.
type Feed struct {
	// Jobs are names of jobs or ids of runs; without any it is all.
	Jobs []string `json:"jobs,omitempty"`
	// Types are kinds of item, such as article; without any it is all.
	Types []string `json:"types,omitempty"`
	After uint64   `json:"after"`
	Limit int      `json:"limit"`
}

// FeedItem is an item with the name of its job.
type FeedItem struct {
	Record
	JobName string `json:"job_name,omitempty"`
	// Pending says that the item has not been given its type yet.
	Pending bool `json:"pending,omitempty"`
}
