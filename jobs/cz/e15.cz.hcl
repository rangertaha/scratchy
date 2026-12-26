job "e15.cz" {
  schedule = "49 4 * * *"
  topics   = ["economy, business and finance"]
  domains  = ["www.e15.cz"]
  start_urls = [
    "http://www.e15.cz/",
    "https://www.e15.cz/rss",
    "https://www.e15.cz/rss/9246",
    "https://www.e15.cz/rss/8365",
    "https://www.e15.cz/rss/7109",
    "https://www.e15.cz/rss/9473",
    "https://www.e15.cz/rss/9474",
    "https://www.e15.cz/rss/6089",
    "https://www.e15.cz/rss/9106",
    "https://www.e15.cz/rss/8317",
    "https://www.e15.cz/rss/6552",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id    = "feeds"
    hosts = ["www.e15.cz"]
    allow = [
      "^/rss$",
      "^/rss/9246$",
      "^/rss/8365$",
      "^/rss/7109$",
      "^/rss/9473$",
      "^/rss/9474$",
      "^/rss/6089$",
      "^/rss/9106$",
      "^/rss/8317$",
      "^/rss/6552$",
    ]
    content_types = ["xml"]
  }

  rule {
    id            = "articles"
    allow         = ["^/[a-z0-9-]+/[a-z0-9-]+/[a-z0-9-]+/?$"]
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
    country  = "CZ"
    city     = "Prague"
    wikidata = "Q1085"
  }
}
