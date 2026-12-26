job "dha.com.tr" {
  schedule = "52 9 * * *"
  domains  = ["www.dha.com.tr"]
  start_urls = [
    "http://www.dha.com.tr/",
    "http://www.dha.com.tr/gundem/",
    "http://www.dha.com.tr/politika/",
    "http://www.dha.com.tr/spor/",
    "http://www.dha.com.tr/dunya/",
    "http://www.dha.com.tr/ekonomi/",
    "http://www.dha.com.tr/kurumsal/",
    "http://www.dha.com.tr/english/",
    "http://www.dha.com.tr/reklam/",
    "https://www.dha.com.tr/gundem/",
    "https://www.dha.com.tr/politika/",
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
