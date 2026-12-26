job "taqadoum.mr" {
  enabled  = false
  schedule = "49 19 * * *"
  domains  = ["taqadoum.mr"]
  start_urls = [
    "https://taqadoum.mr/",
    "https://taqadoum.mr/rss.xml",
    "https://taqadoum.mr/taxonomy/term/1/feed",
    "https://taqadoum.mr/taxonomy/term/954/feed",
    "https://taqadoum.mr/taxonomy/term/997/feed",
    "https://taqadoum.mr/taxonomy/term/980/feed",
    "https://taqadoum.mr/taxonomy/term/999/feed",
    "https://taqadoum.mr/taxonomy/term/1006/feed",
    "https://taqadoum.mr/taxonomy/term/979/feed",
  ]

  rule {
    id    = "feeds"
    hosts = ["taqadoum.mr"]
    allow = [
      "^/rss\\.xml$",
      "^/taxonomy/term/1/feed$",
      "^/taxonomy/term/954/feed$",
      "^/taxonomy/term/997/feed$",
      "^/taxonomy/term/980/feed$",
      "^/taxonomy/term/999/feed$",
      "^/taxonomy/term/1006/feed$",
      "^/taxonomy/term/979/feed$",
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
    country = "MR"
  }
}
