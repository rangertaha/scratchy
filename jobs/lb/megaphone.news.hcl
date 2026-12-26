job "megaphone.news" {
  enabled  = false
  schedule = "55 18 * * *"
  topics   = ["politics and government"]
  domains  = ["megaphone.news"]
  start_urls = [
    "https://megaphone.news/",
    "https://megaphone.news/search",
    "https://megaphone.news/about",
    "https://megaphone.news/newsletter",
    "https://megaphone.news/more",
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
    country = "LB"
  }
}
