job "rethnea.gr" {
  enabled  = false
  schedule = "9 12 * * *"
  domains  = ["rethnea.gr"]
  start_urls = [
    "https://rethnea.gr/",
    "https://rethnea.gr/feed/",
    "https://rethnea.gr/category/ellada/feed/",
    "https://rethnea.gr/category/politismos/feed/",
    "https://rethnea.gr/category/athlhtika/feed/",
    "https://rethnea.gr/events/feed/",
    "https://rethnea.gr/category/synergates/feed/",
    "https://rethnea.gr/author/rethneadmin/feed/",
    "https://rethnea.gr/author/kostakoglou/feed/",
    "https://rethnea.gr/author/rafaella/feed/",
    "https://rethnea.gr/author/rallis/feed/",
  ]

  rule {
    id    = "feeds"
    hosts = ["rethnea.gr"]
    allow = [
      "^/feed/$",
      "^/category/ellada/feed/$",
      "^/category/politismos/feed/$",
      "^/category/athlhtika/feed/$",
      "^/events/feed/$",
      "^/category/synergates/feed/$",
      "^/author/rethneadmin/feed/$",
      "^/author/kostakoglou/feed/$",
      "^/author/rafaella/feed/$",
      "^/author/rallis/feed/$",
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
    country  = "GR"
    city     = "Rethymno"
    wikidata = "Q200908"
  }
}
