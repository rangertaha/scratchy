job "burdurplus.com" {
  enabled  = false
  schedule = "3 14 * * *"
  domains  = ["burdurplus.com"]
  start_urls = [
    "https://burdurplus.com/",
    "https://burdurplus.com/rss.xml",
    "https://burdurplus.com/rss-etkinlikler.xml",
    "https://burdurplus.com/rss-ilanlar.xml",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id            = "feeds"
    hosts         = ["burdurplus.com"]
    allow         = ["^/rss\\.xml$", "^/rss\\-etkinlikler\\.xml$", "^/rss\\-ilanlar\\.xml$"]
    content_types = ["xml"]
  }

  rule {
    id            = "articles"
    allow         = ["^/[a-z0-9-]+/?$"]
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
    country = "TR"
  }
}
