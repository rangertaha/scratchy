job "eremnews.com" {
  enabled  = false
  schedule = "42 13 * * *"
  domains  = ["www.eremnews.com"]
  start_urls = [
    "https://www.eremnews.com/",
    "https://www.eremnews.com/news",
    "https://www.eremnews.com/specialfiles",
    "https://www.eremnews.com/entertainment",
    "https://www.eremnews.com/health",
    "https://www.eremnews.com/economy",
    "https://www.eremnews.com/environment",
    "https://www.eremnews.com/sports",
    "https://www.eremnews.com/videos",
    "https://www.eremnews.com/trends",
    "https://www.eremnews.com/search",
  ]

  rule {
    id = "start"
    allow = [
      "^/$",
      "^/economy$",
      "^/entertainment$",
      "^/environment$",
      "^/health$",
      "^/news$",
      "^/search$",
      "^/specialfiles$",
      "^/sports$",
      "^/trends$",
      "^/videos$",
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
    country  = "AE"
    city     = "Abu Dhabi"
    wikidata = "Q1519"
  }
}
