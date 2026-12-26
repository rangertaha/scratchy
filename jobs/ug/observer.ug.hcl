job "observer.ug" {
  enabled  = false
  schedule = "18 8 * * *"
  domains  = ["observer.ug"]
  start_urls = [
    "https://observer.ug/",
    "https://observer.ug/feed/",
    "https://observer.ug/comments/feed/",
    "https://observer.ug/category/news/feed/",
    "https://observer.ug/category/business/feed/",
    "https://observer.ug/category/technology/feed/",
    "https://observer.ug/category/viewpoint/feed/",
    "https://observer.ug/category/education/feed/",
    "https://observer.ug/category/sports/feed/",
    "https://observer.ug/author/kateregga/feed/",
    "https://observer.ug/author/reporter/feed/",
    "https://observer.ug/author/urn/feed/",
    "https://observer.ug/author/serugo/feed/",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id    = "feeds"
    hosts = ["observer.ug"]
    allow = [
      "^/feed/$",
      "^/comments/feed/$",
      "^/category/news/feed/$",
      "^/category/business/feed/$",
      "^/category/technology/feed/$",
      "^/category/viewpoint/feed/$",
      "^/category/education/feed/$",
      "^/category/sports/feed/$",
      "^/author/kateregga/feed/$",
      "^/author/reporter/feed/$",
      "^/author/urn/feed/$",
      "^/author/serugo/feed/$",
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
    country  = "UG"
    city     = "Kampala"
    wikidata = "Q3894"
  }
}
