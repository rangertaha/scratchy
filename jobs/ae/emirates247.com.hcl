job "emirates247.com" {
  enabled  = false
  schedule = "33 12 * * *"
  domains  = ["www.emirates247.com"]
  start_urls = [
    "http://www.emirates247.com/",
    "https://www.emirates247.com/rss/mobile/v2/flash-news.rss",
    "https://www.emirates247.com/rss/mobile/v2/uae.rss",
    "https://www.emirates247.com/rss/mobile/v2/business.rss",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id    = "feeds"
    hosts = ["www.emirates247.com"]
    allow = [
      "^/rss/mobile/v2/flash\\-news\\.rss$",
      "^/rss/mobile/v2/uae\\.rss$",
      "^/rss/mobile/v2/business\\.rss$",
    ]
    content_types = ["xml"]
  }

  rule {
    id            = "articles"
    allow         = ["^/[a-z0-9-]+/[a-z0-9-]+/\\d+/?$"]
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

  settings {
    page_limit  = 40
    depth_limit = 2
    delay       = "2s"
    per_host    = 1
  }

  place {
    country = "AE"
  }
}
