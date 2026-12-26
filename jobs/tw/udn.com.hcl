job "udn.com" {
  enabled  = false
  schedule = "5 6 * * *"
  domains  = ["money.udn.com"]
  start_urls = [
    "http://money.udn.com/",
    "https://money.udn.com/money/index",
    "https://money.udn.com/industry/index",
    "https://money.udn.com/money/myedn",
    "https://money.udn.com/money/vipindex",
    "https://money.udn.com/money/vipbloomberg",
    "https://money.udn.com/about/",
    "https://money.udn.com/forum/",
    "https://money.udn.com/money/stock/",
    "https://money.udn.com/money/stock",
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
    country  = "TW"
    city     = "Taiwan"
    wikidata = "Q865"
  }
}
