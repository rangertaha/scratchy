job "palinfo.com" {
  enabled  = false
  schedule = "8 0 * * *"
  domains  = ["palinfo.com"]
  start_urls = [
    "https://palinfo.com/",
    "https://palinfo.com/category/international/feed/",
    "https://palinfo.com/category/news/feed/",
    "https://palinfo.com/category/studies/feed/",
    "https://palinfo.com/category/featured/feed/",
    "https://palinfo.com/category/interviews/feed/",
    "https://palinfo.com/category/reports/feed/",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id    = "feeds"
    hosts = ["palinfo.com"]
    allow = [
      "^/category/international/feed/$",
      "^/category/news/feed/$",
      "^/category/studies/feed/$",
      "^/category/featured/feed/$",
      "^/category/interviews/feed/$",
      "^/category/reports/feed/$",
    ]
    content_types = ["xml"]
  }

  rule {
    id            = "articles"
    allow         = ["^/news/\\d+/\\d+/\\d+/\\d+/?$"]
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
    country = "PS"
  }
}
