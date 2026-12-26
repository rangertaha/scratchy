job "972mag.com" {
  enabled  = false
  schedule = "1 12 * * *"
  topics   = ["society"]
  domains  = ["www.972mag.com"]
  start_urls = [
    "https://www.972mag.com/",
    "https://www.972mag.com/topic/gaza/",
    "https://www.972mag.com/topic/podcast/",
    "https://www.972mag.com/newsletter/",
    "https://www.972mag.com/members/",
    "https://www.972mag.com/about/",
    "https://www.972mag.com/writers/",
    "https://www.972mag.com/writer/rami/",
    "https://www.972mag.com/writer/orenziv/",
  ]

  rule {
    id    = "start"
    allow = ["^/$", "^/about/$", "^/members/$", "^/newsletter/$", "^/writers/$"]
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
    country = "IL"
  }
}
