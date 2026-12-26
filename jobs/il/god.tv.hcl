job "god.tv" {
  enabled  = false
  schedule = "46 11 * * *"
  topics   = ["religion"]
  domains  = ["www.god.tv"]
  start_urls = [
    "https://www.god.tv/",
    "https://www.god.tv/about/",
    "https://www.god.tv/testimony/",
    "https://www.god.tv/prayer/",
    "https://www.god.tv/ministries/",
    "https://www.god.tv/schedules/",
    "https://www.god.tv/donate/",
    "https://www.god.tv/campaign/blessisrael/",
    "https://www.god.tv/campaign/hope/",
    "https://www.god.tv/blog/",
    "https://www.god.tv/donate",
  ]

  rule {
    id = "start"
    allow = [
      "^/$",
      "^/about/$",
      "^/blog/$",
      "^/donate$",
      "^/donate/$",
      "^/ministries/$",
      "^/prayer/$",
      "^/schedules/$",
      "^/testimony/$",
    ]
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
    country  = "IL"
    city     = "Jerusalem"
    wikidata = "Q1218"
  }
}
