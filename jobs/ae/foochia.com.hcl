job "foochia.com" {
  enabled  = false
  schedule = "50 8 * * *"
  domains  = ["www.foochia.com"]
  start_urls = [
    "https://www.foochia.com/",
    "https://www.foochia.com/voting",
    "https://www.foochia.com/celebrities",
    "https://www.foochia.com/parties",
    "https://www.foochia.com/fashion",
    "https://www.foochia.com/beauty",
    "https://www.foochia.com/maternity",
    "https://www.foochia.com/relationships",
    "https://www.foochia.com/decor",
    "https://www.foochia.com/culture",
    "https://www.foochia.com/recipes",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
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
    country = "AE"
  }
}
