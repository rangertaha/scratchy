job "alwatwan.net" {
  enabled  = false
  schedule = "52 11 * * *"
  topics   = ["politics and government"]
  domains  = ["alwatwan.net"]
  start_urls = [
    "https://alwatwan.net/",
    "https://alwatwan.net/politique/",
    "https://alwatwan.net/economie/",
    "https://alwatwan.net/societe/",
    "https://alwatwan.net/sante/",
    "https://alwatwan.net/sports/",
    "https://alwatwan.net/culture/",
    "https://alwatwan.net/connexion/",
  ]

  rule {
    id    = "articles"
    allow = ["^/"]
    deny = [
      "^/(author|authors|people|staff|profile|profiles|journalist|journalists|reporter|reporters|columnist|columnists|team|autor|autora|autores|auteur|auteurs|autore|autori|autoren|yazar|yazarlar|penulis|skribent|forfatter)/[^/?#]+/?$",
    ]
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
    country  = "KM"
    city     = "Moroni"
    wikidata = "Q3901"
  }
}
