job "cryptohindinews.in" {
  title      = "Crypto Hindi News"
  lang       = "hi"
  topics     = ["economy, business and finance"]
  domains    = ["cryptohindinews.in"]
  start_urls = [
    "https://cryptohindinews.in/",
    "https://cryptohindinews.in/hindi-news-rssfeed",
    "https://cryptohindinews.in/press-release-rssfeed",
    "https://cryptohindinews.in/price-prediction-rssfeed",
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
    allow         = ["^/hindi-news-rssfeed$", "^/press-release-rssfeed$", "^/price-prediction-rssfeed$"]
    content_types = ["xml"]
  }

  # Its articles don't state a type. They have a date, which other pages lack.
  extractor "article" {
    extends = "article"

    prop "published" {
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
    country = "IN"
  }
}
