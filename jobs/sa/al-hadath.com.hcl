job "al-hadath.com" {
  enabled  = false
  schedule = "47 13 * * *"
  domains  = ["www.al-hadath.com"]
  start_urls = [
    "http://www.al-hadath.com/",
    "https://www.al-hadath.com/category/articles",
    "https://www.al-hadath.com/category/multimedia",
    "https://www.al-hadath.com/category/rides",
    "https://www.al-hadath.com/category/economy",
    "https://www.al-hadath.com/category/jobs",
    "https://www.al-hadath.com/about",
    "https://www.al-hadath.com/contact",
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
    country = "SA"
  }
}
