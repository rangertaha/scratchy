job "alfajr-news.net" {
  enabled  = false
  schedule = "22 10 * * *"
  domains  = ["www.alfajr-news.net"]
  start_urls = [
    "https://www.alfajr-news.net/",
    "https://www.alfajr-news.net/module/sport",
    "https://www.alfajr-news.net/module/health",
    "https://www.alfajr-news.net/module/panorama",
    "https://www.alfajr-news.net/module/selected",
    "https://www.alfajr-news.net/module/gallery",
    "https://www.alfajr-news.net/module/video",
    "https://www.alfajr-news.net/module/social",
    "https://www.alfajr-news.net/module/Misc",
    "https://www.alfajr-news.net/module/arts",
    "https://www.alfajr-news.net/module/culture",
  ]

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
    country = "AE"
  }
}
