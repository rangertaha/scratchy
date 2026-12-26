job "justmoney.co.za" {
  title      = "JustMoney"
  lang       = "en"
  topics     = ["economy, business and finance"]
  domains    = ["justmoney.co.za"]
  start_urls = [
    "https://www.justmoney.co.za/",
    "https://www.justmoney.co.za/articles/feed.xml",
    "https://www.justmoney.co.za/faqs/feed.xml",
    "https://www.justmoney.co.za/guides/feed.xml",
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
    allow         = ["^/articles/feed\\.xml$", "^/faqs/feed\\.xml$", "^/guides/feed\\.xml$"]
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
    country = "ZA"
  }
}
