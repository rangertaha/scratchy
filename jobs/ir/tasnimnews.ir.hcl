job "tasnimnews.ir" {
  enabled  = false
  schedule = "1 17 * * *"
  domains  = ["www.tasnimnews.ir"]
  start_urls = [
    "https://www.tasnimnews.ir/",
    "https://www.tasnimnews.ir/fa/archive",
    "https://www.tasnimnews.ir/fa/photos",
    "https://www.tasnimnews.ir/fa/videos",
    "https://www.tasnimnews.ir/fa/graphics",
    "https://www.tasnimnews.ir/en",
    "https://www.tasnimnews.ir/ar",
    "https://www.tasnimnews.ir/tr",
    "https://www.tasnimnews.ir/he",
    "https://www.tasnimnews.ir/ru",
    "https://www.tasnimnews.ir/fa/rss",
  ]

  rule {
    id = "start"
    allow = [
      "^/$",
      "^/ar$",
      "^/en$",
      "^/fa/archive$",
      "^/fa/graphics$",
      "^/fa/photos$",
      "^/fa/rss$",
      "^/fa/videos$",
      "^/he$",
      "^/ru$",
      "^/tr$",
    ]
  }

  rule {
    id            = "articles"
    allow         = ["^/[a-z0-9-]+/news/\\d+/\\d+/\\d+/\\d+/[a-z0-9-]+/?$"]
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
    country = "IR"
  }
}
