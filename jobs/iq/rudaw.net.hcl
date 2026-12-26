job "rudaw.net" {
  enabled  = false
  schedule = "20 15 * * *"
  topics   = ["fundamental rights", "privacy", "society"]
  domains  = ["www.rudaw.net"]
  start_urls = [
    "https://www.rudaw.net/",
    "https://www.rudaw.net/sorani",
    "https://www.rudaw.net/kurmanci",
    "https://www.rudaw.net/english",
    "https://www.rudaw.net/turkish",
    "https://www.rudaw.net/arabic",
    "https://www.rudaw.net/sorani/terms",
    "https://www.rudaw.net/sorani/more",
    "https://www.rudaw.net/sorani/reels",
  ]

  rule {
    id = "start"
    allow = [
      "^/$",
      "^/arabic$",
      "^/english$",
      "^/kurmanci$",
      "^/sorani$",
      "^/sorani/more$",
      "^/sorani/reels$",
      "^/sorani/terms$",
      "^/turkish$",
    ]
  }

  rule {
    id            = "articles"
    allow         = ["^/[a-z0-9-]+/categories/[a-z0-9-]+/?$"]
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
    country = "IQ"
  }
}
