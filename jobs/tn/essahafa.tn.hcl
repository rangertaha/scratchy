job "essahafa.tn" {
  enabled  = false
  schedule = "17 1 * * *"
  domains  = ["www.essahafa.tn"]
  start_urls = [
    "http://www.essahafa.tn/",
    "https://www.essahafa.tn/feed/",
    "https://www.essahafa.tn/comments/feed/",
    "https://www.essahafa.tn/tag/video/feed/",
    "https://www.essahafa.tn/author/belhassen/feed/",
    "https://www.essahafa.tn/author/redacinternet/feed/",
    "https://www.essahafa.tn/category/uncategorized/feed/",
  ]

  rule {
    id    = "feeds"
    hosts = ["www.essahafa.tn"]
    allow = [
      "^/feed/$",
      "^/comments/feed/$",
      "^/tag/video/feed/$",
      "^/author/belhassen/feed/$",
      "^/author/redacinternet/feed/$",
      "^/category/uncategorized/feed/$",
    ]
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
    country = "TN"
  }
}
