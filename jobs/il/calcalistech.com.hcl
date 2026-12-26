job "calcalistech.com" {
  enabled  = false
  schedule = "1 0 * * *"
  domains  = ["www.calcalistech.com"]
  start_urls = [
    "https://www.calcalistech.com/",
    "https://www.calcalistech.com/tags/CTalk",
    "https://www.calcalistech.com/tags/BiblioTech",
    "https://www.calcalistech.com/tags/AI",
    "https://www.calcalistech.com/ctechnews",
  ]

  rule {
    id    = "start"
    allow = ["^/$", "^/ctechnews$", "^/tags/AI$", "^/tags/BiblioTech$", "^/tags/CTalk$"]
  }

  rule {
    id            = "articles"
    allow         = ["^/[a-z0-9-]+/[a-z0-9-]+/[a-z0-9-]+/?$"]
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
    country = "IL"
  }
}
