job "dcourier.com" {
  title       = "Chino Valley Review"
  description = "Chino Valley Review, from Wikidata Q5101221"
  domains     = ["dcourier.com"]
  start_urls  = [
    "https://www.dcourier.com/news/chino-valley-review/",
    "https://www.dcourier.com/search/?f=rss&t=article&c=news/chino-valley-review&l=50&s=start_time&sd=desc",
  ]

  rule {
    id = "articles"
    deny = [
      "^/(author|authors|people|staff|profile|profiles|journalist|journalists|reporter|reporters|columnist|columnists|team|autor|autora|autores|auteur|auteurs|autore|autori|autoren|yazar|yazarlar|penulis|skribent|forfatter)/[^/?#]+/?$",
    ]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id = "profile"
    allow = [
      "^/(author|authors|people|staff|profile|profiles|journalist|journalists|reporter|reporters|columnist|columnists|team|autor|autora|autores|auteur|auteurs|autore|autori|autoren|yazar|yazarlar|penulis|skribent|forfatter)/[^/?#]+/?$",
    ]
    content_types = ["html"]
    follow        = false
    extractor     = "person"
  }

  rule {
    id            = "feeds"
    allow         = ["^/search/\\?f=rss&t=article&c=news/chino-valley-review&l=50&s=start_time&sd=desc$"]
    content_types = ["xml"]
  }

  # Any page is read, so only what states that it is an article is kept.
  extractor "article" {
    extends = "article"

    prop "type" {
      required = true
    }
  }

  settings {
    page_limit  = 40
    depth_limit = 2
    delay       = "2s"
    per_host    = 1
  }

  place {
    country  = "US"
    city     = "Chino Valley"
    wikidata = "Q985261"
  }
}
