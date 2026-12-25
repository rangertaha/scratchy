package topics

import (
	"cmp"
	"os"
	"path/filepath"
	"reflect"
	"slices"
	"strings"
	"sync"

	"github.com/rangertaha/scratchy/internal/model"
)

var last struct {
	sync.Mutex
	own  []model.Topic
	list *List
}

// With returns the IPTC topics and some of one's own.
func With(own []model.Topic) *List {
	if len(own) == 0 {
		return IPTC()
	}
	last.Lock()
	defer last.Unlock()
	if last.list == nil || !reflect.DeepEqual(last.own, own) {
		last.own = own
		last.list = index(&List{Released: IPTC().Released, Topics: slices.Concat(IPTC().Topics, own)})
	}
	return last.list
}

// Read reads the topics in a folder's .hcl files. have are the own topics there
// are already, which the files may change or put others under.
func Read(dir string, have []model.Topic) ([]model.Topic, error) {
	paths, err := filepath.Glob(filepath.Join(dir, "*.hcl"))
	if err != nil {
		return nil, err
	}
	var files []model.TopicFile
	ids := map[string]string{} // where a topic is, by its code
	for _, p := range paths {
		src, err := os.ReadFile(p) //nolint:gosec // the operator's folder
		if err != nil {
			return nil, err
		}
		l, err := model.DecodeTopics(p, src)
		if err != nil {
			return nil, err
		}
		for _, t := range l {
			code := model.OwnTopic + t.ID
			if was := ids[code]; was != "" {
				return nil, model.Invalid("topic %q is in both %s and %s", t.ID, was, p)
			}
			ids[code] = p
		}
		files = append(files, l...)
	}
	have = slices.DeleteFunc(slices.Clone(have), func(t model.Topic) bool { return ids[t.Code] != "" })
	return resolve(files, have)
}

// resolve puts topics under their parents, which come first in the result.
func resolve(files []model.TopicFile, have []model.Topic) ([]model.Topic, error) {
	var out []model.Topic
	for len(files) > 0 {
		var later []model.TopicFile
		for _, f := range files {
			l := With(slices.Concat(have, out))
			code := model.OwnTopic + f.ID
			if t, ok := l.Find(f.Name); ok {
				return nil, model.Invalid("topic %q: %s is called %q already", f.ID, t.Code, f.Name)
			}
			t := model.Topic{Code: code, Name: f.Name, Definition: f.Definition, Level: 1, Labels: f.Labels}
			if f.Parent != "" {
				p, ok := l.Find(cmp.Or(ownCode(l, f.Parent), f.Parent))
				if !ok {
					later = append(later, f)
					continue
				}
				if p.Retired != "" {
					return nil, model.Invalid("topic %q: its parent %q was retired", f.ID, f.Parent)
				}
				t.Parent, t.Level = p.Code, p.Level+1
			}
			out = append(out, t)
		}
		if len(later) == len(files) {
			return nil, model.Invalid("topic %q: there is no topic %q to put it under", later[0].ID, later[0].Parent)
		}
		files = later
	}
	return out, nil
}

// ownCode lets a parent be named by the label of its block.
func ownCode(l *List, id string) string {
	if t, ok := l.Get(model.OwnTopic + strings.TrimPrefix(id, model.OwnTopic)); ok {
		return t.Code
	}
	return ""
}
