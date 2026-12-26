job "7iber.com" {
  enabled  = false
  schedule = "49 2 * * *"
  domains  = ["www.7iber.com"]
  start_urls = [
    "https://www.7iber.com/",
    "https://www.7iber.com/feed/",
    "https://www.7iber.com/author/lubnaabuserhan/feed/",
    "https://www.7iber.com/author/hamsasad/feed/",
    "https://www.7iber.com/author/banasalameh/feed/",
    "https://www.7iber.com/video/?feed=rss2",
  ]

  rule {
    id    = "feeds"
    hosts = ["www.7iber.com"]
    allow = [
      "^/feed/$",
      "^/author/lubnaabuserhan/feed/$",
      "^/author/hamsasad/feed/$",
      "^/author/banasalameh/feed/$",
      "^/video/\\?feed=rss2$",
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
    country = "JO"
  }
}
