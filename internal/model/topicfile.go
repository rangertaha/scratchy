package model

import (
	"path/filepath"
	"regexp"

	"github.com/hashicorp/hcl/v2/hclsimple"
)

// OwnTopic starts the code of a topic that is not from IPTC.
const OwnTopic = "own:"

// Codes have 32 bytes in the database.
var topicName = regexp.MustCompile(`^[a-z0-9][a-z0-9-]{0,27}$`)

// TopicFile is a topic as a file defines it.
type TopicFile struct {
	ID   string `hcl:"id,label"`
	Name string `hcl:"name"`
	// Parent is the code or the name of the topic above, which another file
	// may define. Without one the topic is at the top.
	Parent     string            `hcl:"parent,optional"`
	Definition string            `hcl:"definition,optional"`
	Labels     map[string]string `hcl:"labels,optional"`
}

// DecodeTopics reads a file of topic blocks.
func DecodeTopics(path string, src []byte) ([]TopicFile, error) {
	var f struct {
		Topics []TopicFile `hcl:"topic,block"`
	}
	if err := hclsimple.Decode(filepath.Base(path), src, nil, &f); err != nil {
		return nil, Invalid("%s", err)
	}
	for _, t := range f.Topics {
		if !topicName.MatchString(t.ID) {
			return nil, Invalid("topic %q: use up to 28 lower-case letters, digits and -", t.ID)
		}
		if t.Name == "" {
			return nil, Invalid("topic %q has no name", t.ID)
		}
	}
	return f.Topics, nil
}
