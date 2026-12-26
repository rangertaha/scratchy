job "diken.com.tr" {
  schedule = "47 12 * * *"
  domains  = ["www.diken.com.tr"]
  start_urls = [
    "http://www.diken.com.tr/",
    "https://www.diken.com.tr/feed/",
    "https://www.diken.com.tr/comments/feed/",
    "https://www.diken.com.tr/kategori/aktuel/feed/",
    "https://www.diken.com.tr/kategori/ekonomi/feed/",
    "https://www.diken.com.tr/kategori/medya/feed/",
    "https://www.diken.com.tr/kategori/analiz/feed/",
    "https://www.diken.com.tr/kategori/dunya/feed/",
    "https://www.diken.com.tr/kategori/agora/feed/",
    "https://www.diken.com.tr/kategori/astroloji/feed/",
    "https://www.diken.com.tr/kategori/keyif/feed/",
    "https://www.diken.com.tr/kategori/surdurulebilirlik/feed/",
    "https://www.diken.com.tr/kategori/saglik/feed/",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id    = "feeds"
    hosts = ["www.diken.com.tr"]
    allow = [
      "^/feed/$",
      "^/comments/feed/$",
      "^/kategori/aktuel/feed/$",
      "^/kategori/ekonomi/feed/$",
      "^/kategori/medya/feed/$",
      "^/kategori/analiz/feed/$",
      "^/kategori/dunya/feed/$",
      "^/kategori/agora/feed/$",
      "^/kategori/astroloji/feed/$",
      "^/kategori/keyif/feed/$",
      "^/kategori/surdurulebilirlik/feed/$",
      "^/kategori/saglik/feed/$",
    ]
    content_types = ["xml"]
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
