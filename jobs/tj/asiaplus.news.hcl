job "asiaplus.news" {
  schedule   = "41 18 * * *"
  domains    = ["asiaplus.news"]
  start_urls = ["https://asiaplus.news/", "https://asiaplus.news/feed/"]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id            = "feeds"
    hosts         = ["asiaplus.news"]
    allow         = ["^/feed/$"]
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
    country = "TJ"
  }
}
