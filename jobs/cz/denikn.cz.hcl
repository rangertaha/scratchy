job "denikn.cz" {
  schedule = "30 19 * * *"
  domains  = ["denikn.cz"]
  start_urls = [
    "https://denikn.cz/",
    "https://denikn.cz/feed/",
    "https://denikn.cz/cesko/feed/",
    "https://denikn.cz/tag/investigativa/feed/",
    "https://denikn.cz/tag/rozhovory/feed/",
    "https://denikn.cz/tag/publicistika/feed/",
    "https://denikn.cz/tag/potetovanaduse/feed/",
    "https://denikn.cz/tag/romancovaspol/feed/",
    "https://denikn.cz/tag/vrtetipsem/feed/",
    "https://denikn.cz/podcasty/feed/",
    "https://denikn.cz/svet/feed/",
    "https://denikn.cz/tag/usa/feed/",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id    = "feeds"
    hosts = ["denikn.cz"]
    allow = [
      "^/feed/$",
      "^/cesko/feed/$",
      "^/tag/investigativa/feed/$",
      "^/tag/rozhovory/feed/$",
      "^/tag/publicistika/feed/$",
      "^/tag/potetovanaduse/feed/$",
      "^/tag/romancovaspol/feed/$",
      "^/tag/vrtetipsem/feed/$",
      "^/podcasty/feed/$",
      "^/svet/feed/$",
      "^/tag/usa/feed/$",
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
    country  = "CZ"
    city     = "Prague"
    wikidata = "Q1085"
  }
}
