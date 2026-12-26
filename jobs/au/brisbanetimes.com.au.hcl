job "brisbanetimes.com.au" {
  title      = "Brisbane Times"
  lang       = "en"
  domains    = ["brisbanetimes.com.au"]
  start_urls = [
    "https://brisbanetimes.com.au/",
    "https://www.brisbanetimes.com.au/rss/feed.xml",
    "https://www.brisbanetimes.com.au/rss/politics/federal.xml",
    "https://www.brisbanetimes.com.au/rss/national/queensland.xml",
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
    allow         = ["^/rss/feed\\.xml$", "^/rss/politics/federal\\.xml$", "^/rss/national/queensland\\.xml$"]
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
    country = "AU"
  }
}
