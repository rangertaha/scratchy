job "marshallislandsjournal.com" {
  enabled  = false
  schedule = "39 1 * * *"
  domains  = ["marshallislandsjournal.com"]
  start_urls = [
    "https://marshallislandsjournal.com/",
    "https://marshallislandsjournal.com/feed/",
    "https://marshallislandsjournal.com/comments/feed/",
    "https://marshallislandsjournal.com/publications/feed/",
    "https://marshallislandsjournal.com/category/news/feed/",
    "https://marshallislandsjournal.com/category/micronitor/feed/",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id    = "feeds"
    hosts = ["marshallislandsjournal.com"]
    allow = [
      "^/feed/$",
      "^/comments/feed/$",
      "^/publications/feed/$",
      "^/category/news/feed/$",
      "^/category/micronitor/feed/$",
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
    country  = "MH"
    city     = "Majuro"
    wikidata = "Q12919"
  }
}
