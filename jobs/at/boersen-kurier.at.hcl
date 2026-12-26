job "boersen-kurier.at" {
  enabled  = false
  schedule = "59 0 * * *"
  topics = [
    "business financing",
    "business information",
    "economy, business and finance",
    "stocks and securities",
  ]
  domains = ["www.boersen-kurier.at"]
  start_urls = [
    "https://www.boersen-kurier.at/",
    "https://www.boersen-kurier.at/home/feed",
    "https://www.boersen-kurier.at/abo/feed",
    "https://www.boersen-kurier.at/anzeige/feed",
    "https://www.boersen-kurier.at/kontakt/feed",
    "https://www.boersen-kurier.at/leserbrief/feed",
    "https://www.boersen-kurier.at/abo/probeabo/feed",
    "https://www.boersen-kurier.at/impressum/feed",
    "https://www.boersen-kurier.at/editorial/feed",
    "https://www.boersen-kurier.at/category/allgemein/feed",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id    = "feeds"
    hosts = ["www.boersen-kurier.at"]
    allow = [
      "^/home/feed$",
      "^/abo/feed$",
      "^/anzeige/feed$",
      "^/kontakt/feed$",
      "^/leserbrief/feed$",
      "^/abo/probeabo/feed$",
      "^/impressum/feed$",
      "^/editorial/feed$",
      "^/category/allgemein/feed$",
    ]
    content_types = ["xml"]
  }

  rule {
    id            = "articles"
    allow         = ["^/[a-z0-9-]+/[a-z0-9-]+/[a-z0-9-]+/?$"]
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
    country  = "AT"
    city     = "Vienna"
    wikidata = "Q1741"
  }
}
