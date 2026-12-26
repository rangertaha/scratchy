job "gomhuriaonline.com" {
  enabled  = false
  schedule = "20 2 * * *"
  domains  = ["algomhuria.gomhuriaonline.com"]
  start_urls = [
    "https://algomhuria.gomhuriaonline.com/",
    "https://algomhuria.gomhuriaonline.com/feed/",
    "https://algomhuria.gomhuriaonline.com/comments/feed/",
    "https://algomhuria.gomhuriaonline.com/author/ayob/feed/",
    "https://algomhuria.gomhuriaonline.com/author/algomhuria/feed/",
    "https://algomhuria.gomhuriaonline.com/author/aymanelsebae/feed/",
    "https://algomhuria.gomhuriaonline.com/author/rashsabre/feed/",
    "https://algomhuria.gomhuriaonline.com/author/khaledyousef/feed/",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id    = "feeds"
    hosts = ["algomhuria.gomhuriaonline.com"]
    allow = [
      "^/feed/$",
      "^/comments/feed/$",
      "^/author/ayob/feed/$",
      "^/author/algomhuria/feed/$",
      "^/author/aymanelsebae/feed/$",
      "^/author/rashsabre/feed/$",
      "^/author/khaledyousef/feed/$",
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
    country = "EG"
  }
}
