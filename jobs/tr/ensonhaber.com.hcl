job "ensonhaber.com" {
  enabled  = false
  schedule = "10 17 * * *"
  domains  = ["www.ensonhaber.com"]
  start_urls = [
    "https://www.ensonhaber.com/",
    "https://www.ensonhaber.com/arama",
    "https://www.ensonhaber.com/login",
    "https://www.ensonhaber.com/yazarlar",
    "https://www.ensonhaber.com/gundem",
    "https://www.ensonhaber.com/ekonomi",
    "https://www.ensonhaber.com/kralspor",
    "https://www.ensonhaber.com/dunya",
    "https://www.ensonhaber.com/magazin",
    "https://www.ensonhaber.com/teknoloji",
    "https://www.ensonhaber.com/saglik",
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
    country = "TR"
  }
}
