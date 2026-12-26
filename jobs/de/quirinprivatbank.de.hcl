job "quirinprivatbank.de" {
  title      = "Geld klug anlegen. Besser Leben."
  lang       = "de"
  topics     = ["economy, business and finance"]
  domains    = ["quirinprivatbank.de"]
  start_urls = [
    "https://www.quirinprivatbank.de/",
    "https://www.quirinprivatbank.de/anlegerwissen/news/rss.xml",
    "https://www.quirinprivatbank.de/anlegerwissen/podcast/rss.xml",
    "https://www.quirinprivatbank.de/anlegerwissen/events/rss.xml",
  ]

  rule {
    id = "articles"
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

  rule {
    id            = "feeds"
    allow         = ["^/anlegerwissen/news/rss\\.xml$", "^/anlegerwissen/podcast/rss\\.xml$", "^/anlegerwissen/events/rss\\.xml$"]
    content_types = ["xml"]
  }

  # Any page is read, so only what states that it is an article is kept.
  extractor "article" {
    extends = "article"

    prop "type" {
      required = true
    }
  }

  settings {
    page_limit  = 40
    depth_limit = 2
    delay       = "2s"
    per_host    = 1
  }

  place {
    country = "DE"
  }
}
