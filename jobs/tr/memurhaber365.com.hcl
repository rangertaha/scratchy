job "memurhaber365.com" {
  enabled  = false
  schedule = "23 4 * * *"
  domains  = ["www.memurhaber365.com"]
  start_urls = [
    "https://www.memurhaber365.com/",
    "https://www.memurhaber365.com/feed/",
    "https://www.memurhaber365.com/magazin/feed/",
    "https://www.memurhaber365.com/egitim/feed/",
    "https://www.memurhaber365.com/ekonomi/feed/",
    "https://www.memurhaber365.com/saglik/feed/",
    "https://www.memurhaber365.com/politika/feed/",
    "https://www.memurhaber365.com/spor/feed/",
    "https://www.memurhaber365.com/yasam/feed/",
    "https://www.memurhaber365.com/dunya/feed/",
    "https://www.memurhaber365.com/teknoloji/feed/",
    "https://www.memurhaber365.com/asayis/feed/",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id    = "feeds"
    hosts = ["www.memurhaber365.com"]
    allow = [
      "^/feed/$",
      "^/magazin/feed/$",
      "^/egitim/feed/$",
      "^/ekonomi/feed/$",
      "^/saglik/feed/$",
      "^/politika/feed/$",
      "^/spor/feed/$",
      "^/yasam/feed/$",
      "^/dunya/feed/$",
      "^/teknoloji/feed/$",
      "^/asayis/feed/$",
    ]
    content_types = ["xml"]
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
