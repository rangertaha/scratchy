job "blesk.cz" {
  enabled  = false
  schedule = "0 1 * * *"
  domains  = ["www.blesk.cz"]
  start_urls = [
    "http://www.blesk.cz/",
    "https://www.blesk.cz/celebrity",
    "https://www.blesk.cz/zpravy",
    "https://www.blesk.cz/prihlaseni",
    "https://www.blesk.cz/stardance",
    "https://www.blesk.cz/zazrak",
    "https://www.blesk.cz/zpravy/krimi",
    "https://www.blesk.cz/ordinace",
    "https://www.blesk.cz/tlapky",
    "https://www.blesk.cz/hraci",
    "https://www.blesk.cz/testy",
  ]

  rule {
    id    = "start"
    allow = ["^/$", "^/zpravy/krimi$"]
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
    country  = "CZ"
    city     = "Prague"
    wikidata = "Q1085"
  }
}
