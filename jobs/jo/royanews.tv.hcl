job "royanews.tv" {
  enabled  = false
  schedule = "27 7 * * *"
  domains  = ["en.royanews.tv"]
  start_urls = [
    "https://en.royanews.tv/",
    "https://en.royanews.tv/search",
    "https://en.royanews.tv/videos",
    "https://en.royanews.tv/breaking",
    "https://en.royanews.tv/trending",
  ]

  rule {
    id    = "start"
    allow = ["^/$", "^/breaking$", "^/search$", "^/trending$", "^/videos$"]
  }

  rule {
    id            = "articles"
    allow         = ["^/[a-z0-9-]+/[a-z0-9-]+/?$"]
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
    country = "JO"
  }
}
