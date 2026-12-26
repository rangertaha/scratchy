job "hakolhayehudi.co.il" {
  enabled  = false
  schedule = "53 10 * * *"
  domains  = ["www.hakolhayehudi.co.il"]
  start_urls = [
    "http://www.hakolhayehudi.co.il/",
    "https://www.hakolhayehudi.co.il/about",
    "https://www.hakolhayehudi.co.il/donations",
    "https://www.hakolhayehudi.co.il/contact",
    "https://www.hakolhayehudi.co.il/privacy",
    "https://www.hakolhayehudi.co.il/category/news",
    "https://www.hakolhayehudi.co.il/category/security",
    "https://www.hakolhayehudi.co.il/category/english",
    "https://www.hakolhayehudi.co.il/category/opinions",
    "https://www.hakolhayehudi.co.il/category/research",
    "https://www.hakolhayehudi.co.il/redemail",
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
    country = "IL"
  }
}
