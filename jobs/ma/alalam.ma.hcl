job "alalam.ma" {
  enabled  = false
  schedule = "5 22 * * *"
  domains  = ["www.alalam.ma"]
  start_urls = [
    "http://www.alalam.ma/",
    "https://www.alalam.ma/xml/syndication.rss",
    "https://www.alalam.ma/xml/atom.xml",
  ]

  rule {
    id            = "feeds"
    hosts         = ["www.alalam.ma"]
    allow         = ["^/xml/syndication\\.rss$", "^/xml/atom\\.xml$"]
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
    country = "MA"
  }
}
