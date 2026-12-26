job "wantokniuspepa.com" {
  enabled  = false
  schedule = "7 7 * * *"
  domains  = ["wantokniuspepa.com"]
  start_urls = [
    "http://wantokniuspepa.com/",
    "https://wantokniuspepa.com/index.php?format=feed&type=rss",
    "https://wantokniuspepa.com/index.php?format=feed&type=atom",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id            = "feeds"
    hosts         = ["wantokniuspepa.com"]
    allow         = ["^/index\\.php\\?format=feed\\&type=rss$", "^/index\\.php\\?format=feed\\&type=atom$"]
    content_types = ["xml"]
  }

  rule {
    id            = "articles"
    allow         = ["^/index\\.php/[a-z0-9-]+/[a-z0-9-]+/?$"]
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
    country  = "PG"
    city     = "Wewak"
    wikidata = "Q1017763"
  }
}
