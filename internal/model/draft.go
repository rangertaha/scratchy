package model

import (
	"cmp"
	"fmt"
	"net/url"
	"slices"
	"strings"
)

// Drafted is a job made from item types, as a file and as JSON.
type Drafted struct {
	Source string `json:"source"`
	Spec   Spec   `json:"spec"`
}

// Draft makes a job that looks for items of some types, to be run as it is or
// to be made to fit a site. Where pages commonly keep the properties is for the
// extractor that all jobs share for a type, so the job has only what differs.
func Draft(name string, urls []string, types []ItemType) (Drafted, error) {
	var d Drafted
	if len(urls) == 0 || len(types) == 0 {
		return d, Invalid("give at least one type and one URL to start from")
	}
	if name == "" {
		u, err := url.Parse(urls[0])
		if err != nil || u.Hostname() == "" {
			return d, Invalid("%q is not an http or https URL", urls[0])
		}
		name = strings.TrimPrefix(u.Hostname(), "www.")
	}
	d.Spec = Spec{
		Name: name, StartURLs: urls, Rules: []Rule{{ID: "items"}},
		Settings: &Settings{PageLimit: new(50), DepthLimit: new(2), Delay: "1s"},
	}
	r := &d.Spec.Rules[0]
	var about strings.Builder
	about.WriteString(`# Made from item types. Each extractor extends the one that all jobs share for its
# type, which looks where pages commonly keep the properties. Try the job, and
# where this site does otherwise, add a selector to the extractor:
#
#   selector {
#     prop  = "` + types[0].Props[0].Name + `"
#     kind  = "css"
#     value = "h1.headline"
#   }
#
# Give the rule an allow pattern, such as "^/article/", to look for items on some
# pages only.
`)
	for _, t := range types {
		if slices.Contains(r.Extractors, t.Name) {
			continue
		}
		r.Extractors = append(r.Extractors, t.Name)
		e := Extractor{Name: t.Name, ItemType: t.Name, Extends: t.Name}
		if strings.Contains(t.Name, ":") { // of a standard, and not saved as a type
			e.ItemType = ""
		}
		d.Spec.Extractors = append(d.Spec.Extractors, e)
		fmt.Fprintf(&about, "#\n# %s\n", oneLine(t.Name+": "+t.Description))
		for _, p := range t.Props {
			note := cmp.Or(p.Type, "string")
			if p.Required {
				note += ", required"
			}
			if len(p.Values) > 0 {
				note += ", one of " + strings.Join(p.Values, ", ")
			}
			fmt.Fprintf(&about, "#   %s\n", oneLine(strings.TrimSuffix(p.Name+" ("+note+"): "+p.Description, ": ")))
		}
	}
	if len(r.Extractors) == 1 {
		r.Extractor, r.Extractors = r.Extractors[0], nil
	}
	d.Source = about.String() + string(EncodeSpec(d.Spec))
	return d, nil
}

func oneLine(s string) string { return strings.Join(strings.Fields(s), " ") }
