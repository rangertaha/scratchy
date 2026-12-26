job "lnt.ma" {
  enabled  = false
  schedule = "14 2 * * *"
  topics   = ["arts, culture, entertainment and media", "economy, business and finance"]
  domains  = ["lnt.ma"]
  start_urls = [
    "https://lnt.ma/",
    "https://lnt.ma/categorie/national/feed/",
    "https://lnt.ma/categorie/edito/feed/",
    "https://lnt.ma/categorie/tech/feed/",
    "https://lnt.ma/author/al/feed/",
    "https://lnt.ma/author/hassanzaatit/feed/",
    "https://lnt.ma/author/ayaelkhyat/feed/",
    "https://lnt.ma/author/sb/feed/",
    "https://lnt.ma/categorie/societe/feed/",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id    = "feeds"
    hosts = ["lnt.ma"]
    allow = [
      "^/categorie/national/feed/$",
      "^/categorie/edito/feed/$",
      "^/categorie/tech/feed/$",
      "^/author/al/feed/$",
      "^/author/hassanzaatit/feed/$",
      "^/author/ayaelkhyat/feed/$",
      "^/author/sb/feed/$",
      "^/categorie/societe/feed/$",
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
    country = "MA"
  }
}
