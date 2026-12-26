job "nasepravda.cz" {
  enabled  = false
  schedule = "14 15 * * *"
  domains  = ["www.nasepravda.cz"]
  start_urls = [
    "https://www.nasepravda.cz/",
    "https://www.nasepravda.cz/feed/",
    "https://www.nasepravda.cz/feed/atom/",
    "https://www.nasepravda.cz/comments/feed/",
    "https://www.nasepravda.cz/aktualne/feed/",
    "https://www.nasepravda.cz/komentare/feed/",
    "https://www.nasepravda.cz/rozhovory/feed/",
    "https://www.nasepravda.cz/author/admin/feed/",
  ]

  rule {
    id    = "feeds"
    hosts = ["www.nasepravda.cz"]
    allow = [
      "^/feed/$",
      "^/feed/atom/$",
      "^/comments/feed/$",
      "^/aktualne/feed/$",
      "^/komentare/feed/$",
      "^/rozhovory/feed/$",
      "^/author/admin/feed/$",
    ]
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
    country  = "CZ"
    city     = "Prague"
    wikidata = "Q1085"
  }
}
