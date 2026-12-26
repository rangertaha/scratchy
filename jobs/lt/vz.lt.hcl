job "vz.lt" {
  enabled  = false
  schedule = "8 6 * * *"
  domains  = ["www.vz.lt"]
  start_urls = [
    "https://www.vz.lt/",
    "https://www.vz.lt/rinkos",
    "https://www.vz.lt/podkastai",
    "https://www.vz.lt/prenumerata/premium",
    "https://www.vz.lt/paskyra/prisijungti",
    "https://www.vz.lt/paieska",
    "https://www.vz.lt/investavimas",
    "https://www.vz.lt/infografika",
    "https://www.vz.lt/izvalgos",
    "https://www.vz.lt/rinkos/fondai",
    "https://www.vz.lt/laisvalaikis/automobiliai",
  ]

  rule {
    id = "start"
    allow = [
      "^/$",
      "^/laisvalaikis/automobiliai$",
      "^/paskyra/prisijungti$",
      "^/prenumerata/premium$",
      "^/rinkos/fondai$",
    ]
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
    country  = "LT"
    city     = "Vilnius"
    wikidata = "Q216"
  }
}
