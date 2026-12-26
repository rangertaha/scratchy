job "cnnbusinessarabic.com" {
  enabled  = false
  schedule = "4 21 * * *"
  domains  = ["cnnbusinessarabic.com"]
  start_urls = [
    "https://cnnbusinessarabic.com/",
    "https://cnnbusinessarabic.com/companies/",
    "https://cnnbusinessarabic.com/banks/",
    "https://cnnbusinessarabic.com/commodities/",
    "https://cnnbusinessarabic.com/crypto/",
    "https://cnnbusinessarabic.com/currencies/",
    "https://cnnbusinessarabic.com/ev/",
    "https://cnnbusinessarabic.com/sustainability/",
    "https://cnnbusinessarabic.com/technology/",
    "https://cnnbusinessarabic.com/fintech/",
    "https://cnnbusinessarabic.com/ai/",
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
    country  = "AE"
    city     = "Dubai Media City"
    wikidata = "Q740893"
  }
}
