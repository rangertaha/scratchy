job "nordsud.info" {
  enabled  = false
  schedule = "9 3 * * *"
  topics = [
    "arts, culture, entertainment and media",
    "economy, business and finance",
    "mass media",
    "news media",
    "society",
  ]
  domains = ["www.nordsud.info"]
  start_urls = [
    "https://www.nordsud.info/",
    "https://www.nordsud.info/feed/",
    "https://www.nordsud.info/feed/atom/",
    "https://www.nordsud.info/comments/feed/",
    "https://www.nordsud.info/category/rubriques/feed/",
    "https://www.nordsud.info/category/entreprises/feed/",
    "https://www.nordsud.info/category/terroirs/feed/",
    "https://www.nordsud.info/category/politique/feed/",
    "https://www.nordsud.info/category/economie/feed/",
    "https://www.nordsud.info/category/environnement/feed/",
    "https://www.nordsud.info/category/filieres/feed/",
    "https://www.nordsud.info/category/technologies/feed/",
    "https://www.nordsud.info/category/societe/feed/",
    "https://www.nordsud.info/category/innovation/feed/",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id    = "feeds"
    hosts = ["www.nordsud.info"]
    allow = [
      "^/feed/$",
      "^/feed/atom/$",
      "^/comments/feed/$",
      "^/category/rubriques/feed/$",
      "^/category/entreprises/feed/$",
      "^/category/terroirs/feed/$",
      "^/category/politique/feed/$",
      "^/category/economie/feed/$",
      "^/category/environnement/feed/$",
      "^/category/filieres/feed/$",
      "^/category/technologies/feed/$",
      "^/category/societe/feed/$",
      "^/category/innovation/feed/$",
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
    country  = "CI"
    city     = "Abidjan"
    wikidata = "Q1515"
  }
}
