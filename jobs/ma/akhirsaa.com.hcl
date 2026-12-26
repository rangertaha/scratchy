job "akhirsaa.com" {
  enabled  = false
  schedule = "16 5 * * *"
  domains  = ["www.akhirsaa.com"]
  start_urls = [
    "https://www.akhirsaa.com/",
    "https://www.akhirsaa.com/feed/",
    "https://www.akhirsaa.com/comments/feed/",
    "https://www.akhirsaa.com/category/sport/feed/",
    "https://www.akhirsaa.com/category/panorama/feed/",
    "https://www.akhirsaa.com/category/news/feed/",
    "https://www.akhirsaa.com/category/miscellaneous/feed/",
    "https://www.akhirsaa.com/category/newsletter/feed/",
  ]

  rule {
    id    = "feeds"
    hosts = ["www.akhirsaa.com"]
    allow = [
      "^/feed/$",
      "^/comments/feed/$",
      "^/category/sport/feed/$",
      "^/category/panorama/feed/$",
      "^/category/news/feed/$",
      "^/category/miscellaneous/feed/$",
      "^/category/newsletter/feed/$",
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
