job "togopresse.tg" {
  enabled  = false
  schedule = "54 23 * * *"
  domains  = ["togopresse.tg"]
  start_urls = [
    "https://togopresse.tg/",
    "https://togopresse.tg/feed/",
    "https://togopresse.tg/comments/feed/",
    "https://togopresse.tg/category/editorial/feed/",
    "https://togopresse.tg/category/politique/feed/",
    "https://togopresse.tg/category/sport/feed/",
    "https://togopresse.tg/category/economie/feed/",
    "https://togopresse.tg/category/sante/feed/",
    "https://togopresse.tg/category/culture/feed/",
    "https://togopresse.tg/category/justice/feed/",
    "https://togopresse.tg/category/environnement/feed/",
    "https://togopresse.tg/category/medias/feed/",
  ]

  rule {
    id    = "feeds"
    hosts = ["togopresse.tg"]
    allow = [
      "^/feed/$",
      "^/comments/feed/$",
      "^/category/editorial/feed/$",
      "^/category/politique/feed/$",
      "^/category/sport/feed/$",
      "^/category/economie/feed/$",
      "^/category/sante/feed/$",
      "^/category/culture/feed/$",
      "^/category/justice/feed/$",
      "^/category/environnement/feed/$",
      "^/category/medias/feed/$",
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
    country  = "TG"
    city     = "Lomé"
    wikidata = "Q3792"
  }
}
