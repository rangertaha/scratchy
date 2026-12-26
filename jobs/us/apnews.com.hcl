job "apnews.com" {
  title    = "AP News"
  lang     = "en"
  enabled  = false
  priority = 10
  schedule = "37 5 * * *"
  domains  = ["apnews.com"]
  start_urls = [
    "https://apnews.com/hub/world-news",
    "https://apnews.com/hub/us-news",
    "https://apnews.com/hub/politics",
    "https://apnews.com/hub/business",
  ]

  rule {
    id            = "articles"
    allow         = ["^/article/[a-z0-9-]+-[0-9a-f]{32}$"]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id            = "hubs"
    allow         = ["^/hub/(world-news|us-news|politics|business)$"]
    content_types = ["html"]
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
    page_limit  = 200
    depth_limit = 2
    delay       = "2s"
    per_host    = 1
  }
}
