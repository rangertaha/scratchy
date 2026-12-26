job "t24.com.tr" {
  enabled  = false
  schedule = "35 11 * * *"
  domains  = ["t24.com.tr"]
  start_urls = [
    "https://t24.com.tr/",
    "https://t24.com.tr/abonelik/profil",
    "https://t24.com.tr/abonelik",
    "https://t24.com.tr/cikis",
    "https://t24.com.tr/arama",
    "https://t24.com.tr/gundem",
    "https://t24.com.tr/politika",
    "https://t24.com.tr/ekonomi",
    "https://t24.com.tr/spor",
    "https://t24.com.tr/dunya",
    "https://t24.com.tr/medya",
  ]

  rule {
    id    = "start"
    allow = ["^/$", "^/abonelik/profil$"]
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
    country = "TR"
  }
}
