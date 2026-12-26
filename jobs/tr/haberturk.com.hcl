job "haberturk.com" {
  enabled  = false
  schedule = "3 13 * * *"
  domains  = ["www.haberturk.com"]
  start_urls = [
    "https://www.haberturk.com/",
    "https://www.haberturk.com/ekonomi",
    "https://www.haberturk.com/ekonomi/altin",
    "https://www.haberturk.com/ekonomi/borsa",
    "https://www.haberturk.com/canliyayin",
    "https://www.haberturk.com/gundem",
    "https://www.haberturk.com/dunya",
    "https://www.haberturk.com/spor",
    "https://www.haberturk.com/magazin",
    "https://www.haberturk.com/saglik",
    "https://www.haberturk.com/htyazarlar",
  ]

  rule {
    id = "start"
    allow = [
      "^/$",
      "^/canliyayin$",
      "^/dunya$",
      "^/ekonomi$",
      "^/gundem$",
      "^/htyazarlar$",
      "^/magazin$",
      "^/saglik$",
      "^/spor$",
    ]
  }

  rule {
    id            = "articles"
    allow         = ["^/[a-z0-9-]+/[a-z0-9-]+/?$"]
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
