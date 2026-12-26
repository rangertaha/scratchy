job "uqn.gov.sa" {
  enabled  = false
  schedule = "44 9 * * *"
  topics   = ["history", "science and technology", "social sciences"]
  domains  = ["www.uqn.gov.sa"]
  start_urls = [
    "https://www.uqn.gov.sa/",
    "https://www.uqn.gov.sa/homepage",
    "https://www.uqn.gov.sa/decisions",
    "https://www.uqn.gov.sa/decisions/authorities",
    "https://www.uqn.gov.sa/decisions/agreements",
    "https://www.uqn.gov.sa/news",
    "https://www.uqn.gov.sa/news/reports",
    "https://www.uqn.gov.sa/infographic",
    "https://www.uqn.gov.sa/advertisements",
    "https://www.uqn.gov.sa/login",
    "https://www.uqn.gov.sa/digital",
  ]

  rule {
    id = "start"
    allow = [
      "^/$",
      "^/advertisements$",
      "^/decisions$",
      "^/digital$",
      "^/homepage$",
      "^/infographic$",
      "^/login$",
      "^/news$",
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
    country  = "SA"
    city     = "Mecca"
    wikidata = "Q5806"
  }
}
