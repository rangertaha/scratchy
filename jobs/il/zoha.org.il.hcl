job "zoha.org.il" {
  enabled  = false
  schedule = "42 9 * * *"
  domains  = ["zoha.org.il"]
  start_urls = [
    "https://zoha.org.il/",
    "https://zoha.org.il/feed/",
    "https://zoha.org.il/comments/feed/",
    "https://zoha.org.il/category/labour/feed/",
    "https://zoha.org.il/category/occupation/feed/",
    "https://zoha.org.il/category/feminism/feed/",
    "https://zoha.org.il/category/worldwide/feed/",
    "https://zoha.org.il/category/culture/feed/",
    "https://zoha.org.il/category/democracy/feed/",
    "https://zoha.org.il/category/general/feed/",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id    = "feeds"
    hosts = ["zoha.org.il"]
    allow = [
      "^/feed/$",
      "^/comments/feed/$",
      "^/category/labour/feed/$",
      "^/category/occupation/feed/$",
      "^/category/feminism/feed/$",
      "^/category/worldwide/feed/$",
      "^/category/culture/feed/$",
      "^/category/democracy/feed/$",
      "^/category/general/feed/$",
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
    country = "IL"
  }
}
