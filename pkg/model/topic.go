package model

// Topic is one of the IPTC Media Topics.
type Topic struct {
	Code       string `json:"code"`
	Name       string `json:"name"`
	Definition string `json:"definition,omitempty"`
	// Parent is the code of the topic above it, and empty at the top.
	Parent string `json:"parent,omitempty"`
	Level  int    `json:"level"`
	// Retired is when IPTC gave the topic up.
	Retired string            `json:"retired,omitempty"`
	Labels  map[string]string `json:"labels,omitempty"`
	// Sites is how many sites are tagged with it or with one below it.
	Sites int64 `json:"sites,omitempty"`
	// Below is how many topics are right under it.
	Below int64 `json:"below,omitempty"`
}

// TopicLevel is one step on the way from the top of the tree to a topic.
type TopicLevel struct {
	Level int    `json:"level"`
	Code  string `json:"code"`
	Name  string `json:"name"`
}

// SiteTopic is a topic that a site is about.
type SiteTopic struct {
	Code string `json:"code"`
	Name string `json:"name"`
	// Levels are the topics from the top of the tree down to this one.
	Levels []TopicLevel `json:"levels"`
	// By says where it comes from: job, items, agent or person.
	By []string `json:"by"`
	// Share is the part of the site's items that named it.
	Share float64 `json:"share,omitempty"`
}

// Who a topic of a site can come from.
const (
	TopicByJob    = "job"
	TopicByItems  = "items"
	TopicByAgent  = "agent"
	TopicByPerson = "person"
)
