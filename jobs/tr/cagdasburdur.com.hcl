job "cagdasburdur.com" {
  enabled  = false
  schedule = "28 11 * * *"
  domains  = ["www.cagdasburdur.com"]
  start_urls = [
    "https://www.cagdasburdur.com/",
    "https://www.cagdasburdur.com/kunye",
    "https://www.cagdasburdur.com/haber/guncel",
    "https://www.cagdasburdur.com/haber/politika",
    "https://www.cagdasburdur.com/haber/ilanlar",
    "https://www.cagdasburdur.com/haber/ekonomi",
    "https://www.cagdasburdur.com/haber/egitim",
    "https://www.cagdasburdur.com/haber/teknoloji",
    "https://www.cagdasburdur.com/haber/spor",
    "https://www.cagdasburdur.com/haber/global",
    "https://www.cagdasburdur.com/haber/tasavvuf",
  ]

  rule {
    id    = "start"
    allow = ["^/$", "^/kunye$"]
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
    country  = "TR"
    city     = "Burdur Province"
    wikidata = "Q80088"
  }
}
