job "amap.ml" {
  enabled  = false
  schedule = "10 5 * * *"
  topics   = ["education", "politics and government"]
  domains  = ["amap.ml"]
  start_urls = [
    "https://amap.ml/",
    "https://amap.ml/feed/",
    "https://amap.ml/comments/feed/",
    "https://amap.ml/category/actualite/feed/",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id            = "feeds"
    hosts         = ["amap.ml"]
    allow         = ["^/feed/$", "^/comments/feed/$", "^/category/actualite/feed/$"]
    content_types = ["xml"]
  }

  rule {
    id            = "articles"
    allow         = ["^/\\d+/\\d+/\\d+/[a-z0-9-]+/?$"]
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
    country = "MR"
  }
}
