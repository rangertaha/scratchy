job "zman.co.il" {
  enabled  = false
  schedule = "25 1 * * *"
  domains  = ["www.zman.co.il"]
  start_urls = [
    "https://www.zman.co.il/",
    "https://www.zman.co.il/feed/posts/",
    "https://www.zman.co.il/contact/",
    "https://www.zman.co.il/about/",
    "https://www.zman.co.il/privacy/",
    "https://www.zman.co.il/accessibility/",
    "https://www.zman.co.il/comments",
    "https://www.zman.co.il/democracy/",
  ]

  rule {
    id    = "start"
    allow = ["^/$", "^/feed/posts/$"]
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
