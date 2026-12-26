job "irstar.kz" {
  enabled  = false
  schedule = "51 3 * * *"
  domains  = ["irstar.kz"]
  start_urls = [
    "http://irstar.kz/",
    "https://irstar.kz/feed/",
    "https://irstar.kz/comments/feed/",
    "https://irstar.kz/category/obshestvo/feed/",
    "https://irstar.kz/category/culture/feed/",
    "https://irstar.kz/category/pravoporyadok/feed/",
    "https://irstar.kz/category/sport/feed/",
    "https://irstar.kz/category/reklama/feed/",
    "https://irstar.kz/category/uncategorized/feed/",
    "https://irstar.kz/category/zkh/feed/",
    "https://irstar.kz/category/zdravohranenie/feed/",
    "https://irstar.kz/category/obrazovanie/feed/",
    "https://irstar.kz/category/lichnost/feed/",
  ]

  rule {
    id    = "feeds"
    hosts = ["irstar.kz"]
    allow = [
      "^/feed/$",
      "^/comments/feed/$",
      "^/category/obshestvo/feed/$",
      "^/category/culture/feed/$",
      "^/category/pravoporyadok/feed/$",
      "^/category/sport/feed/$",
      "^/category/reklama/feed/$",
      "^/category/uncategorized/feed/$",
      "^/category/zkh/feed/$",
      "^/category/zdravohranenie/feed/$",
      "^/category/obrazovanie/feed/$",
      "^/category/lichnost/feed/$",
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
    country  = "KZ"
    city     = "Pavlodar"
    wikidata = "Q486282"
  }
}
