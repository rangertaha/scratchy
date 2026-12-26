job "islaminfo.org" {
  enabled  = false
  schedule = "9 22 * * *"
  topics   = ["religion"]
  domains  = ["islaminfo.org"]
  start_urls = [
    "https://islaminfo.org/",
    "https://islaminfo.org/feed/",
    "https://islaminfo.org/comments/feed/",
    "https://islaminfo.org/category/reportages/feed/",
    "https://islaminfo.org/category/education/feed/",
    "https://islaminfo.org/category/chronique/feed/",
    "https://islaminfo.org/category/international/feed/",
    "https://islaminfo.org/category/necrologie/feed/",
    "https://islaminfo.org/category/temoignage/feed/",
    "https://islaminfo.org/category/communique/feed/",
  ]

  rule {
    id    = "feeds"
    hosts = ["islaminfo.org"]
    allow = [
      "^/feed/$",
      "^/comments/feed/$",
      "^/category/reportages/feed/$",
      "^/category/education/feed/$",
      "^/category/chronique/feed/$",
      "^/category/international/feed/$",
      "^/category/necrologie/feed/$",
      "^/category/temoignage/feed/$",
      "^/category/communique/feed/$",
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
    country  = "CI"
    city     = "Abidjan"
    wikidata = "Q1515"
  }
}
