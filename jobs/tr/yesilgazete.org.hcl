job "yesilgazete.org" {
  enabled  = false
  schedule = "56 4 * * *"
  domains  = ["yesilgazete.org"]
  start_urls = [
    "https://yesilgazete.org/",
    "https://yesilgazete.org/feed/",
    "https://yesilgazete.org/comments/feed/",
    "https://yesilgazete.org/author/alevkarakartal/feed/",
    "https://yesilgazete.org/author/aatauz/feed/",
    "https://yesilgazete.org/author/pinar/feed/",
    "https://yesilgazete.org/author/jalekarabekir/feed/",
    "https://yesilgazete.org/author/ayseuyduranoglu/feed/",
    "https://yesilgazete.org/author/sedat/feed/",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id    = "feeds"
    hosts = ["yesilgazete.org"]
    allow = [
      "^/feed/$",
      "^/comments/feed/$",
      "^/author/alevkarakartal/feed/$",
      "^/author/aatauz/feed/$",
      "^/author/pinar/feed/$",
      "^/author/jalekarabekir/feed/$",
      "^/author/ayseuyduranoglu/feed/$",
      "^/author/sedat/feed/$",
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
    country = "TR"
  }
}
