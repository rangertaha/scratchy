job "arabtimesonline.com" {
  enabled  = false
  schedule = "12 9 * * *"
  domains  = ["www.arabtimesonline.com"]
  start_urls = [
    "http://www.arabtimesonline.com/",
    "https://www.arabtimesonline.com/contact/",
    "https://www.arabtimesonline.com/advertisement/",
    "https://www.arabtimesonline.com/rss",
  ]

  rule {
    id    = "start"
    allow = ["^/$", "^/advertisement/$", "^/contact/$", "^/rss$"]
  }

  rule {
    id            = "articles"
    allow         = ["^/news/category/[a-z0-9-]+/?$"]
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
    country = "KW"
  }
}
