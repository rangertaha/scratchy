job "menafn.com" {
  enabled  = false
  schedule = "31 6 * * *"
  domains  = ["menafn.com"]
  start_urls = [
    "https://menafn.com/",
    "https://menafn.com/arabic/",
    "https://menafn.com/Rss",
    "https://menafn.com/CurrencyConverter",
    "https://menafn.com/Historicalcurrency",
    "https://menafn.com/Bfglosa",
    "https://menafn.com/Events/Default",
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
    country = "JO"
  }
}
