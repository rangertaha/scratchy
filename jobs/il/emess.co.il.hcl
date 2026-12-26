job "emess.co.il" {
  enabled  = false
  schedule = "6 7 * * *"
  domains  = ["www.emess.co.il"]
  start_urls = [
    "https://www.emess.co.il/",
    "https://www.emess.co.il/advertising",
    "https://www.emess.co.il/allnews",
    "https://www.emess.co.il/emessim",
    "https://www.emess.co.il/video/",
    "https://www.emess.co.il/audio/",
    "https://www.emess.co.il/tags",
    "https://www.emess.co.il/live/",
  ]

  rule {
    id = "start"
    allow = [
      "^/$",
      "^/advertising$",
      "^/allnews$",
      "^/audio/$",
      "^/emessim$",
      "^/live/$",
      "^/tags$",
      "^/video/$",
    ]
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
    country = "IL"
  }
}
