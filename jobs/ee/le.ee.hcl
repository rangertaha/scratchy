job "le.ee" {
  enabled  = false
  schedule = "57 4 * * *"
  domains  = ["online.le.ee"]
  start_urls = [
    "https://online.le.ee/",
    "https://online.le.ee/feed/",
    "https://online.le.ee/comments/feed/",
    "https://online.le.ee/kategooria/video/feed/",
    "https://online.le.ee/kategooria/sport/feed/",
    "https://online.le.ee/kategooria/arvamus/feed/",
    "https://online.le.ee/kategooria/haridus/feed/",
    "https://online.le.ee/kategooria/majandus/feed/",
    "https://online.le.ee/kategooria/fotogaleriid/feed/",
    "https://online.le.ee/kategooria/uudised/feed/",
    "https://online.le.ee/kategooria/kultuur/feed/",
    "https://online.le.ee/kategooria/nouanne/feed/",
    "https://online.le.ee/kategooria/keskkond/feed/",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id    = "feeds"
    hosts = ["online.le.ee"]
    allow = [
      "^/feed/$",
      "^/comments/feed/$",
      "^/kategooria/video/feed/$",
      "^/kategooria/sport/feed/$",
      "^/kategooria/arvamus/feed/$",
      "^/kategooria/haridus/feed/$",
      "^/kategooria/majandus/feed/$",
      "^/kategooria/fotogaleriid/feed/$",
      "^/kategooria/uudised/feed/$",
      "^/kategooria/kultuur/feed/$",
      "^/kategooria/nouanne/feed/$",
      "^/kategooria/keskkond/feed/$",
    ]
    content_types = ["xml"]
  }

  rule {
    id            = "articles"
    allow         = ["^/\\d+/\\d+/\\d+/[a-z0-9-]+/?$"]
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
    country  = "EE"
    city     = "Haapsalu"
    wikidata = "Q191106"
  }
}
