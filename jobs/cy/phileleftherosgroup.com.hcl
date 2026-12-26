job "phileleftherosgroup.com" {
  enabled  = false
  schedule = "47 16 * * *"
  topics   = ["arts, culture, entertainment and media", "mass media"]
  domains  = ["phileleftherosgroup.com"]
  start_urls = [
    "https://phileleftherosgroup.com/",
    "https://phileleftherosgroup.com/feed/",
    "https://phileleftherosgroup.com/comments/feed/",
    "https://phileleftherosgroup.com/home/feed/",
    "https://phileleftherosgroup.com/el/feed/",
    "https://phileleftherosgroup.com/el/comments/feed/",
    "https://phileleftherosgroup.com/el/home/feed/",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id    = "feeds"
    hosts = ["phileleftherosgroup.com"]
    allow = [
      "^/feed/$",
      "^/comments/feed/$",
      "^/home/feed/$",
      "^/el/feed/$",
      "^/el/comments/feed/$",
      "^/el/home/feed/$",
    ]
    content_types = ["xml"]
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
    country = "CY"
  }
}
