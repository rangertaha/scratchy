job "gulfnews.com" {
  enabled  = false
  schedule = "10 21 * * *"
  topics   = ["arts, culture, entertainment and media"]
  domains  = ["gulfnews.com"]
  start_urls = [
    "http://gulfnews.com/",
    "https://gulfnews.com/weather",
    "https://gulfnews.com/newsletter",
    "https://gulfnews.com/uae/dubai",
    "https://gulfnews.com/business",
    "https://gulfnews.com/uae",
    "https://gulfnews.com/entertainment",
    "https://gulfnews.com/world",
    "https://gulfnews.com/sport",
    "https://gulfnews.com/lifestyle",
    "https://gulfnews.com/opinion",
  ]

  rule {
    id    = "start"
    allow = ["^/$", "^/uae/dubai$"]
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
