job "profinance.ru" {
  title      = "Форекс на ProFinance.Ru. Курсы валют. Прогнозы валютного рынка."
  lang       = "ru"
  topics     = ["economy, business and finance"]
  domains    = ["profinance.ru"]
  start_urls = [
    "https://www.profinance.ru/",
    "https://www.profinance.ru/forex.xml",
    "https://www.profinance.ru/fond.xml",
    "https://www.profinance.ru/econom.xml",
  ]

  rule {
    id = "articles"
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

  rule {
    id            = "feeds"
    allow         = ["^/forex\\.xml$", "^/fond\\.xml$", "^/econom\\.xml$"]
    content_types = ["xml"]
  }

  # Any page is read, so only what states that it is an article is kept.
  extractor "article" {
    extends = "article"

    prop "type" {
      required = true
    }
  }

  settings {
    page_limit  = 40
    depth_limit = 2
    delay       = "2s"
    per_host    = 1
  }

  place {
    country = "RU"
  }
}
