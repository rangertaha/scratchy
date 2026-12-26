job "gunes.com" {
  enabled  = false
  schedule = "33 16 * * *"
  domains  = ["www.gunes.com"]
  start_urls = [
    "https://www.gunes.com/",
    "https://www.gunes.com/gundem",
    "https://www.gunes.com/spor",
    "https://www.gunes.com/magazin",
    "https://www.gunes.com/yasam",
    "https://www.gunes.com/ekonomi",
    "https://www.gunes.com/dunya",
    "https://www.gunes.com/teknoloji",
    "https://www.gunes.com/medya",
    "https://www.gunes.com/sanat",
    "https://www.gunes.com/seyahat",
  ]

  rule {
    id = "start"
    allow = [
      "^/$",
      "^/dunya$",
      "^/ekonomi$",
      "^/gundem$",
      "^/magazin$",
      "^/medya$",
      "^/sanat$",
      "^/seyahat$",
      "^/spor$",
      "^/teknoloji$",
      "^/yasam$",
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
