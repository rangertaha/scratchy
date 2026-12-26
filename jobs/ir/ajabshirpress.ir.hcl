job "ajabshirpress.ir" {
  enabled  = false
  schedule = "34 7 * * *"
  domains  = ["ajabshirpress.ir"]
  start_urls = [
    "http://ajabshirpress.ir/",
    "http://ajabshirpress.ir/category/news/feed/",
    "http://ajabshirpress.ir/category/tabriz/feed/",
    "http://ajabshirpress.ir/category/tehran/feed/",
    "http://ajabshirpress.ir/cunect/feed/",
  ]

  rule {
    id            = "feeds"
    hosts         = ["ajabshirpress.ir"]
    allow         = ["^/category/news/feed/$", "^/category/tabriz/feed/$", "^/category/tehran/feed/$", "^/cunect/feed/$"]
    content_types = ["xml"]
  }

  rule {
    id    = "articles"
    allow = ["^/"]
    deny = [
      "^/(author|authors|people|staff|profile|profiles|journalist|journalists|reporter|reporters|columnist|columnists|team|autor|autora|autores|auteur|auteurs|autore|autori|autoren|yazar|yazarlar|penulis|skribent|forfatter)/[^/?#]+/?$",
    ]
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
    country  = "IR"
    city     = "Tabriz"
    wikidata = "Q80053"
  }
}
