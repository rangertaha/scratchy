job "annasronline.com" {
  enabled  = false
  schedule = "30 9 * * *"
  domains  = ["www.annasronline.com"]
  start_urls = [
    "https://www.annasronline.com/",
    "https://www.annasronline.com/?format=feed&type=rss",
    "https://www.annasronline.com/?format=feed&type=atom",
  ]

  rule {
    id            = "feeds"
    hosts         = ["www.annasronline.com"]
    allow         = ["^/\\?format=feed\\&type=rss$", "^/\\?format=feed\\&type=atom$"]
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
