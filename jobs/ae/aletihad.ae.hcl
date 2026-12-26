job "aletihad.ae" {
  enabled  = false
  schedule = "47 5 * * *"
  domains  = ["www.aletihad.ae"]
  start_urls = [
    "https://www.aletihad.ae/",
    "https://www.aletihad.ae/weather",
    "https://www.aletihad.ae/prayer",
    "https://www.aletihad.ae/login",
    "https://www.aletihad.ae/search",
    "https://www.aletihad.ae/opinion",
    "https://www.aletihad.ae/video",
    "https://www.aletihad.ae/program",
    "https://www.aletihad.ae/infograph",
    "https://www.aletihad.ae/caricature",
    "https://www.aletihad.ae/podcasts",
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
    country = "AE"
  }
}
