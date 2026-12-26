job "calcalist.co.il" {
  enabled  = false
  schedule = "48 9 * * *"
  domains  = ["www.calcalist.co.il"]
  start_urls = [
    "http://www.calcalist.co.il/",
    "https://www.calcalist.co.il/allnews",
    "https://www.calcalist.co.il/buzz",
    "https://www.calcalist.co.il/market",
    "https://www.calcalist.co.il/calcalistech",
    "https://www.calcalist.co.il/style",
    "https://www.calcalist.co.il/supplement",
    "https://www.calcalist.co.il/conferences",
    "https://www.calcalist.co.il/podcast",
    "https://www.calcalist.co.il/tv",
    "https://www.calcalist.co.il/photo",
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
    country = "IL"
  }
}
