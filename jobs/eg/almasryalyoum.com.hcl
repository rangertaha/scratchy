job "almasryalyoum.com" {
  enabled  = false
  schedule = "48 15 * * *"
  topics   = ["politics and government"]
  domains  = ["www.almasryalyoum.com"]
  start_urls = [
    "https://www.almasryalyoum.com/",
    "https://www.almasryalyoum.com/games/",
    "https://www.almasryalyoum.com/editor/list",
    "https://www.almasryalyoum.com/news/silenceforbidden",
    "https://www.almasryalyoum.com/governorates",
    "https://www.almasryalyoum.com/services/gold",
    "https://www.almasryalyoum.com/services/currency",
    "https://www.almasryalyoum.com/premium",
    "https://www.almasryalyoum.com/caricatures",
    "https://www.almasryalyoum.com/today",
    "https://www.almasryalyoum.com/infographics",
  ]

  rule {
    id = "start"
    allow = [
      "^/$",
      "^/caricatures$",
      "^/editor/list$",
      "^/games/$",
      "^/governorates$",
      "^/infographics$",
      "^/news/silenceforbidden$",
      "^/premium$",
      "^/services/currency$",
      "^/services/gold$",
      "^/today$",
    ]
  }

  rule {
    id            = "articles"
    allow         = ["^/[a-z0-9-]+/[a-z0-9-]+/\\d+/?$"]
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
    country = "EG"
  }
}
