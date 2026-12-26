job "lifo.gr" {
  enabled  = false
  schedule = "16 1 * * *"
  topics = [
    "arts and entertainment",
    "arts, culture, entertainment and media",
    "design (visual arts)",
    "mass media",
    "television",
    "visual arts",
  ]
  domains = ["www.lifo.gr"]
  start_urls = [
    "https://www.lifo.gr/",
    "https://www.lifo.gr/guide",
    "https://www.lifo.gr/recipes",
    "https://www.lifo.gr/newsletter/subscribe",
    "https://www.lifo.gr/thegoodlifo",
    "https://www.lifo.gr/lifoland",
    "https://www.lifo.gr/now",
    "https://www.lifo.gr/now/greece",
    "https://www.lifo.gr/now/world",
    "https://www.lifo.gr/now/politics",
    "https://www.lifo.gr/now/economy",
  ]

  rule {
    id    = "start"
    allow = ["^/$", "^/guide$", "^/lifoland$", "^/now$", "^/recipes$", "^/thegoodlifo$"]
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
    country  = "GR"
    city     = "Athens"
    wikidata = "Q1524"
  }
}
