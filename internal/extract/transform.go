package extract

import (
	"errors"
	"fmt"
	"net/url"
	"regexp"
	"slices"
	"strconv"
	"strings"
	"time"
	"unicode"

	"golang.org/x/net/html"

	"github.com/rangertaha/scratchy/internal/model"
)

// transform changes a selector's values; one it cannot read is left out.
type transform func(base *url.URL, in []string) []string

// each applies fn to every value.
func each(fn func(string) (string, bool)) transform {
	return func(_ *url.URL, in []string) []string {
		var out []string
		for _, v := range in {
			if v, ok := fn(v); ok {
				out = append(out, v)
			}
		}
		return out
	}
}

func always(fn func(string) string) transform {
	return each(func(s string) (string, bool) { return fn(s), true })
}

// Transformed runs a prop's transforms on a text that was found on a page.
func Transformed(in []model.Transform, pageURL, text string) (string, bool) {
	ts, err := compileTransforms("", in)
	if err != nil {
		return "", false
	}
	base, err := url.Parse(pageURL)
	if err != nil {
		return "", false
	}
	texts := []string{text}
	for _, t := range ts {
		texts = t(base, texts)
	}
	if len(texts) == 0 {
		return "", false
	}
	return texts[0], true
}

func compileTransform(t model.Transform) (transform, error) {
	switch t.Name {
	case "trim":
		return always(strings.TrimSpace), nil
	case "lower":
		return always(strings.ToLower), nil
	case "upper":
		return always(strings.ToUpper), nil
	case "strip_html":
		return always(stripHTML), nil
	case "unescape":
		return always(unescape), nil
	case "sanitize":
		return each(func(s string) (string, bool) {
			s = clean(strings.Map(visible, stripHTML(unescape(s))))
			return s, s != ""
		}), nil
	case "clean_url":
		return func(base *url.URL, in []string) []string {
			return each(func(s string) (string, bool) { return cleanURL(base, s) })(base, in)
		}, nil
	case "first":
		return func(_ *url.URL, in []string) []string { return in[:min(len(in), 1)] }, nil
	case "last":
		return func(_ *url.URL, in []string) []string { return in[max(len(in)-1, 0):] }, nil
	case "truncate":
		if t.Chars < 1 {
			return nil, errors.New("chars should be at least 1")
		}
		return always(func(s string) string {
			if r := []rune(s); len(r) > t.Chars {
				return strings.TrimSpace(string(r[:t.Chars]))
			}
			return s
		}), nil
	case "default":
		if t.Value == "" {
			return nil, errors.New("value is required")
		}
		return func(_ *url.URL, in []string) []string {
			if slices.ContainsFunc(in, func(s string) bool { return strings.TrimSpace(s) != "" }) {
				return in
			}
			return []string{t.Value}
		}, nil
	case "absolute_url":
		return func(base *url.URL, in []string) []string {
			return each(func(s string) (string, bool) {
				if s == "" || strings.HasPrefix(s, "#") {
					return "", false
				}
				u, err := base.Parse(s)
				if err != nil {
					return "", false
				}
				return u.String(), true
			})(base, in)
		}, nil
	case "replace":
		if t.Pattern == "" {
			return nil, errors.New("pattern is required")
		}
		re, err := regexp.Compile(t.Pattern)
		if err != nil {
			return nil, err
		}
		return always(func(s string) string { return re.ReplaceAllString(s, t.With) }), nil
	case "split":
		if t.On == "" {
			return nil, errors.New("on is required")
		}
		return func(_ *url.URL, in []string) (out []string) {
			for _, v := range in {
				for p := range strings.SplitSeq(v, t.On) {
					if p = strings.TrimSpace(p); p != "" {
						out = append(out, p)
					}
				}
			}
			return out
		}, nil
	case "join":
		return func(_ *url.URL, in []string) []string {
			if len(in) == 0 {
				return nil
			}
			return []string{strings.Join(in, t.With)}
		}, nil
	case "number":
		decimal, thousands := t.Decimal, t.Thousands
		if decimal == "" {
			decimal = "."
		}
		if thousands == "" {
			if thousands = ","; decimal == "," {
				thousands = "."
			}
		}
		if len(decimal) != 1 || decimal == thousands {
			return nil, errors.New("decimal must be one character and differ from thousands")
		}
		return each(func(s string) (string, bool) {
			n, ok := number(s, decimal, thousands)
			return strconv.FormatFloat(n, 'f', -1, 64), ok
		}), nil
	case "bool":
		return each(func(s string) (string, bool) {
			b, ok := boolean(s)
			return strconv.FormatBool(b), ok
		}), nil
	case "date":
		loc := time.UTC
		if t.Timezone != "" && t.Timezone != "Z" {
			z, err := time.Parse("-07:00", t.Timezone)
			if err != nil {
				if loc, err = time.LoadLocation(t.Timezone); err != nil {
					return nil, fmt.Errorf("timezone %q should be like +02:00 or Europe/Paris", t.Timezone)
				}
			} else {
				loc = z.Location()
			}
		}
		layouts := dateLayouts
		if t.Format != "" {
			l, err := layout(t.Format)
			if err != nil {
				return nil, err
			}
			layouts = []string{l}
		}
		return each(func(s string) (string, bool) { return date(s, layouts, loc) }), nil
	}
	return nil, errors.New("there is no such transform; use trim, lower, upper, strip_html, unescape, sanitize, absolute_url, clean_url, replace, split, join, first, last, truncate, default, number, bool or date")
}

// unescape decodes entities, which some sites escape a second time.
func unescape(s string) string {
	for range 3 {
		u := html.UnescapeString(s)
		if u == s {
			break
		}
		s = u
	}
	return s
}

// visible drops characters that cannot be seen. A joiner stays, as scripts and
// emoji need it.
func visible(r rune) rune {
	switch {
	case unicode.IsSpace(r):
		return ' '
	case r == '\u200d' || r == '\u200c':
		return r
	case unicode.Is(unicode.Cc, r) || unicode.Is(unicode.Cf, r) || r == unicode.ReplacementChar:
		return -1
	}
	return r
}

// tracking are parameters that say where a visitor came from.
var tracking = regexp.MustCompile(`^(utm_\w+|fbclid|gclid|dclid|msclkid|igshid|mc_cid|mc_eid|yclid)$`)

// cleanURL resolves a link and leaves out its fragment and tracking parameters.
// The others stay as they were written.
func cleanURL(base *url.URL, s string) (string, bool) {
	s = strings.TrimSpace(s)
	if s == "" || strings.HasPrefix(s, "#") {
		return "", false
	}
	u, err := base.Parse(s)
	if err != nil || (u.Scheme != "http" && u.Scheme != "https") {
		return "", false
	}
	var keep []string
	for p := range strings.SplitSeq(u.RawQuery, "&") {
		if name, _, _ := strings.Cut(p, "="); p != "" && !tracking.MatchString(strings.ToLower(name)) {
			keep = append(keep, p)
		}
	}
	u.RawQuery, u.ForceQuery, u.Fragment, u.RawFragment = strings.Join(keep, "&"), false, "", ""
	return u.String(), true
}

func stripHTML(s string) string {
	var b strings.Builder
	z := html.NewTokenizer(strings.NewReader(s))
	for {
		switch z.Next() {
		case html.ErrorToken:
			return clean(b.String())
		case html.TextToken:
			b.Write(z.Text())
		default:
			b.WriteByte(' ')
		}
	}
}

// clean makes runs of white space one space.
func clean(s string) string { return strings.Join(strings.Fields(s), " ") }

func digit(c byte) bool { return c >= '0' && c <= '9' }

// number reads the first number in s. Separators must part groups of three
// digits: 1,234 is a number and 4,5 is not, since it could be read two ways.
// A minus is a sign only at the start or next to a currency symbol.
func number(s, decimal, thousands string) (float64, bool) {
	s = strings.TrimSpace(s)
	start := -1
	for i := 0; i < len(s); i++ {
		if digit(s[i]) {
			start = i
			break
		}
	}
	if start < 0 {
		return 0, false
	}
	i := start
	for i < len(s) && digit(s[i]) {
		i++
	}
	digits := s[start:i]
	for strings.HasPrefix(s[i:], thousands) {
		rest := s[i+len(thousands):]
		n := 0
		for n < len(rest) && digit(rest[n]) {
			n++
		}
		if n == 0 {
			break
		}
		if n != 3 || len(s[start:i]) == 0 || len(strings.SplitN(s[start:i], thousands, 2)[0]) > 3 {
			return 0, false
		}
		digits += rest[:3]
		i += len(thousands) + 3
	}
	if strings.HasPrefix(s[i:], decimal) {
		j := i + 1
		for j < len(s) && digit(s[j]) {
			j++
		}
		if j > i+1 {
			digits += "." + s[i+1:j]
		}
	}
	before := s[:start]
	if p, ok := strings.CutSuffix(before, decimal); ok && !letterEnd(p) { // .5
		if frac := s[start:i]; digits == frac {
			digits, before = "0."+digits, p
		}
	}
	// What precedes the number, less currency symbols and spaces.
	sign := strings.TrimRight(before, "$€£¥₹ ")
	if sign == "-" || sign == "−" || (strings.HasSuffix(before, "-") && strings.Trim(before, "$€£¥₹ -") == "") {
		digits = "-" + digits
	}
	n, err := strconv.ParseFloat(digits, 64)
	return n, err == nil
}

func letterEnd(s string) bool {
	if s == "" {
		return false
	}
	c := s[len(s)-1] | 0x20
	return c >= 'a' && c <= 'z'
}

func boolean(s string) (value, ok bool) {
	switch strings.ToLower(strings.TrimSpace(s)) {
	case "true", "yes", "on", "1":
		return true, true
	case "false", "no", "off", "0":
		return false, true
	}
	return false, false
}

// dateLayouts are the dates read without a format. Numbers whose order two
// conventions read two ways, such as 09/10/2026, are not among them.
var dateLayouts = []string{
	time.RFC3339Nano, "2006-01-02T15:04:05.999999999", "2006-01-02T15:04:05Z0700", "2006-01-02T15:04Z07:00", "2006-01-02T15:04",
	"2006-01-02 15:04:05.999999999Z07:00", "2006-01-02 15:04:05 Z0700", "2006-01-02 15:04:05.999999999", "2006-01-02 15:04",
	"2006-01-02", "2006/01/02", "2006.01.02",
	time.RFC1123Z, time.RFC1123, "Mon, 2 Jan 2006 15:04:05 -0700", "Mon, 2 Jan 2006 15:04:05 MST", "2 Jan 2006 15:04:05 -0700",
	"2 January 2006", "January 2 2006", "2 Jan 2006", "Jan 2 2006",
	"Monday 2 January 2006", "Monday January 2 2006", "Mon 2 Jan 2006", "Mon Jan 2 2006",
}

var (
	ordinal = regexp.MustCompile(`\b(\d{1,2})(st|nd|rd|th)\b`)
	sept    = regexp.MustCompile(`(?i)\bsept\b`)
)

func date(s string, layouts []string, loc *time.Location) (string, bool) {
	s = clean(s)
	words := strings.NewReplacer(",", "", ".", "").Replace(ordinal.ReplaceAllString(s, "$1"))
	words = sept.ReplaceAllString(clean(words), "Sep")
	for _, l := range layouts {
		for _, v := range []string{s, words} {
			t, err := time.ParseInLocation(l, v, loc)
			if err != nil {
				continue
			}
			// Go reads an unknown zone name as UTC; only GMT and UTC are.
			if name, off := t.Zone(); strings.Contains(l, "MST") && off == 0 && name != "GMT" && name != "UTC" {
				continue
			}
			return t.UTC().Format(time.RFC3339Nano), true
		}
	}
	return "", false
}

// layout turns a strftime format into Go's.
func layout(f string) (string, error) {
	codes := map[byte]string{
		'Y': "2006", 'y': "06", 'm': "01", 'd': "02", 'e': "_2", 'H': "15", 'I': "03", 'M': "04", 'S': "05",
		'p': "PM", 'b': "Jan", 'B': "January", 'a': "Mon", 'A': "Monday", 'z': "-0700", 'Z': "MST", 'j': "002",
		'F': "2006-01-02", 'T': "15:04:05", 'R': "15:04", '%': "%",
	}
	var b strings.Builder
	for i := 0; i < len(f); i++ {
		if f[i] != '%' {
			b.WriteByte(f[i])
			continue
		}
		i++
		if i < len(f) && f[i] == ':' { // %:z
			if i++; i < len(f) && f[i] == 'z' {
				b.WriteString("-07:00")
				continue
			}
		}
		if i >= len(f) || codes[f[i]] == "" {
			return "", fmt.Errorf("format %q has a directive that is not supported", f)
		}
		b.WriteString(codes[f[i]])
	}
	return b.String(), nil
}
