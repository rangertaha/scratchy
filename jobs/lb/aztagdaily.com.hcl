job "aztagdaily.com" {
  schedule   = "56 20 * * *"
  domains    = ["www.aztagdaily.com"]
  start_urls = ["http://www.aztagdaily.com/", "https://www.aztagdaily.com/feed"]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id            = "feeds"
    hosts         = ["www.aztagdaily.com"]
    allow         = ["^/feed$"]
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
