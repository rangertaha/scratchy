package service

import (
	"context"
	"encoding/json"
	"regexp"
	"slices"
	"strings"
	"time"

	"github.com/rangertaha/scratchy/internal/bus"
	"github.com/rangertaha/scratchy/internal/model"
	jobclient "github.com/rangertaha/scratchy/internal/services/job/client"
	"github.com/rangertaha/scratchy/internal/weburl"
)

var listName = regexp.MustCompile(`^[a-z0-9][a-z0-9_-]{0,63}$`)

// ParseDomains reads the domains in text, each once, and what is not one.
func ParseDomains(text string) (domains, invalid []string) {
	seen := map[string]bool{}
	for line := range strings.Lines(text) {
		line = strings.TrimSpace(strings.TrimPrefix(line, "\ufeff"))
		if line == "" || line[0] == '#' {
			continue
		}
		if i := strings.IndexAny(line, ",;\t"); i >= 0 {
			line = line[:i]
		}
		line = strings.Trim(line, " \"'")
		d, ok := weburl.ParseDomain(line)
		if !ok {
			invalid = append(invalid, line)
		} else if !seen[d] {
			seen[d] = true
			domains = append(domains, d)
		}
	}
	return domains, invalid
}

func (s jobs) list(ctx context.Context, name string) (jobclient.List, error) {
	var l jobclient.List
	if !listName.MatchString(name) {
		return l, model.Invalid("%q is not a list name: use lower-case letters, digits, - and _", name)
	}
	ok, err := s.Bus.GetJSON(ctx, bus.DomainsBucket, name, &l)
	if err == nil && !ok {
		err = model.Errorf(model.KindNotFound, "no domain list %q", name)
	}
	return l, err
}

func (s jobs) importList(ctx context.Context, req jobclient.Import) (jobclient.Imported, error) {
	out := jobclient.Imported{List: req.List}
	if !listName.MatchString(req.List) {
		return out, model.Invalid("%q is not a list name: use lower-case letters, digits, - and _", req.List)
	}
	domains, invalid := ParseDomains(req.Text)
	out.InvalidCount, out.Invalid = len(invalid), invalid[:min(len(invalid), 20)]
	if len(domains) == 0 {
		return out, model.Invalid("there are no domains to import; the first of %d lines that are not one: %q", len(invalid), out.Invalid)
	}
	kv := s.Bus.KV(bus.DomainsBucket)
	for {
		var l jobclient.List
		var rev uint64
		e, err := kv.Get(ctx, req.List)
		if err == nil {
			rev = e.Revision()
			err = json.Unmarshal(e.Value(), &l)
		}
		if err != nil && !bus.NotFound(err) {
			return out, err
		}
		if req.Replace {
			l.Domains = nil
		}
		have := map[string]bool{}
		for _, d := range l.Domains {
			have[d] = true
		}
		out.Added = 0
		for _, d := range domains {
			if !have[d] {
				l.Domains = append(l.Domains, d)
				out.Added++
			}
		}
		slices.Sort(l.Domains)
		if len(l.Domains) > model.MaxDomains {
			return out, model.Invalid("a list holds at most %d domains; split it", model.MaxDomains)
		}
		l.Name, l.Count, l.Updated = req.List, len(l.Domains), time.Now().UTC()
		out.Total = l.Count
		data, err := json.Marshal(l)
		if err != nil {
			return out, err
		}
		if _, err = kv.Update(ctx, req.List, data, rev); bus.Conflict(err) {
			continue
		}
		return out, err
	}
}

func (s jobs) lists(ctx context.Context, name string) ([]jobclient.List, error) {
	if name != "" {
		l, err := s.list(ctx, name)
		return []jobclient.List{l}, err
	}
	out := []jobclient.List{}
	err := s.Bus.Each(ctx, bus.DomainsBucket, func(data []byte) {
		var l jobclient.List
		if json.Unmarshal(data, &l) == nil {
			l.Domains = nil
			out = append(out, l)
		}
	})
	slices.SortFunc(out, func(a, b jobclient.List) int { return strings.Compare(a.Name, b.Name) })
	return out, err
}

func (s jobs) forget(ctx context.Context, name string) (bool, error) {
	if _, err := s.list(ctx, name); err != nil {
		return false, err
	}
	return true, s.Bus.KV(bus.DomainsBucket).Delete(ctx, name)
}
