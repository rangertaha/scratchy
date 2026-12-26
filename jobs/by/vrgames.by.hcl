job "vrgames.by" {
  enabled    = false
  schedule   = "58 1 * * *"
  domains    = ["vrgames.by"]
  start_urls = ["https://vrgames.by/", "https://vrgames.by/rss.xml", "https://vrgames.by/taxonomy/term/31/feed"]

  rule {
    id            = "feeds"
    hosts         = ["vrgames.by"]
    allow         = ["^/rss\\.xml$", "^/taxonomy/term/31/feed$"]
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
    country  = "BY"
    city     = "Minsk"
    wikidata = "Q2280"
  }
}
