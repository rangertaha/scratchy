package topics

import (
	"strings"

	"github.com/rangertaha/scratchy/internal/model"
)

// Text is what a topic's vector is made of: its name, those above it and what
// IPTC says of it.
func (l *List) Text(t model.Topic) string {
	var names []string
	for _, p := range l.Path(t.Code) {
		names = append(names, p.Name)
	}
	return strings.Join(names, ", ") + ". " + t.Definition
}
