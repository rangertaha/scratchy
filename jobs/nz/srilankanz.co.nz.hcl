job "srilankanz.co.nz" {
  enabled  = false
  schedule = "52 3 * * *"
  topics   = ["arts, culture, entertainment and media", "communities", "mass media", "newspaper", "society"]
  domains  = ["www.srilankanz.co.nz"]
  start_urls = [
    "https://www.srilankanz.co.nz/",
    "https://www.srilankanz.co.nz/feed",
    "https://www.srilankanz.co.nz/comments/feed",
    "https://www.srilankanz.co.nz/category/poems/feed",
    "https://www.srilankanz.co.nz/category/health/feed",
    "https://www.srilankanz.co.nz/category/shortstory/feed",
    "https://www.srilankanz.co.nz/category/sports/feed",
    "https://www.srilankanz.co.nz/category/people/feed",
    "https://www.srilankanz.co.nz/category/community/feed",
    "https://www.srilankanz.co.nz/author/srilankanz/feed",
    "https://www.srilankanz.co.nz/category/news/feed",
    "https://www.srilankanz.co.nz/poems/hithawatha/feed",
    "https://www.srilankanz.co.nz/category/interviews/feed",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id    = "feeds"
    hosts = ["www.srilankanz.co.nz"]
    allow = [
      "^/feed$",
      "^/comments/feed$",
      "^/category/poems/feed$",
      "^/category/health/feed$",
      "^/category/shortstory/feed$",
      "^/category/sports/feed$",
      "^/category/people/feed$",
      "^/category/community/feed$",
      "^/author/srilankanz/feed$",
      "^/category/news/feed$",
      "^/poems/hithawatha/feed$",
      "^/category/interviews/feed$",
    ]
    content_types = ["xml"]
  }

  rule {
    id            = "articles"
    allow         = ["^/[a-z0-9-]+/[a-z0-9-]+/?$"]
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
    country  = "NZ"
    city     = "Wellington"
    wikidata = "Q23661"
  }
}
