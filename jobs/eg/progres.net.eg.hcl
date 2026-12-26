job "progres.net.eg" {
  enabled  = false
  schedule = "24 12 * * *"
  domains  = ["www.progres.net.eg"]
  start_urls = [
    "http://www.progres.net.eg/",
    "https://www.progres.net.eg/feed/",
    "https://www.progres.net.eg/comments/feed/",
    "https://www.progres.net.eg/home-1/feed/",
    "https://www.progres.net.eg/femme/feed/",
    "https://www.progres.net.eg/contact/feed/",
    "https://www.progres.net.eg/sports/feed/",
    "https://www.progres.net.eg/culture/feed/",
    "https://www.progres.net.eg/archeologie/feed/",
    "https://www.progres.net.eg/afficher/feed/",
    "https://www.progres.net.eg/business/feed/",
    "https://www.progres.net.eg/analyses/feed/",
    "https://www.progres.net.eg/argot/feed/",
    "https://www.progres.net.eg/economie/feed/",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id    = "feeds"
    hosts = ["www.progres.net.eg"]
    allow = [
      "^/feed/$",
      "^/comments/feed/$",
      "^/home\\-1/feed/$",
      "^/femme/feed/$",
      "^/contact/feed/$",
      "^/sports/feed/$",
      "^/culture/feed/$",
      "^/archeologie/feed/$",
      "^/afficher/feed/$",
      "^/business/feed/$",
      "^/analyses/feed/$",
      "^/argot/feed/$",
      "^/economie/feed/$",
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
    country  = "EG"
    city     = "Cairo"
    wikidata = "Q85"
  }
}
