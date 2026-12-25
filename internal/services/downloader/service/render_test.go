package service

import (
	"strings"
	"testing"
)

func TestNeedsBrowser(t *testing.T) {
	words := strings.Repeat("some words ", 50)
	for page, want := range map[string]bool{
		`<div id=root></div><script src=/app.js></script>`:                                                true,
		`<title>` + words + `</title><style>` + words + `</style><body><script>` + words + `</script>`:    true,
		`<body>` + words + `<noscript>Please enable JavaScript</noscript><script src=x></script>`:         true,
		`<body>` + words + words + `<noscript>Please enable JavaScript</noscript><script src=x></script>`: false,
		`<body>` + words + `<script src=x></script>`:                                                      false,
		`<body>short, but all there is`:                                                                   false,
		`<body>short<script type="application/ld+json">{}</script>`:                                       false,
		``: false,
	} {
		if got := needsBrowser([]byte(page)); got != want {
			t.Errorf("%v for %.90s", got, page)
		}
	}
}
