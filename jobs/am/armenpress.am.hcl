job "armenpress.am" {
  schedule = "22 1 * * *"
  domains  = ["armenpress.am"]
  start_urls = [
    "https://armenpress.am/",
    "https://armenpress.am/hy",
    "https://armenpress.am/hy/login",
    "https://armenpress.am/hy/articles",
    "https://armenpress.am/hy/about",
    "https://armenpress.am/hy/history",
    "https://armenpress.am/hy/references",
    "https://armenpress.am/hy/partners",
    "https://armenpress.am/hy/terms",
    "https://armenpress.am/hy/privacy",
  ]

  rule {
    id = "start"
    allow = [
      "^/$",
      "^/hy$",
      "^/hy/about$",
      "^/hy/articles$",
      "^/hy/history$",
      "^/hy/login$",
      "^/hy/partners$",
      "^/hy/privacy$",
      "^/hy/references$",
      "^/hy/terms$",
    ]
  }

  rule {
    id            = "articles"
    allow         = ["^/hy/[a-z0-9-]+/[a-z0-9-]+/?$"]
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
    country = "AM"
  }
}
