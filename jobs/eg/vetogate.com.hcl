job "vetogate.com" {
  enabled    = false
  schedule   = "3 23 * * *"
  topics     = ["government", "legislative body", "lower house (legislature)", "politics and government"]
  domains    = ["www.vetogate.com"]
  start_urls = ["https://www.vetogate.com/", "https://www.vetogate.com/rss.aspx"]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id            = "feeds"
    hosts         = ["www.vetogate.com"]
    allow         = ["^/rss\\.aspx$"]
    content_types = ["xml"]
  }

  rule {
    id            = "articles"
    allow         = ["^/\\d+/?$"]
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
    country = "EG"
  }
}
