job "el-massa.com" {
  schedule = "8 16 * * *"
  domains  = ["www.el-massa.com"]
  start_urls = [
    "http://www.el-massa.com/",
    "https://www.el-massa.com/dz/?format=feed&type=rss",
    "https://www.el-massa.com/dz/?format=feed&type=atom",
  ]

  rule {
    id            = "feeds"
    hosts         = ["www.el-massa.com"]
    allow         = ["^/dz/\\?format=feed\\&type=rss$", "^/dz/\\?format=feed\\&type=atom$"]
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
    country = "DZ"
  }
}
