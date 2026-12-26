job "khovar.tj" {
  enabled  = false
  schedule = "33 22 * * *"
  domains  = ["khovar.tj"]
  start_urls = [
    "http://khovar.tj/",
    "https://khovar.tj/feed/",
    "https://khovar.tj/comments/feed/",
    "https://khovar.tj/sample-home-page/feed/",
    "https://khovar.tj/category/sanoat/feed/",
    "https://khovar.tj/category/president/feed/",
    "https://khovar.tj/category/parlament/feed/",
    "https://khovar.tj/category/pojtaht/feed/",
    "https://khovar.tj/category/security/feed/",
    "https://khovar.tj/category/economic/feed/",
    "https://khovar.tj/category/society/feed/",
    "https://khovar.tj/category/education/feed/",
    "https://khovar.tj/rus/feed/",
    "https://khovar.tj/rus/comments/feed/",
    "https://khovar.tj/rus/sample-home-page/feed/",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id    = "feeds"
    hosts = ["khovar.tj"]
    allow = [
      "^/feed/$",
      "^/comments/feed/$",
      "^/sample\\-home\\-page/feed/$",
      "^/category/sanoat/feed/$",
      "^/category/president/feed/$",
      "^/category/parlament/feed/$",
      "^/category/pojtaht/feed/$",
      "^/category/security/feed/$",
      "^/category/economic/feed/$",
      "^/category/society/feed/$",
      "^/category/education/feed/$",
      "^/rus/feed/$",
      "^/rus/comments/feed/$",
      "^/rus/sample\\-home\\-page/feed/$",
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
    country = "TJ"
  }
}
