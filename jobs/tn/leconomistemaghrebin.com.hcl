job "leconomistemaghrebin.com" {
  enabled  = false
  schedule = "9 19 * * *"
  topics   = ["economy, business and finance"]
  domains  = ["www.leconomistemaghrebin.com"]
  start_urls = [
    "https://www.leconomistemaghrebin.com/",
    "https://www.leconomistemaghrebin.com/feed/",
    "https://www.leconomistemaghrebin.com/comments/feed/",
    "https://www.leconomistemaghrebin.com/category/afrique/feed/",
    "https://www.leconomistemaghrebin.com/category/monde/feed/",
    "https://www.leconomistemaghrebin.com/category/economie/feed/",
    "https://www.leconomistemaghrebin.com/category/culture/feed/",
    "https://www.leconomistemaghrebin.com/category/idees/feed/",
    "https://www.leconomistemaghrebin.com/category/entreprise/feed/",
    "https://www.leconomistemaghrebin.com/category/maghreb/feed/",
    "https://www.leconomistemaghrebin.com/category/nation/feed/",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id    = "feeds"
    hosts = ["www.leconomistemaghrebin.com"]
    allow = [
      "^/feed/$",
      "^/comments/feed/$",
      "^/category/afrique/feed/$",
      "^/category/monde/feed/$",
      "^/category/economie/feed/$",
      "^/category/culture/feed/$",
      "^/category/idees/feed/$",
      "^/category/entreprise/feed/$",
      "^/category/maghreb/feed/$",
      "^/category/nation/feed/$",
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
    country = "TN"
  }
}
