job "lematindz.net" {
  enabled  = false
  schedule = "29 21 * * *"
  domains  = ["www.lematindz.net"]
  start_urls = [
    "https://www.lematindz.net/",
    "https://www.lematindz.net/feed/",
    "https://www.lematindz.net/comments/feed/",
    "https://www.lematindz.net/chroniques/feed/",
    "https://www.lematindz.net/communiques/feed/",
    "https://www.lematindz.net/editorial/feed/",
    "https://www.lematindz.net/politique/feed/",
    "https://www.lematindz.net/sport/feed/",
    "https://www.lematindz.net/actualite/feed/",
    "https://www.lematindz.net/international/feed/",
    "https://www.lematindz.net/culture/feed/",
    "https://www.lematindz.net/author/redaction/feed/",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id    = "feeds"
    hosts = ["www.lematindz.net"]
    allow = [
      "^/feed/$",
      "^/comments/feed/$",
      "^/chroniques/feed/$",
      "^/communiques/feed/$",
      "^/editorial/feed/$",
      "^/politique/feed/$",
      "^/sport/feed/$",
      "^/actualite/feed/$",
      "^/international/feed/$",
      "^/culture/feed/$",
      "^/author/redaction/feed/$",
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
    country = "DZ"
  }
}
