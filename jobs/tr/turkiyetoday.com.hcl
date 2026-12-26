job "turkiyetoday.com" {
  enabled  = false
  schedule = "18 17 * * *"
  domains  = ["www.turkiyetoday.com"]
  start_urls = [
    "https://www.turkiyetoday.com/",
    "https://www.turkiyetoday.com/latest",
    "https://www.turkiyetoday.com/columnists",
    "https://www.turkiyetoday.com/featured",
    "https://www.turkiyetoday.com/nation",
    "https://www.turkiyetoday.com/nation/politics",
    "https://www.turkiyetoday.com/nation/defense",
    "https://www.turkiyetoday.com/nation/diplomacy",
    "https://www.turkiyetoday.com/nation/diaspora",
    "https://www.turkiyetoday.com/nation/minorities",
    "https://www.turkiyetoday.com/region",
  ]

  rule {
    id    = "start"
    allow = ["^/$", "^/columnists$", "^/featured$", "^/latest$", "^/nation$", "^/region$"]
  }

  rule {
    id            = "articles"
    allow         = ["^/[a-z0-9-]+/[a-z0-9-]+/?$"]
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
    country = "TR"
  }
}
