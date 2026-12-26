job "irates.am" {
  enabled    = false
  schedule   = "0 11 * * *"
  domains    = ["www.irates.am"]
  start_urls = ["https://www.irates.am/", "https://www.irates.am/rss.php?rsslang=1"]

  rule {
    id            = "feeds"
    hosts         = ["www.irates.am"]
    allow         = ["^/rss\\.php\\?rsslang=1$"]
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
    country  = "AM"
    city     = "Yerevan"
    wikidata = "Q1953"
  }
}
