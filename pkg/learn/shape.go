package learn

import (
	"net/url"
	"regexp"
	"strings"
)

// class says what kind of path segment s is: a number, a slug or id that
// differs from page to page, or a word that names a part of the site.
func class(s string) string {
	digits := strings.Count(s, "") - 1 - len(strings.Trim(s, "0123456789"))
	switch {
	case s != "" && strings.Trim(s, "0123456789") == "":
		return `\d+`
	case strings.Count(s, "-") >= 2 || strings.Count(s, "_") >= 2 || len(s) > 24 || digits >= 4 || strings.Contains(s, "%"):
		return "slug"
	}
	return s
}

func split(raw string) (segments, params []string, ok bool) {
	u, err := url.Parse(raw)
	if err != nil {
		return nil, nil, false
	}
	path := strings.Trim(u.EscapedPath(), "/")
	if path == "" {
		return nil, nil, false
	}
	for pair := range strings.SplitSeq(u.RawQuery, "&") {
		if name, _, _ := strings.Cut(pair, "="); name != "" {
			params = append(params, name)
		}
	}
	return strings.Split(path, "/"), params, true
}

// Shape is a key that pages of one template share, such as those of all tags:
// the first part of the path, how many there are, and the names of the query's
// parameters. It is empty for a home page.
func Shape(raw string) string {
	segments, params, ok := split(raw)
	if !ok {
		return ""
	}
	return class(segments[0]) + "|" + strings.Repeat("/", len(segments)) + "|" + strings.Join(params, "&")
}

// pattern is a regular expression for the path and query of URLs of one shape.
// What is the same in all of them stays as it is.
func pattern(urls []string) string {
	var all [][]string
	var params []string
	slash := 0
	for _, raw := range urls {
		segments, p, ok := split(raw)
		if !ok {
			return ""
		}
		all, params = append(all, segments), p
		if u, _ := url.Parse(raw); strings.HasSuffix(u.Path, "/") {
			slash++
		}
	}
	var b strings.Builder
	b.WriteString("^")
	fixed := false // whether anything in it is of this shape only
	for i := range all[0] {
		same, digits := true, true
		for _, s := range all {
			same = same && s[i] == all[0][i]
			digits = digits && class(s[i]) == `\d+`
		}
		b.WriteString("/")
		switch {
		case same:
			fixed = true
			b.WriteString(regexp.QuoteMeta(all[0][i]))
		case digits:
			b.WriteString(`\d+`)
		default:
			b.WriteString(ending(all, i))
		}
	}
	if slash > 0 {
		b.WriteString("/")
		if slash < len(urls) {
			b.WriteString("?")
		}
	}
	for i, p := range params {
		fixed = true
		b.WriteString(map[bool]string{true: `\?`, false: "&"}[i == 0])
		b.WriteString(regexp.QuoteMeta(p) + "=[^&]*")
	}
	if !fixed {
		return ""
	}
	return b.String() + "$"
}

// ending matches any segment, with the extension they all have if there is one.
func ending(all [][]string, i int) string {
	ext := func(s string) string {
		if n := strings.LastIndexByte(s, '.'); n > 0 && len(s)-n <= 6 {
			return s[n:]
		}
		return ""
	}
	e := ext(all[0][i])
	for _, s := range all {
		if ext(s[i]) != e {
			return "[^/?]+"
		}
	}
	return "[^/?]+" + regexp.QuoteMeta(e)
}
