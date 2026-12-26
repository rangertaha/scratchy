job "alwehda.gov.sy" {
  enabled  = false
  schedule = "22 21 * * *"
  topics   = ["arts, culture, entertainment and media", "mass media", "newspaper"]
  domains  = ["jamahir.alwehda.gov.sy"]
  start_urls = [
    "http://jamahir.alwehda.gov.sy/",
    "https://jamahir.alwehda.gov.sy/?feed=rss2",
    "https://jamahir.alwehda.gov.sy/?feed=comments-rss2",
  ]

  rule {
    id            = "feeds"
    hosts         = ["jamahir.alwehda.gov.sy"]
    allow         = ["^/\\?feed=rss2$", "^/\\?feed=comments\\-rss2$"]
    content_types = ["xml"]
  }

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
    country = "SY"
  }
}
