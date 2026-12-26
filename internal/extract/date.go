package extract

import (
	"regexp"
	"strconv"
	"strings"
	"time"
	"unicode"
)

// months are the names of the months in the languages of most sites, in full and as they
// are shortened, January first.
var months = func() map[string]time.Month {
	out := map[string]time.Month{}
	for _, l := range []string{
		"january february march april may june july august september october november december",
		"jan feb mar apr may jun jul aug sep oct nov dec",
		"januar februar märz april mai juni juli august september oktober november dezember",
		"jänner feber mrz apr mai jun jul aug sept okt nov dez",
		"janvier février mars avril mai juin juillet août septembre octobre novembre décembre",
		"janv févr mars avr mai juin juil août sept oct nov déc",
		"enero febrero marzo abril mayo junio julio agosto septiembre octubre noviembre diciembre",
		"ene feb mar abr may jun jul ago sept oct nov dic",
		"janeiro fevereiro março abril maio junho julho agosto setembro outubro novembro dezembro",
		"jan fev mar abr mai jun jul ago set out nov dez",
		"gennaio febbraio marzo aprile maggio giugno luglio agosto settembre ottobre novembre dicembre",
		"gen feb mar apr mag giu lug ago set ott nov dic",
		"januari februari maart april mei juni juli augustus september oktober november december",
		"jan feb mrt apr mei jun jul aug sep okt nov dec",
		"januari februari mars april maj juni juli augusti september oktober november december",
		"januar februar marts april maj juni juli august september oktober november desember",
		"januari februari maret april mei juni juli agustus september oktober november desember",
		"stycznia lutego marca kwietnia maja czerwca lipca sierpnia września października listopada grudnia",
		"января февраля марта апреля мая июня июля августа сентября октября ноября декабря",
		"янв фев мар апр мая июн июл авг сен окт ноя дек",
		"січня лютого березня квітня травня червня липня серпня вересня жовтня листопада грудня",
		"ocak şubat mart nisan mayıs haziran temmuz ağustos eylül ekim kasım aralık",
		"ledna února března dubna května června července srpna září října listopadu prosince",
		"ianuarie februarie martie aprilie mai iunie iulie august septembrie octombrie noiembrie decembrie",
		"ιανουαρίου φεβρουαρίου μαρτίου απριλίου μαΐου ιουνίου ιουλίου αυγούστου σεπτεμβρίου οκτωβρίου νοεμβρίου δεκεμβρίου",
		"يناير فبراير مارس أبريل مايو يونيو يوليو أغسطس سبتمبر أكتوبر نوفمبر ديسمبر",
	} {
		for i, n := range strings.Fields(l) {
			if m, ok := out[n]; ok && m != time.Month(i+1) {
				panic("two months are called " + n)
			}
			out[n] = time.Month(i + 1)
		}
	}
	return out
}()

// between are words that stand between the parts of a date.
var between = map[string]bool{
	"at": true, "on": true, "the": true, "of": true, "um": true, "uhr": true, "à": true, "le": true, "de": true, "del": true, "a": true, "las": true,
	"às": true, "alle": true, "ore": true, "om": true, "kl": true, "klo": true, "h": true, "г": true, "в": true, "р": true, "о": true, "pukul": true, "saat": true,
}

var (
	clock   = regexp.MustCompile(`(?i)(?:^|[^\d:])(\d{1,2}):(\d{2})(?::(\d{2}))?(?:\s*([ap])\.?m\b\.?)?`)
	numeric = regexp.MustCompile(`^(\d{1,2})([/.\-])(\d{1,2})[/.\-](\d{4})$`)
	yearly  = regexp.MustCompile(`^(\d{4})[/.\-](\d{1,2})[/.\-](\d{1,2})$`)
	eastern = regexp.MustCompile(`^(\d{4})\s*[年년]\s*(\d{1,2})\s*[月월]\s*(\d{1,2})\s*[日일]$`)
)

// spoken reads a date as people write it, such as "14. Oktober 2026 um 10:20". It turns down
// one with words that it does not know, and numbers whose order two conventions read two ways.
func spoken(s string, loc *time.Location) (t time.Time, ok bool) {
	var hour, minute, second int
	if m := clock.FindStringSubmatchIndex(s); m != nil {
		part := func(i int) string {
			if m[2*i] < 0 {
				return ""
			}
			return s[m[2*i]:m[2*i+1]]
		}
		hour, _ = strconv.Atoi(part(1))
		minute, _ = strconv.Atoi(part(2))
		second, _ = strconv.Atoi(part(3))
		if half := strings.ToLower(part(4)); half != "" {
			if hour < 1 || hour > 12 {
				return t, false
			}
			hour %= 12
			if half == "p" {
				hour += 12
			}
		}
		if hour > 23 || minute > 59 || second > 59 {
			return t, false
		}
		s = s[:m[2]] + " " + s[m[1]:]
	}
	s = strings.TrimFunc(s, func(r rune) bool { return unicode.IsSpace(r) || strings.ContainsRune(",|-–—•·()", r) })
	year, month, day := 0, 0, 0
	set := func(y, m, d string) {
		year, _ = strconv.Atoi(y)
		month, _ = strconv.Atoi(m)
		day, _ = strconv.Atoi(d)
	}
	first, last := s, s
	if f := strings.FieldsFunc(s, func(r rune) bool { return unicode.IsSpace(r) || r == ',' }); len(f) > 1 {
		first, last = f[0], f[len(f)-1]
		for _, w := range f[1:] {
			if !between[strings.ToLower(w)] {
				first = s
			}
		}
	}
	if m := eastern.FindStringSubmatch(s); m != nil {
		set(m[1], m[2], m[3])
	} else if m := yearly.FindStringSubmatch(first); m != nil {
		set(m[1], m[2], m[3])
	} else if m := numeric.FindStringSubmatch(first); m != nil {
		a, _ := strconv.Atoi(m[1])
		b, _ := strconv.Atoi(m[3])
		switch {
		case m[2] == "." || a > 12 || a == b: // with dots, the day always comes first
			set(m[4], m[3], m[1])
		case b > 12:
			set(m[4], m[1], m[3])
		default:
			return t, false
		}
	} else if last != "" {
		words := strings.FieldsFunc(ordinal.ReplaceAllString(s, "$1"), func(r rune) bool { return !unicode.IsLetter(r) && !unicode.IsDigit(r) && !unicode.IsMark(r) })
		for i, w := range words {
			w = strings.ToLower(w)
			n, err := strconv.Atoi(strings.TrimSuffix(w, "º"))
			switch {
			case err == nil && len(w) == 4 && year == 0:
				year = n
			case err == nil && len(w) <= 2 && day == 0:
				day = n
			case err == nil:
				return t, false
			case months[w] != 0 && month == 0:
				month = int(months[w])
			case between[w] || i == 0: // the first may be the day of the week
			default:
				return t, false
			}
		}
	}
	if year < 1000 || month < 1 || month > 12 || day < 1 {
		return t, false
	}
	t = time.Date(year, time.Month(month), day, hour, minute, second, 0, loc)
	return t, t.Day() == day
}

// timed is a date with a time of day in numbers, year first.
var timed = regexp.MustCompile(`^(\d{4})([/-])(\d{1,2})[/-](\d{1,2})([T ,-]+\d{1,2}:\d{2}.*)$`)

// gregorian converts a date by the calendar of Iran or Thailand, where it is 1405 or 2569
// in 2026. Only one with a time of day counts: it is of our time, whatever the year says.
func gregorian(s string) string {
	m := timed.FindStringSubmatch(s)
	if m == nil {
		return s
	}
	year, _ := strconv.Atoi(m[1])
	month, _ := strconv.Atoi(m[3])
	day, _ := strconv.Atoi(m[4])
	switch {
	case year >= 1350 && year < 1500 && month >= 1 && month <= 12 && day >= 1 && day <= 31:
		// Six months of 31 days are followed by those of 30, and one more day in leap
		// years. The year 1350 started on March 21, 1971.
		days := (month-1)*30 + min(month-1, 6) + day - 1
		for y := 1350; y < year; y++ {
			days += 365
			switch y % 33 {
			case 1, 5, 9, 13, 17, 22, 26, 30:
				days++
			}
		}
		t := time.Date(1971, time.March, 21+days, 0, 0, 0, 0, time.UTC)
		return t.Format("2006-01-02") + m[5]
	case year >= 2500 && year < 2600:
		return strconv.Itoa(year-543) + m[2] + m[3] + m[2] + m[4] + m[5]
	}
	return s
}
