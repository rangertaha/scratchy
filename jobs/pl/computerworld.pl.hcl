job "computerworld.pl" {
  schedule = "47 17 * * *"
  domains  = ["www.computerworld.pl"]
  start_urls = [
    "https://www.computerworld.pl/",
    "https://www.computerworld.pl/security/feed/",
    "https://www.computerworld.pl/analytics/feed/",
    "https://www.computerworld.pl/automotive/feed/",
    "https://www.computerworld.pl/mobile/feed/",
    "https://www.computerworld.pl/careers/feed/",
    "https://www.computerworld.pl/markets/feed/",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id    = "feeds"
    hosts = ["www.computerworld.pl"]
    allow = [
      "^/security/feed/$",
      "^/analytics/feed/$",
      "^/automotive/feed/$",
      "^/mobile/feed/$",
      "^/careers/feed/$",
      "^/markets/feed/$",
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
    country  = "PL"
    city     = "Warsaw"
    wikidata = "Q270"
  }
}
