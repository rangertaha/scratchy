package service

import (
	"net/url"
	"path"
	"slices"
	"strings"
)

// dull are parts of the addresses of pages that list others or are about the
// site, and seldom hold what a crawl is after.
var dull = []string{
	"about", "account", "advertise", "archive", "archives", "author", "authors", "calendar", "careers", "cart", "categories", "category",
	"contact", "cookies", "donate", "events", "faq", "feed", "galleries", "gallery", "help", "impressum", "imprint", "jobs", "legal",
	"login", "newsletter", "newsletters", "page", "people", "podcast", "podcasts", "privacy", "profile", "register", "rss", "search",
	"section", "sections", "shop", "signin", "sitemap", "staff", "store", "subscribe", "subscription", "tag", "tags", "terms", "topic",
	"topics", "user", "users", "video", "videos", "wp-login",
}

// promise guesses from its address how likely a page is to hold an item: 2 for one
// that looks like a story or a thing, with a title, a number or a date in it, 0 for
// lists and pages about the site, and 1 for the rest. A run with a page_limit
// would otherwise spend it on the menus, which come first on every page.
func promise(link string) int {
	u, err := url.Parse(link)
	if err != nil {
		return 1
	}
	parts := strings.FieldsFunc(strings.ToLower(u.Path), func(r rune) bool { return r == '/' })
	if len(parts) == 0 {
		switch {
		case number(u.Query().Get("p"), 1): // a post in WordPress
			return 2
		case u.RawQuery != "":
			return 0
		}
		return 1
	}
	last := parts[len(parts)-1]
	if (strings.HasPrefix(last, "index.") || last == "amp") && len(parts) > 1 {
		last = parts[len(parts)-2]
	}
	if e := path.Ext(last); len(e) > 1 && len(e) <= 6 {
		last = strings.TrimSuffix(last, e)
		parts[len(parts)-1] = strings.TrimSuffix(parts[len(parts)-1], e)
	}
	words := 0
	for _, w := range strings.FieldsFunc(last, func(r rune) bool { return strings.ContainsRune("-_+.,", r) }) {
		if len(w) > 1 {
			words++
		}
	}
	if words >= 4 {
		return 2
	}
	if slices.ContainsFunc(parts, func(p string) bool { return slices.Contains(dull, p) }) {
		return 0
	}
	for i, p := range parts {
		for _, n := range strings.FieldsFunc(p, func(r rune) bool { return r < '0' || r > '9' }) {
			if len(n) >= 5 {
				return 2
			}
		}
		if len(p) == 4 && number(p, 4) && (p[:2] == "19" || p[:2] == "20") && i+1 < len(parts) && len(parts[i+1]) <= 2 && number(parts[i+1], 1) {
			return 2 // 2026/12
		}
	}
	return 1
}

// number reports whether s is a number of at least so many digits.
func number(s string, digits int) bool {
	return len(s) >= digits && strings.Trim(s, "0123456789") == ""
}
