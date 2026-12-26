job "lefinancier-dz.com" {
  enabled  = false
  schedule = "57 23 * * *"
  topics   = ["banking", "economy, business and finance", "financial service", "products and services"]
  domains  = ["www.lefinancier-dz.com"]
  start_urls = [
    "http://www.lefinancier-dz.com/",
    "https://www.lefinancier-dz.com/feed/",
    "https://www.lefinancier-dz.com/author/babin/feed/",
    "https://www.lefinancier-dz.com/category/bourse/feed/",
    "https://www.lefinancier-dz.com/category/banque/feed/",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id            = "feeds"
    hosts         = ["www.lefinancier-dz.com"]
    allow         = ["^/feed/$", "^/author/babin/feed/$", "^/category/bourse/feed/$", "^/category/banque/feed/$"]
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
    country = "DZ"
  }
}
