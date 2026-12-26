job "maariv.co.il" {
  enabled  = false
  schedule = "3 3 * * *"
  domains  = ["www.maariv.co.il"]
  start_urls = [
    "https://www.maariv.co.il/",
    "https://www.maariv.co.il/news",
    "https://www.maariv.co.il/journalists",
    "https://www.maariv.co.il/economy",
    "https://www.maariv.co.il/culture",
    "https://www.maariv.co.il/news/health",
    "https://www.maariv.co.il/news/law",
    "https://www.maariv.co.il/lifestyle/travel",
    "https://www.maariv.co.il/landedpages/redmail",
    "https://www.maariv.co.il/news/politics",
    "https://www.maariv.co.il/news/military",
  ]

  rule {
    id    = "start"
    allow = ["^/$", "^/culture$", "^/economy$", "^/journalists$", "^/news$"]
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
