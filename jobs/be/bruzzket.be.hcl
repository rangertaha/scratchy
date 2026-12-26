job "bruzzket.be" {
  enabled  = false
  schedule = "46 4 * * *"
  topics   = ["court", "crime, law and justice", "judiciary", "sentencing (criminal)", "trial (court)"]
  domains  = ["www.bruzzket.be"]
  start_urls = [
    "https://www.bruzzket.be/",
    "https://www.bruzzket.be/rss.xml",
    "https://www.bruzzket.be/dossier/1756/rss.xml",
    "https://www.bruzzket.be/dossier/1994/rss.xml",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id            = "feeds"
    hosts         = ["www.bruzzket.be"]
    allow         = ["^/rss\\.xml$", "^/dossier/1756/rss\\.xml$", "^/dossier/1994/rss\\.xml$"]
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
    country  = "BE"
    city     = "Brussels-Capital Region"
    wikidata = "Q240"
  }
}
