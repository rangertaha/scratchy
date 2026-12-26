job "aa.com.tr" {
  schedule = "58 7 * * *"
  topics = [
    "economy, business and finance",
    "electricity",
    "energy and resource",
    "environment",
    "international relations",
    "natural gas",
    "nature",
    "oil and gas",
    "politics and government",
    "products and services",
    "utilities",
  ]
  domains = ["www.aa.com.tr"]
  start_urls = [
    "https://www.aa.com.tr/en",
    "https://www.aa.com.tr/en/rss/",
    "https://www.aa.com.tr/ba/rss/",
    "https://www.aa.com.tr/rss/",
    "https://www.aa.com.tr/tr/rss/",
    "https://www.aa.com.tr/ru/rss/",
    "https://www.aa.com.tr/fr/rss/",
  ]

  rule {
    id    = "start"
    allow = ["^/en$"]
  }

  rule {
    id            = "feeds"
    hosts         = ["www.aa.com.tr"]
    allow         = ["^/en/rss/$", "^/ba/rss/$", "^/rss/$", "^/tr/rss/$", "^/ru/rss/$", "^/fr/rss/$"]
    content_types = ["xml"]
  }

  rule {
    id            = "articles"
    allow         = ["^/[a-z0-9-]+/[a-z0-9-]+/[a-z0-9-]+/?$"]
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
    depth_limit = 10
    delay       = "2s"
    per_host    = 1
  }

  place {
    country = "TR"
  }
}
