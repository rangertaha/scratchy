job "lematinal.bj" {
  enabled  = false
  schedule = "46 19 * * *"
  topics = [
    "court",
    "crime, law and justice",
    "demographic group",
    "judiciary",
    "men",
    "prison",
    "sentencing (criminal)",
    "society",
    "trial (court)",
  ]
  domains = ["lematinal.bj"]
  start_urls = [
    "https://lematinal.bj/",
    "https://lematinal.bj/feed/",
    "https://lematinal.bj/comments/feed/",
    "https://lematinal.bj/kiosque/feed/",
    "https://lematinal.bj/category/societe/feed/",
    "https://lematinal.bj/category/politique/feed/",
    "https://lematinal.bj/category/sports/feed/",
    "https://lematinal.bj/category/culture/feed/",
    "https://lematinal.bj/category/sante/feed/",
    "https://lematinal.bj/category/economie/feed/",
    "https://lematinal.bj/category/inter/feed/",
  ]

  rule {
    id    = "feeds"
    hosts = ["lematinal.bj"]
    allow = [
      "^/feed/$",
      "^/comments/feed/$",
      "^/kiosque/feed/$",
      "^/category/societe/feed/$",
      "^/category/politique/feed/$",
      "^/category/sports/feed/$",
      "^/category/culture/feed/$",
      "^/category/sante/feed/$",
      "^/category/economie/feed/$",
      "^/category/inter/feed/$",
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
    country  = "BJ"
    city     = "Cotonou"
    wikidata = "Q43595"
  }
}
