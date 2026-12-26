job "thefindernews.com" {
  enabled  = false
  schedule = "25 5 * * *"
  topics   = ["education", "government", "politics and government"]
  domains  = ["thefindernews.com"]
  start_urls = [
    "https://thefindernews.com/",
    "https://thefindernews.com/feed/",
    "https://thefindernews.com/comments/feed/",
    "https://thefindernews.com/category/politics/feed/",
    "https://thefindernews.com/category/news/feed/",
    "https://thefindernews.com/category/featured/feed/",
    "https://thefindernews.com/category/education/feed/",
    "https://thefindernews.com/category/sports/feed/",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id    = "feeds"
    hosts = ["thefindernews.com"]
    allow = [
      "^/feed/$",
      "^/comments/feed/$",
      "^/category/politics/feed/$",
      "^/category/news/feed/$",
      "^/category/featured/feed/$",
      "^/category/education/feed/$",
      "^/category/sports/feed/$",
    ]
    content_types = ["xml"]
  }

  rule {
    id            = "articles"
    allow         = ["^/\\d+/\\d+/\\d+/[a-z0-9-]+/?$"]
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
    country  = "GH"
    city     = "Accra"
    wikidata = "Q3761"
  }
}
