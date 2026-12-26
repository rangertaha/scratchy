job "politico.eu" {
  enabled  = false
  schedule = "13 3 * * *"
  topics   = ["economy, business and finance", "politics and government", "products and services"]
  domains  = ["www.politico.eu"]
  start_urls = [
    "https://www.politico.eu/",
    "https://www.politico.eu/feed/",
    "https://www.politico.eu/section/mobility/feed/",
    "https://www.politico.eu/section/energy/feed/",
    "https://www.politico.eu/section/agriculture/feed/",
    "https://www.politico.eu/section/sustainability/feed/",
    "https://www.politico.eu/section/cybersecurity/feed/",
    "https://www.politico.eu/section/competition/feed/",
    "https://www.politico.eu/section/trade/feed/",
    "https://www.politico.eu/section/technology/feed/",
    "https://www.politico.eu/section/defense/feed/",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id    = "feeds"
    hosts = ["www.politico.eu"]
    allow = [
      "^/feed/$",
      "^/section/mobility/feed/$",
      "^/section/energy/feed/$",
      "^/section/agriculture/feed/$",
      "^/section/sustainability/feed/$",
      "^/section/cybersecurity/feed/$",
      "^/section/competition/feed/$",
      "^/section/trade/feed/$",
      "^/section/technology/feed/$",
      "^/section/defense/feed/$",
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
    country  = "BE"
    city     = "Brussels"
    wikidata = "Q239"
  }
}
