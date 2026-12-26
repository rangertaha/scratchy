job "falebanon.com" {
  enabled  = false
  schedule = "14 2 * * *"
  topics   = ["competitive sport", "football", "sport"]
  domains  = ["www.falebanon.com"]
  start_urls = [
    "https://www.falebanon.com/",
    "https://www.falebanon.com/feed/",
    "https://www.falebanon.com/comments/feed/",
    "https://www.falebanon.com/category/gallery/feed/",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id            = "feeds"
    hosts         = ["www.falebanon.com"]
    allow         = ["^/feed/$", "^/comments/feed/$", "^/category/gallery/feed/$"]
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
    country = "LB"
  }
}
