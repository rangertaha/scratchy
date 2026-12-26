job "dnevnik.si" {
  schedule = "41 23 * * *"
  domains  = ["www.dnevnik.si"]
  start_urls = [
    "http://www.dnevnik.si/",
    "https://www.dnevnik.si/najnovejse",
    "https://www.dnevnik.si/novice",
    "https://www.dnevnik.si/sport",
    "https://www.dnevnik.si/nedeljski",
    "https://www.dnevnik.si/mnenja",
    "https://www.dnevnik.si/objektiv",
    "https://www.dnevnik.si/kultura",
  ]

  rule {
    id = "start"
    allow = [
      "^/$",
      "^/kultura$",
      "^/mnenja$",
      "^/najnovejse$",
      "^/nedeljski$",
      "^/novice$",
      "^/objektiv$",
      "^/sport$",
    ]
  }

  rule {
    id            = "articles"
    allow         = ["^/[a-z0-9-]+/[a-z0-9-]+/[a-z0-9-]+/?$"]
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
    country  = "SI"
    city     = "Ljubljana"
    wikidata = "Q437"
  }
}
