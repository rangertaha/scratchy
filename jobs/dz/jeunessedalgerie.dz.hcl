job "jeunessedalgerie.dz" {
  enabled  = false
  schedule = "5 0 * * *"
  topics   = ["arts, culture, entertainment and media", "economy, business and finance"]
  domains  = ["jeunessedalgerie.dz"]
  start_urls = [
    "https://jeunessedalgerie.dz/",
    "https://jeunessedalgerie.dz/feed/",
    "https://jeunessedalgerie.dz/comments/feed/",
    "https://jeunessedalgerie.dz/home-3/feed/",
    "https://jeunessedalgerie.dz/category/technologie/feed/",
    "https://jeunessedalgerie.dz/category/chronique/feed/",
    "https://jeunessedalgerie.dz/category/culture/feed/",
    "https://jeunessedalgerie.dz/category/monde/feed/",
    "https://jeunessedalgerie.dz/category/algerie/feed/",
    "https://jeunessedalgerie.dz/category/region/feed/",
    "https://jeunessedalgerie.dz/category/economie/feed/",
    "https://jeunessedalgerie.dz/category/sports/feed/",
    "https://jeunessedalgerie.dz/category/contribution/feed/",
    "https://jeunessedalgerie.dz/author/jeunesse/feed/",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id    = "feeds"
    hosts = ["jeunessedalgerie.dz"]
    allow = [
      "^/feed/$",
      "^/comments/feed/$",
      "^/home\\-3/feed/$",
      "^/category/technologie/feed/$",
      "^/category/chronique/feed/$",
      "^/category/culture/feed/$",
      "^/category/monde/feed/$",
      "^/category/algerie/feed/$",
      "^/category/region/feed/$",
      "^/category/economie/feed/$",
      "^/category/sports/feed/$",
      "^/category/contribution/feed/$",
      "^/author/jeunesse/feed/$",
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
    country = "DZ"
  }
}
