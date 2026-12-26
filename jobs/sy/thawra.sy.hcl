job "thawra.sy" {
  enabled  = false
  schedule = "26 5 * * *"
  topics   = ["arts, culture, entertainment and media", "mass media", "newspaper"]
  domains  = ["thawra.sy"]
  start_urls = [
    "http://thawra.sy/",
    "https://thawra.sy/feed/",
    "https://thawra.sy/comments/feed/",
    "https://thawra.sy/report/?feed=rss2",
    "https://thawra.sy/opinion/?feed=rss2",
    "https://thawra.sy/global/?feed=rss2",
    "https://thawra.sy/decrees/?feed=rss2",
    "https://thawra.sy/caricature/?feed=rss2",
    "https://thawra.sy/local/?feed=rss2",
  ]

  rule {
    id    = "feeds"
    hosts = ["thawra.sy"]
    allow = [
      "^/feed/$",
      "^/comments/feed/$",
      "^/report/\\?feed=rss2$",
      "^/opinion/\\?feed=rss2$",
      "^/global/\\?feed=rss2$",
      "^/decrees/\\?feed=rss2$",
      "^/caricature/\\?feed=rss2$",
      "^/local/\\?feed=rss2$",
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
    country = "SY"
  }
}
