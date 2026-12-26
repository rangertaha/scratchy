job "pulzo.com" {
  enabled  = false
  schedule = "53 7 * * *"
  domains  = ["www.pulzo.com"]
  start_urls = [
    "https://www.pulzo.com/",
    "https://www.pulzo.com/nacion",
    "https://www.pulzo.com/nacion/bogota",
    "https://www.pulzo.com/nacion/medellin",
    "https://www.pulzo.com/economia",
    "https://www.pulzo.com/economia/vivienda",
    "https://www.pulzo.com/deportes",
    "https://www.pulzo.com/deportes/futbol",
    "https://www.pulzo.com/entretenimiento",
    "https://www.pulzo.com/mundo",
    "https://www.pulzo.com/empleo",
  ]

  rule {
    id    = "start"
    allow = ["^/$", "^/deportes/futbol$", "^/economia/vivienda$", "^/nacion/bogota$", "^/nacion/medellin$"]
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
    country  = "CO"
    city     = "Bogotá"
    wikidata = "Q2841"
  }
}
