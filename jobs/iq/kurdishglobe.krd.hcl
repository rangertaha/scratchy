job "kurdishglobe.krd" {
  enabled  = false
  schedule = "46 21 * * *"
  topics = [
    "arts, culture, entertainment and media",
    "government",
    "politics and government",
    "science and technology",
  ]
  domains = ["kurdishglobe.krd"]
  start_urls = [
    "https://kurdishglobe.krd/",
    "https://kurdishglobe.krd/feed/",
    "https://kurdishglobe.krd/comments/feed/",
    "https://kurdishglobe.krd/category/newsevents/feed/",
    "https://kurdishglobe.krd/category/iraq/feed/",
    "https://kurdishglobe.krd/category/business/feed/",
    "https://kurdishglobe.krd/category/opinion/feed/",
    "https://kurdishglobe.krd/category/scientific/feed/",
    "https://kurdishglobe.krd/category/national/feed/",
    "https://kurdishglobe.krd/category/reportinterview/feed/",
    "https://kurdishglobe.krd/category/sport/feed/",
    "https://kurdishglobe.krd/category/archive/feed/",
    "https://kurdishglobe.krd/category/health/feed/",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id    = "feeds"
    hosts = ["kurdishglobe.krd"]
    allow = [
      "^/feed/$",
      "^/comments/feed/$",
      "^/category/newsevents/feed/$",
      "^/category/iraq/feed/$",
      "^/category/business/feed/$",
      "^/category/opinion/feed/$",
      "^/category/scientific/feed/$",
      "^/category/national/feed/$",
      "^/category/reportinterview/feed/$",
      "^/category/sport/feed/$",
      "^/category/archive/feed/$",
      "^/category/health/feed/$",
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
    country  = "IQ"
    city     = "Erbil"
    wikidata = "Q132754"
  }
}
