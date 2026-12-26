job "pichilemunews.cl" {
  enabled  = false
  schedule = "29 19 * * *"
  domains  = ["www.pichilemunews.cl"]
  start_urls = [
    "http://www.pichilemunews.cl/",
    "https://www.pichilemunews.cl/feed/",
    "https://www.pichilemunews.cl/category/pichilemu/feed/",
    "https://www.pichilemunews.cl/category/chile/feed/",
    "https://www.pichilemunews.cl/category/internacional/feed/",
    "https://www.pichilemunews.cl/category/reportajes/feed/",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id    = "feeds"
    hosts = ["www.pichilemunews.cl"]
    allow = [
      "^/feed/$",
      "^/category/pichilemu/feed/$",
      "^/category/chile/feed/$",
      "^/category/internacional/feed/$",
      "^/category/reportajes/feed/$",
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
    country  = "CL"
    city     = "Pichilemu"
    wikidata = "Q25304"
  }
}
