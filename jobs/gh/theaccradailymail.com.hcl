job "theaccradailymail.com" {
  enabled  = false
  schedule = "27 3 * * *"
  topics   = ["arts, culture, entertainment and media", "culture", "society", "sport"]
  domains  = ["theaccradailymail.com"]
  start_urls = [
    "https://theaccradailymail.com/",
    "https://theaccradailymail.com/feed/",
    "https://theaccradailymail.com/comments/feed/",
    "https://theaccradailymail.com/sports/feed/",
    "https://theaccradailymail.com/technology/feed/",
    "https://theaccradailymail.com/health/feed/",
    "https://theaccradailymail.com/opinions/feed/",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id    = "feeds"
    hosts = ["theaccradailymail.com"]
    allow = [
      "^/feed/$",
      "^/comments/feed/$",
      "^/sports/feed/$",
      "^/technology/feed/$",
      "^/health/feed/$",
      "^/opinions/feed/$",
    ]
    content_types = ["xml"]
  }

  rule {
    id            = "articles"
    allow         = ["^/\\d+/\\d+/\\d+/[a-z0-9-]+/?$"]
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
    country  = "GH"
    city     = "Accra"
    wikidata = "Q3761"
  }
}
