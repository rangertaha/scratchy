job "ennaharonline.com" {
  enabled  = false
  schedule = "41 23 * * *"
  domains  = ["www.ennaharonline.com"]
  start_urls = [
    "https://www.ennaharonline.com/",
    "https://www.ennaharonline.com/live",
    "https://www.ennaharonline.com/newspaper/",
    "https://www.ennaharonline.com/apps/",
    "https://www.ennaharonline.com/ads",
    "https://www.ennaharonline.com/feed",
    "https://www.ennaharonline.com/national/",
    "https://www.ennaharonline.com/algeria/",
    "https://www.ennaharonline.com/sport/",
    "https://www.ennaharonline.com/world/",
    "https://www.ennaharonline.com/culture/",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id            = "articles"
    allow         = ["^/[a-z0-9-]+/?$"]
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
