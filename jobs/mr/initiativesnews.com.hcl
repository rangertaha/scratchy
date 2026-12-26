job "initiativesnews.com" {
  enabled  = false
  schedule = "19 7 * * *"
  topics   = ["economy, business and finance"]
  domains  = ["initiativesnews.com"]
  start_urls = [
    "https://initiativesnews.com/",
    "https://initiativesnews.com/feed/",
    "https://initiativesnews.com/comments/feed/",
    "https://initiativesnews.com/category/pulaar/feed/",
    "https://initiativesnews.com/category/economie/feed/",
    "https://initiativesnews.com/category/breves/feed/",
    "https://initiativesnews.com/category/actualites/feed/",
    "https://initiativesnews.com/category/business/feed/",
    "https://initiativesnews.com/author/joti/feed/",
    "https://initiativesnews.com/category/reportages/feed/",
    "https://initiativesnews.com/category/annonce/feed/",
    "https://initiativesnews.com/category/interviews/feed/",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id    = "feeds"
    hosts = ["initiativesnews.com"]
    allow = [
      "^/feed/$",
      "^/comments/feed/$",
      "^/category/pulaar/feed/$",
      "^/category/economie/feed/$",
      "^/category/breves/feed/$",
      "^/category/actualites/feed/$",
      "^/category/business/feed/$",
      "^/author/joti/feed/$",
      "^/category/reportages/feed/$",
      "^/category/annonce/feed/$",
      "^/category/interviews/feed/$",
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
    country = "MR"
  }
}
