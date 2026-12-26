job "main-echo.de" {
  domains    = ["main-echo.de"]
  start_urls = [
    "https://main-echo.de/",
    "https://www.main-echo.de/storage/rss/rss/blaulicht.xml",
    "https://www.main-echo.de/storage/rss/rss/stadt_kreis_aschaffenburg.xml",
    "https://www.main-echo.de/storage/rss/rss/kreis_miltenberg.xml",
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
    allow         = ["^/storage/rss/rss/blaulicht\\.xml$", "^/storage/rss/rss/stadt_kreis_aschaffenburg\\.xml$", "^/storage/rss/rss/kreis_miltenberg\\.xml$"]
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
    country = "DE"
  }
}
