job "araraddaily.com" {
  enabled    = false
  schedule   = "27 4 * * *"
  domains    = ["araraddaily.com"]
  start_urls = ["https://araraddaily.com/", "https://araraddaily.com/feed", "https://araraddaily.com/comments/feed"]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id            = "feeds"
    hosts         = ["araraddaily.com"]
    allow         = ["^/feed$", "^/comments/feed$"]
    content_types = ["xml"]
  }

  rule {
    id            = "articles"
    allow         = ["^/archives/\\d+/?$"]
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
    country  = "LB"
    city     = "Beirut"
    wikidata = "Q3820"
  }
}
