job "mashreghnews.ir" {
  enabled  = false
  schedule = "40 8 * * *"
  domains  = ["www.mashreghnews.ir"]
  start_urls = [
    "https://www.mashreghnews.ir/",
    "https://www.mashreghnews.ir/archive",
    "https://www.mashreghnews.ir/service/photo",
    "https://www.mashreghnews.ir/service/Comments",
    "https://www.mashreghnews.ir/links",
    "https://www.mashreghnews.ir/service/bazaar",
  ]

  rule {
    id    = "articles"
    allow = ["^/"]
    deny = [
      "^/(author|authors|people|staff|profile|profiles|journalist|journalists|reporter|reporters|columnist|columnists|team|autor|autora|autores|auteur|auteurs|autore|autori|autoren|yazar|yazarlar|penulis|skribent|forfatter)/[^/?#]+/?$",
    ]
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
    country = "IR"
  }
}
