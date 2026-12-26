job "guyanatimesgy.com" {
  enabled  = false
  schedule = "3 12 * * *"
  domains  = ["guyanatimesgy.com"]
  start_urls = [
    "https://guyanatimesgy.com/",
    "https://guyanatimesgy.com/feed/",
    "https://guyanatimesgy.com/comments/feed/",
    "https://guyanatimesgy.com/home/feed/",
    "https://guyanatimesgy.com/author/nsoomaroo/feed/",
  ]

  rule {
    id            = "feeds"
    hosts         = ["guyanatimesgy.com"]
    allow         = ["^/feed/$", "^/comments/feed/$", "^/home/feed/$", "^/author/nsoomaroo/feed/$"]
    content_types = ["xml"]
  }

  rule {
    id    = "articles"
    allow = ["^/"]
    deny = [
      "^/(author|authors|people|staff|profile|profiles|journalist|journalists|reporter|reporters|columnist|columnists|team|autor|autora|autores|auteur|auteurs|autore|autori|autoren|yazar|yazarlar|penulis|skribent|forfatter)/[^/?#]+/?$",
    ]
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
    country  = "GY"
    city     = "Georgetown"
    wikidata = "Q10717"
  }
}
