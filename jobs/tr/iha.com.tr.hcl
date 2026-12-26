job "iha.com.tr" {
  enabled  = false
  schedule = "13 7 * * *"
  domains  = ["www.iha.com.tr"]
  start_urls = [
    "https://www.iha.com.tr/",
    "https://www.iha.com.tr/gundem",
    "https://www.iha.com.tr/politika",
    "https://www.iha.com.tr/ekonomi",
    "https://www.iha.com.tr/dunya",
    "https://www.iha.com.tr/asayis",
    "https://www.iha.com.tr/spor",
    "https://www.iha.com.tr/video",
    "https://www.iha.com.tr/belgesel",
    "https://www.iha.com.tr/foto",
    "https://www.iha.com.tr/aktuel",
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
