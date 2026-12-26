job "kaltengposdigital.com" {
  enabled  = false
  schedule = "38 14 * * *"
  domains  = ["epaper.kaltengposdigital.com"]
  start_urls = [
    "https://epaper.kaltengposdigital.com/",
    "https://epaper.kaltengposdigital.com/feed/",
    "https://epaper.kaltengposdigital.com/comments/feed/",
    "https://epaper.kaltengposdigital.com/author/admin/feed/",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id            = "feeds"
    hosts         = ["epaper.kaltengposdigital.com"]
    allow         = ["^/feed/$", "^/comments/feed/$", "^/author/admin/feed/$"]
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
    country  = "ID"
    city     = "Central Kalimantan"
    wikidata = "Q3891"
  }
}
