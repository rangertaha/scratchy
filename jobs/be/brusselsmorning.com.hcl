job "brusselsmorning.com" {
  enabled  = false
  schedule = "34 13 * * *"
  topics = [
    "armed conflict",
    "arts, culture, entertainment and media",
    "conflict, war and peace",
    "mass media",
    "newspaper",
    "war",
  ]
  domains = ["brusselsmorning.com"]
  start_urls = [
    "https://brusselsmorning.com/",
    "https://brusselsmorning.com/feed/",
    "https://brusselsmorning.com/comments/feed/",
    "https://brusselsmorning.com/category/europe/feed/",
    "https://brusselsmorning.com/category/opinion/feed/",
    "https://brusselsmorning.com/category/politics/feed/",
    "https://brusselsmorning.com/category/world/feed/",
    "https://brusselsmorning.com/category/crime/feed/",
    "https://brusselsmorning.com/author/sarhanbasem/feed/",
    "https://brusselsmorning.com/category/economy/feed/",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id    = "feeds"
    hosts = ["brusselsmorning.com"]
    allow = [
      "^/feed/$",
      "^/comments/feed/$",
      "^/category/europe/feed/$",
      "^/category/opinion/feed/$",
      "^/category/politics/feed/$",
      "^/category/world/feed/$",
      "^/category/crime/feed/$",
      "^/author/sarhanbasem/feed/$",
      "^/category/economy/feed/$",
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
    country  = "BE"
    city     = "Etterbeek"
    wikidata = "Q192859"
  }
}
