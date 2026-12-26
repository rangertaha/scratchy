package extract

import (
	"fmt"
	"testing"

	"github.com/rangertaha/scratchy/internal/model"
)

// TestComments has the markup of the systems that most sites have for comments.
func TestComments(t *testing.T) {
	s, err := model.ParseSpec("t", []byte(`job "news" {
  start_urls = ["https://a.test/"]
  rule {
    allow     = ["^/"]
    extractor = "comment"
  }
  rule {
    allow         = ["^/comments/feed/$"]
    content_types = ["xml"]
    extractor     = "comment"
  }
}`))
	if err != nil {
		t.Fatal(err)
	}
	r, err := Compile(&s)
	if err != nil {
		t.Fatal(err)
	}
	type row struct{ author, body, published, url, parent string }
	const head = `<html><head><link rel="canonical" href="https://a.test/story"></head><body><article><p>The story.</p></article>`
	for _, x := range []struct {
		name, kind, page string
		want             []row
	}{
		{"wordpress", "text/html", head + `<ol><li class="comment depth-1" id="comment-7"><div id="div-comment-7" class="comment-body">
			<div class="comment-author vcard"><cite class="fn">Ann</cite> <span class="says">says:</span></div>
			<div class="comment-meta commentmetadata"><a href="https://a.test/story#comment-7"><time datetime="2026-12-23T08:57:00+00:00">23/12/2026 at 8:57 am</time></a></div>
			<p>First.</p><p>More of it.</p></div>
			<ul class="children"><li class="comment depth-2" id="comment-8"><article id="div-comment-8" class="comment-body"><footer class="comment-meta"><div class="comment-author vcard"><b class="fn">Bo</b></div></footer><div class="comment-content"><p>A reply.</p></div></article></li></ul></li></ol>`,
			[]row{
				{"Ann", "First. More of it.", "2026-12-23T08:57:00Z", "https://a.test/story#comment-7", "<nil>"},
				{"Bo", "A reply.", "<nil>", "https://a.test/story#comment-8", "https://a.test/story#comment-7"},
			}},
		{"wpdiscuz", "text/html", head + `<div id="wpd-comm-9_0" class="wpd-comment"><div class="wpd-comment-wrap"><div id="comment-9" class="wpd-comment-right"><div class="wpd-comment-header"><div class="wpd-comment-author"> Olaf </div><div class="wpd-comment-date" title="2026-12-20 10:30"> 6 days ago </div></div><div class="wpd-comment-text"><p>Why not?</p></div></div></div></div>`,
			[]row{{"Olaf", "Why not?", "2026-12-20T10:30:00Z", "https://a.test/story#comment-9", "<nil>"}}},
		{"cite", "text/html", head + `<ol><li class="comment " id="comment-5"><article><footer><cite>Di</cite> <a class="comment-link" href="#comment-5"><time pubdate="1797355683"> 2026/12/15 At 12:28 pm</time></a></footer><div class="comment-content"><p>Not at all.</p></div></article></li></ol>`,
			[]row{{"Di", "Not at all.", "2026-12-15T12:28:00Z", "https://a.test/story#comment-5", "<nil>"}}},
		{"author link", "text/html", head + `<ol><li><div id="comment-2" class="comment-body"><div class="comment-meta"><span class="comment-author-link">Ed</span> <span class="comment-date">on November 24, 2026 at 5:27 pm</span></div><div class="comment-content"><p>Go on!</p></div></div></li></ol>`,
			[]row{{"Ed", "Go on!", "2026-11-24T17:27:00Z", "https://a.test/story#comment-2", "<nil>"}}},
		{"substack", "text/html", head + `<div class="comment"><div id="comment-3" class="comment-anchor"></div><div class="comment-content" role="article"><div><div class="comment-author-name"><a href="https://substack.com/profile/1-flo">Flo</a></div><a href="https://a.test/p/story/comment/3" title="Oct 29, 2026, 2:40 PM"><span>Oct 29</span></a></div><div class="comment-body expanded"><p><span>A clear one.</span></p></div></div></div>`,
			[]row{{"Flo", "A clear one.", "2026-10-29T14:40:00Z", "https://a.test/p/story/comment/3", "<nil>"}}},
		{"spip", "text/html", head + `<ul><li class="comment-li comment-item odd"><div class="comment hreview"><p class="comment-meta"><a rel="self bookmark" href="#forum62">#</a> <strong>Turping</strong> (#1235)</p><div class="comment-content description"><div class="comment-texte"><p>On attend.</p></div></div></div></li></ul>`,
			[]row{{"Turping", "On attend.", "<nil>", "https://a.test/story#forum62", "<nil>"}}},
		{"json-ld", "text/html", head + `<script type="application/ld+json">{"@type":"NewsArticle","headline":"S","comment":[{"@type":"Comment","text":"Yes.","dateCreated":"2026-12-01T00:00:00Z","author":{"@type":"Person","name":"Cy"},"url":"https://a.test/story#c1"},{"@type":"Comment","text":"No."}]}</script>`,
			[]row{{"Cy", "Yes.", "2026-12-01T00:00:00Z", "https://a.test/story#c1", "<nil>"}, {"<nil>", "No.", "<nil>", "<nil>", "<nil>"}}},
		{"feed", "application/rss+xml", `<?xml version="1.0"?><rss version="2.0" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:content="http://purl.org/rss/1.0/modules/content/"><channel><title>Comments for A</title><link>https://a.test/</link><item><title>Comment on Story by Ann</title><link>https://a.test/story#comment-7</link><dc:creator><![CDATA[Ann]]></dc:creator><pubDate>Wed, 23 Dec 2026 08:57:00 +0000</pubDate><guid isPermaLink="false">https://a.test/?p=1#comment-7</guid><description>First.</description><content:encoded><![CDATA[<p>First &amp; best.</p>]]></content:encoded></item></channel></rss>`,
			[]row{{"Ann", "First & best.", "2026-12-23T08:57:00Z", "https://a.test/story#comment-7", "<nil>"}}},
		{"none", "text/html", head + `<div class="comments"><h3>No comments yet</h3></div>`, nil},
		{"a feed of stories", "application/rss+xml", `<rss><channel><item><title>S</title><link>https://a.test/story</link><guid>1</guid><description>D</description></item></channel></rss>`, nil},
	} {
		parse := r.HTML
		if Readable(x.kind) == "xml" {
			parse = r.XML
		}
		f, err := parse("https://a.test/story", x.kind, []byte(x.page))
		if err != nil {
			t.Fatal(x.name, err)
		}
		var got []row
		for _, c := range f.Records {
			v := func(k string) string {
				if d, ok := c.Values[k].(interface{ Format(string) string }); ok {
					return d.Format("2006-01-02T15:04:05Z07:00")
				}
				return fmt.Sprint(c.Values[k])
			}
			if v("body") == "<nil>" {
				continue // the pipeline drops it
			}
			got = append(got, row{v("author"), v("body"), v("published"), v("url"), v("parent")})
		}
		if fmt.Sprint(got) != fmt.Sprint(x.want) {
			t.Errorf("%s:\n got %q\nwant %q", x.name, got, x.want)
		}
	}
}
