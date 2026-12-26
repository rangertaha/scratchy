job "magazynkaszuby.pl" {
  enabled  = false
  schedule = "22 9 * * *"
  domains  = ["magazynkaszuby.pl"]
  start_urls = [
    "https://magazynkaszuby.pl/",
    "https://magazynkaszuby.pl/feed/",
    "https://magazynkaszuby.pl/comments/feed/",
    "https://magazynkaszuby.pl/kategoria/rozmaitosci/feed/",
    "https://magazynkaszuby.pl/rodzaj/zabytki/feed/",
    "https://magazynkaszuby.pl/kategoria/aktualnosci/feed/",
    "https://magazynkaszuby.pl/rodzaj/muzea/feed/",
    "https://magazynkaszuby.pl/kategoria/przyroda/feed/",
    "https://magazynkaszuby.pl/kategoria/aktywnie/feed/",
    "https://magazynkaszuby.pl/author/red/feed/",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id    = "feeds"
    hosts = ["magazynkaszuby.pl"]
    allow = [
      "^/feed/$",
      "^/comments/feed/$",
      "^/kategoria/rozmaitosci/feed/$",
      "^/rodzaj/zabytki/feed/$",
      "^/kategoria/aktualnosci/feed/$",
      "^/rodzaj/muzea/feed/$",
      "^/kategoria/przyroda/feed/$",
      "^/kategoria/aktywnie/feed/$",
      "^/author/red/feed/$",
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
    country  = "PL"
    city     = "Q640355"
    wikidata = "Q640355"
  }
}
