job "harici.com.tr" {
  enabled  = false
  schedule = "6 7 * * *"
  domains  = ["harici.com.tr"]
  start_urls = [
    "https://harici.com.tr/",
    "https://harici.com.tr/feed/",
    "https://harici.com.tr/comments/feed/",
    "https://harici.com.tr/kategori/doguakdeniz/feed/",
    "https://harici.com.tr/kategori/diplomasi/feed/",
    "https://harici.com.tr/kategori/dunyabasini/feed/",
    "https://harici.com.tr/kategori/asya/feed/",
    "https://harici.com.tr/kategori/amerika/feed/",
    "https://harici.com.tr/kategori/ortadogu/feed/",
    "https://harici.com.tr/kategori/avrupa/feed/",
    "https://harici.com.tr/kategori/soylesi/feed/",
    "https://harici.com.tr/kategori/rusya/feed/",
    "https://harici.com.tr/kategori/video/feed/",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id    = "feeds"
    hosts = ["harici.com.tr"]
    allow = [
      "^/feed/$",
      "^/comments/feed/$",
      "^/kategori/doguakdeniz/feed/$",
      "^/kategori/diplomasi/feed/$",
      "^/kategori/dunyabasini/feed/$",
      "^/kategori/asya/feed/$",
      "^/kategori/amerika/feed/$",
      "^/kategori/ortadogu/feed/$",
      "^/kategori/avrupa/feed/$",
      "^/kategori/soylesi/feed/$",
      "^/kategori/rusya/feed/$",
      "^/kategori/video/feed/$",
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
