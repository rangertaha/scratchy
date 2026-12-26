job "israeltoday.co.il" {
  enabled  = false
  schedule = "37 6 * * *"
  domains  = ["www.israeltoday.co.il"]
  start_urls = [
    "https://www.israeltoday.co.il/",
    "https://www.israeltoday.co.il/read/culture/feed/",
    "https://www.israeltoday.co.il/read/conflict/feed/",
    "https://www.israeltoday.co.il/read/opinions/feed/",
    "https://www.israeltoday.co.il/read/faith/feed/",
    "https://www.israeltoday.co.il/read/coronavirus/feed/",
    "https://www.israeltoday.co.il/read/israel/feed/",
    "https://www.israeltoday.co.il/read/galleries/feed/",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id    = "feeds"
    hosts = ["www.israeltoday.co.il"]
    allow = [
      "^/read/culture/feed/$",
      "^/read/conflict/feed/$",
      "^/read/opinions/feed/$",
      "^/read/faith/feed/$",
      "^/read/coronavirus/feed/$",
      "^/read/israel/feed/$",
      "^/read/galleries/feed/$",
    ]
    content_types = ["xml"]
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
    country = "IL"
  }
}
