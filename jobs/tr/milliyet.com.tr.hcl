job "milliyet.com.tr" {
  enabled  = false
  schedule = "53 21 * * *"
  topics   = ["arts and entertainment", "arts, culture, entertainment and media", "dance"]
  domains  = ["www.milliyet.com.tr"]
  start_urls = [
    "https://www.milliyet.com.tr/",
    "https://www.milliyet.com.tr/gundem/",
    "https://www.milliyet.com.tr/yazarlar/",
    "https://www.milliyet.com.tr/ekonomi/",
    "https://www.milliyet.com.tr/dunya/",
    "https://www.milliyet.com.tr/skorer/",
    "https://www.milliyet.com.tr/magazin/",
    "https://www.milliyet.com.tr/pembenar/",
    "https://www.milliyet.com.tr/bildirimler/",
    "https://www.milliyet.com.tr/uzmanpara/",
    "https://www.milliyet.com.tr/skorer/fikstur/",
  ]

  rule {
    id    = "start"
    allow = ["^/$", "^/skorer/fikstur/$"]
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
