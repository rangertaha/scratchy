job "taxydromos.gr" {
  enabled  = false
  schedule = "39 8 * * *"
  domains  = ["www.taxydromos.gr"]
  start_urls = [
    "https://www.taxydromos.gr/",
    "https://www.taxydromos.gr/magnesia/",
    "https://www.taxydromos.gr/magnesia/volos/",
    "https://www.taxydromos.gr/magnesia/almyros/",
    "https://www.taxydromos.gr/magnesia/velestino/",
    "https://www.taxydromos.gr/magnesia/sporades/",
    "https://www.taxydromos.gr/magnesia/pilio/",
    "https://www.taxydromos.gr/thessalia/",
    "https://www.taxydromos.gr/thessalia/larisa/",
    "https://www.taxydromos.gr/thessalia/karditsa/",
    "https://www.taxydromos.gr/thessalia/trikala/",
  ]

  rule {
    id = "start"
    allow = [
      "^/$",
      "^/magnesia/almyros/$",
      "^/magnesia/pilio/$",
      "^/magnesia/sporades/$",
      "^/magnesia/velestino/$",
      "^/magnesia/volos/$",
      "^/thessalia/karditsa/$",
      "^/thessalia/larisa/$",
      "^/thessalia/trikala/$",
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
    country  = "GR"
    city     = "Volos"
    wikidata = "Q200036"
  }
}
