job "anarchy.bg" {
  enabled  = false
  schedule = "10 8 * * *"
  domains  = ["www.anarchy.bg"]
  start_urls = [
    "https://www.anarchy.bg/%D0%B2%D0%B5%D1%81%D1%82%D0%BD%D0%B8%D0%BA/",
    "https://www.anarchy.bg/feed/",
    "https://www.anarchy.bg/comments/feed/",
    "https://www.anarchy.bg/category/english/feed/",
  ]

  rule {
    id            = "feeds"
    hosts         = ["www.anarchy.bg"]
    allow         = ["^/feed/$", "^/comments/feed/$", "^/category/english/feed/$"]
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
    country  = "BG"
    city     = "Sofia"
    wikidata = "Q472"
  }
}
