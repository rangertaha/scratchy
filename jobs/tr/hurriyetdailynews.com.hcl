job "hurriyetdailynews.com" {
  enabled  = false
  schedule = "58 14 * * *"
  topics   = ["economy, business and finance"]
  domains  = ["www.hurriyetdailynews.com"]
  start_urls = [
    "https://www.hurriyetdailynews.com/",
    "https://www.hurriyetdailynews.com/turkiye/",
    "https://www.hurriyetdailynews.com/economy/",
    "https://www.hurriyetdailynews.com/opinion/",
    "https://www.hurriyetdailynews.com/world/",
    "https://www.hurriyetdailynews.com/artsandlife/",
    "https://www.hurriyetdailynews.com/sports/",
    "https://www.hurriyetdailynews.com/photo/",
    "https://www.hurriyetdailynews.com/turkey/",
    "https://www.hurriyetdailynews.com/video/",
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
    country = "TR"
  }
}
