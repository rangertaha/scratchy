job "liewo.li" {
  enabled  = false
  schedule = "3 15 * * *"
  domains  = ["www.liewo.li"]
  start_urls = [
    "https://www.liewo.li/",
    "https://www.liewo.li/archiv/",
    "https://www.liewo.li/login/",
    "https://www.liewo.li/kleinanzeigen/",
    "https://www.liewo.li/kultur/",
    "https://www.liewo.li/gesellschaft/",
    "https://www.liewo.li/epaper/",
  ]

  rule {
    id = "start"
    allow = [
      "^/$",
      "^/archiv/$",
      "^/epaper/$",
      "^/gesellschaft/$",
      "^/kleinanzeigen/$",
      "^/kultur/$",
      "^/login/$",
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
    country  = "LI"
    city     = "Vaduz"
    wikidata = "Q1844"
  }
}
