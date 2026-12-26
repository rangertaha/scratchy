job "antilliaansdagblad.com" {
  enabled  = false
  schedule = "3 3 * * *"
  domains  = ["www.antilliaansdagblad.com"]
  start_urls = [
    "http://www.antilliaansdagblad.com/",
    "https://www.antilliaansdagblad.com/inloggen",
    "https://www.antilliaansdagblad.com/registreren",
    "https://www.antilliaansdagblad.com/articlesearch",
    "https://www.antilliaansdagblad.com/toppers",
    "https://www.antilliaansdagblad.com/vacancysearch",
    "https://www.antilliaansdagblad.com/makelaars",
    "https://www.antilliaansdagblad.com/houses",
    "https://www.antilliaansdagblad.com/tvgids",
    "https://www.antilliaansdagblad.com/games",
    "https://www.antilliaansdagblad.com/salepoints",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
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
    country  = "CW"
    city     = "Willemstad"
    wikidata = "Q132679"
  }
}
