job "allisraelnews.com" {
  enabled  = false
  schedule = "36 17 * * *"
  domains  = ["allisraelnews.com"]
  start_urls = [
    "https://allisraelnews.com/",
    "https://allisraelnews.com/fr",
    "https://allisraelnews.com/es",
    "https://allisraelnews.com/de",
    "https://allisraelnews.com/pt",
    "https://allisraelnews.com/ru",
    "https://allisraelnews.com/kr",
    "https://allisraelnews.com/cn",
    "https://allisraelnews.com/hu",
    "https://allisraelnews.com/search",
    "https://allisraelnews.com/tags/editorial",
  ]

  rule {
    id    = "start"
    allow = ["^/$", "^/tags/editorial$"]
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
    country = "IL"
  }
}
