job "thecostaricanews.com" {
  enabled  = false
  schedule = "48 19 * * *"
  topics   = ["arts, culture, entertainment and media"]
  domains  = ["thecostaricanews.com"]
  start_urls = [
    "https://thecostaricanews.com/",
    "https://thecostaricanews.com/feed/",
    "https://thecostaricanews.com/category/spiritual/feed/",
    "https://thecostaricanews.com/category/education/feed/",
    "https://thecostaricanews.com/category/entertainment/feed/",
    "https://thecostaricanews.com/category/eco/feed/",
    "https://thecostaricanews.com/category/tcrn/feed/",
    "https://thecostaricanews.com/category/money/feed/",
    "https://thecostaricanews.com/category/featured-event/feed/",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id    = "feeds"
    hosts = ["thecostaricanews.com"]
    allow = [
      "^/feed/$",
      "^/category/spiritual/feed/$",
      "^/category/education/feed/$",
      "^/category/entertainment/feed/$",
      "^/category/eco/feed/$",
      "^/category/tcrn/feed/$",
      "^/category/money/feed/$",
      "^/category/featured\\-event/feed/$",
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
    country  = "CR"
    city     = "San José"
    wikidata = "Q3070"
  }
}
