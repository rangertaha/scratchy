job "alakhbar.press.ma" {
  enabled  = false
  schedule = "9 3 * * *"
  domains  = ["www.alakhbar.press.ma"]
  start_urls = [
    "https://www.alakhbar.press.ma/",
    "https://www.alakhbar.press.ma/feed",
    "https://www.alakhbar.press.ma/comments/feed",
    "https://www.alakhbar.press.ma/news/sports/feed",
    "https://www.alakhbar.press.ma/news/religions/feed",
    "https://www.alakhbar.press.ma/news/politique/feed",
    "https://www.alakhbar.press.ma/news/economie/feed",
    "https://www.alakhbar.press.ma/news/femmes/feed",
    "https://www.alakhbar.press.ma/news/opinions/feed",
    "https://www.alakhbar.press.ma/news/interview/feed",
  ]

  rule {
    id    = "feeds"
    hosts = ["www.alakhbar.press.ma"]
    allow = [
      "^/feed$",
      "^/comments/feed$",
      "^/news/sports/feed$",
      "^/news/religions/feed$",
      "^/news/politique/feed$",
      "^/news/economie/feed$",
      "^/news/femmes/feed$",
      "^/news/opinions/feed$",
      "^/news/interview/feed$",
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
    country = "MA"
  }
}
