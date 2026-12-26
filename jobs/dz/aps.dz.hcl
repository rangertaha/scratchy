job "aps.dz" {
  enabled  = false
  schedule = "38 20 * * *"
  domains  = ["www.aps.dz"]
  start_urls = [
    "http://www.aps.dz/",
    "https://www.aps.dz/archive",
    "https://www.aps.dz/dossier",
    "https://www.aps.dz/video",
    "https://www.aps.dz/infographie",
    "https://www.aps.dz/en",
    "https://www.aps.dz/fr",
    "https://www.aps.dz/es",
    "https://www.aps.dz/ru",
    "https://www.aps.dz/cn",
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
    country = "DZ"
  }
}
