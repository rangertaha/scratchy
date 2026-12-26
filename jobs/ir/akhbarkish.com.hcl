job "akhbarkish.com" {
  enabled  = false
  schedule = "45 6 * * *"
  domains  = ["akhbarkish.com"]
  start_urls = [
    "https://akhbarkish.com/",
    "https://akhbarkish.com/feed/",
    "https://akhbarkish.com/comments/feed/",
    "https://akhbarkish.com/newspaper/feed/",
    "https://akhbarkish.com/category/social/feed/",
    "https://akhbarkish.com/category/news/feed/",
  ]

  rule {
    id    = "feeds"
    hosts = ["akhbarkish.com"]
    allow = [
      "^/feed/$",
      "^/comments/feed/$",
      "^/newspaper/feed/$",
      "^/category/social/feed/$",
      "^/category/news/feed/$",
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
    country  = "IR"
    city     = "Kish Island"
    wikidata = "Q221883"
  }
}
