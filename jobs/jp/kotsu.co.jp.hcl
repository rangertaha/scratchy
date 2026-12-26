job "kotsu.co.jp" {
  enabled  = false
  schedule = "29 1 * * *"
  domains  = ["www.kotsu.co.jp"]
  start_urls = [
    "https://www.kotsu.co.jp/",
    "https://www.kotsu.co.jp/products/",
    "https://www.kotsu.co.jp/service/",
    "https://www.kotsu.co.jp/service/business/",
    "https://www.kotsu.co.jp/service/print/",
    "https://www.kotsu.co.jp/service/license/",
    "https://www.kotsu.co.jp/company/",
    "https://www.kotsu.co.jp/company/about/",
    "https://www.kotsu.co.jp/company/principles/",
    "https://www.kotsu.co.jp/company/chart/",
    "https://www.kotsu.co.jp/company/officer/",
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
    country  = "JP"
    city     = "Chiyoda"
    wikidata = "Q214051"
  }
}
