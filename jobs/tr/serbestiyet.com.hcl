job "serbestiyet.com" {
  enabled  = false
  schedule = "23 16 * * *"
  domains  = ["serbestiyet.com"]
  start_urls = [
    "https://serbestiyet.com/",
    "https://serbestiyet.com/feed/",
    "https://serbestiyet.com/comments/feed/",
    "https://serbestiyet.com/category/featured/feed/",
    "https://serbestiyet.com/author/cihann/feed/",
    "https://serbestiyet.com/author/afikri/feed/",
    "https://serbestiyet.com/category/haberler/feed/",
    "https://serbestiyet.com/author/gokhankorkmaz/feed/",
    "https://serbestiyet.com/author/yunuserdolen/feed/",
    "https://serbestiyet.com/author/vuslatk/feed/",
    "https://serbestiyet.com/author/suled/feed/",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id    = "feeds"
    hosts = ["serbestiyet.com"]
    allow = [
      "^/feed/$",
      "^/comments/feed/$",
      "^/category/featured/feed/$",
      "^/author/cihann/feed/$",
      "^/author/afikri/feed/$",
      "^/category/haberler/feed/$",
      "^/author/gokhankorkmaz/feed/$",
      "^/author/yunuserdolen/feed/$",
      "^/author/vuslatk/feed/$",
      "^/author/suled/feed/$",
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
    country = "TR"
  }
}
