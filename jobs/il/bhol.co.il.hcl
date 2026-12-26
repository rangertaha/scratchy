job "bhol.co.il" {
  schedule = "9 10 * * *"
  domains  = ["www.bhol.co.il"]
  start_urls = [
    "http://www.bhol.co.il/",
    "https://www.bhol.co.il/contact",
    "https://www.bhol.co.il/archive",
    "https://www.bhol.co.il/newsflash",
    "https://www.bhol.co.il/engaged",
    "https://www.bhol.co.il/about",
    "https://www.bhol.co.il/terms",
    "https://www.bhol.co.il/accessibility",
  ]

  rule {
    id = "start"
    allow = [
      "^/$",
      "^/about$",
      "^/accessibility$",
      "^/archive$",
      "^/contact$",
      "^/engaged$",
      "^/newsflash$",
      "^/terms$",
    ]
  }

  rule {
    id            = "articles"
    allow         = ["^/categories/\\d+/\\d+/?$"]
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
