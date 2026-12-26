job "peyamner.net" {
  enabled  = false
  schedule = "15 1 * * *"
  topics   = ["arts and entertainment", "arts, culture, entertainment and media", "dance"]
  domains  = ["peyamner.net"]
  start_urls = [
    "https://peyamner.net/",
    "https://peyamner.net/en",
    "https://peyamner.net/ar",
    "https://peyamner.net/ku",
    "https://peyamner.net/pyamnernews",
    "https://peyamner.net/so",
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
    country = "IQ"
  }
}
