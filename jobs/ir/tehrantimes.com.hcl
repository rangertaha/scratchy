job "tehrantimes.com" {
  enabled  = false
  schedule = "37 1 * * *"
  topics   = ["war"]
  domains  = ["www.tehrantimes.com"]
  start_urls = [
    "https://www.tehrantimes.com/",
    "https://www.tehrantimes.com/subscription",
    "https://www.tehrantimes.com/service/society",
    "https://www.tehrantimes.com/service/economy",
    "https://www.tehrantimes.com/service/politics",
    "https://www.tehrantimes.com/service/sports",
    "https://www.tehrantimes.com/service/culture",
    "https://www.tehrantimes.com/service/international",
    "https://www.tehrantimes.com/service/multimedia",
    "https://www.tehrantimes.com/service/Tourism",
    "https://www.tehrantimes.com/search",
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
    country = "IR"
  }
}
