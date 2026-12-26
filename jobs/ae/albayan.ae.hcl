job "albayan.ae" {
  schedule = "39 18 * * *"
  domains  = ["www.albayan.ae"]
  start_urls = [
    "https://www.albayan.ae/",
    "https://www.albayan.ae/economy/business/",
    "https://www.albayan.ae/news/uae/",
    "https://www.albayan.ae/news/world/",
    "https://www.albayan.ae/economy",
    "https://www.albayan.ae/economy/",
    "https://www.albayan.ae/news/uae",
    "https://www.albayan.ae/technology",
    "https://www.albayan.ae/technology/",
    "https://www.albayan.ae/news/world",
    "https://www.albayan.ae/opinions",
  ]

  rule {
    id = "start"
    allow = [
      "^/$",
      "^/economy$",
      "^/economy/$",
      "^/economy/business/$",
      "^/news/uae$",
      "^/news/uae/$",
      "^/news/world$",
      "^/news/world/$",
      "^/opinions$",
      "^/technology$",
      "^/technology/$",
    ]
  }

  rule {
    id            = "articles"
    allow         = ["^/[a-z0-9-]+/[a-z0-9-]+/[a-z0-9-]+/\\d+/?$"]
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
