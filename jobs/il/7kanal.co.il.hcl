job "7kanal.co.il" {
  enabled    = false
  schedule   = "19 2 * * *"
  domains    = ["www.7kanal.co.il"]
  start_urls = ["https://www.7kanal.co.il/", "https://www.7kanal.co.il/Rss.aspx?act=.1"]

  rule {
    id            = "feeds"
    hosts         = ["www.7kanal.co.il"]
    allow         = ["^/Rss\\.aspx\\?act=\\.1$"]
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
    country = "IL"
  }
}
