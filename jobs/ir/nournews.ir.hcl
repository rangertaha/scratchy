job "nournews.ir" {
  enabled  = false
  schedule = "56 14 * * *"
  domains  = ["nournews.ir"]
  start_urls = [
    "https://nournews.ir/",
    "https://nournews.ir/fa/",
    "https://nournews.ir/en/",
    "https://nournews.ir/ar/",
    "https://nournews.ir/ru/",
    "https://nournews.ir/zh/",
    "https://nournews.ir/he/",
    "https://nournews.ir/fa/feeds/",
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
