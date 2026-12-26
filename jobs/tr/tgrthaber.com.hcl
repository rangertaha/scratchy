job "tgrthaber.com" {
  enabled  = false
  schedule = "20 8 * * *"
  domains  = ["www.tgrthaber.com"]
  start_urls = [
    "https://www.tgrthaber.com/",
    "https://www.tgrthaber.com/rss/manset",
    "https://www.tgrthaber.com/rss/yasam",
    "https://www.tgrthaber.com/rss/magazin",
    "https://www.tgrthaber.com/rss/gundem",
    "https://www.tgrthaber.com/rss/ekonomi",
    "https://www.tgrthaber.com/rss/dunya",
    "https://www.tgrthaber.com/rss/spor",
    "https://www.tgrthaber.com/rss/aktuel",
    "https://www.tgrthaber.com/rss/politika",
    "https://www.tgrthaber.com/rss/teknoloji",
    "https://www.tgrthaber.com/rss/saglik",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id    = "feeds"
    hosts = ["www.tgrthaber.com"]
    allow = [
      "^/rss/manset$",
      "^/rss/yasam$",
      "^/rss/magazin$",
      "^/rss/gundem$",
      "^/rss/ekonomi$",
      "^/rss/dunya$",
      "^/rss/spor$",
      "^/rss/aktuel$",
      "^/rss/politika$",
      "^/rss/teknoloji$",
      "^/rss/saglik$",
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
    country = "TR"
  }
}
