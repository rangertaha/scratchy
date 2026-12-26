job "lavenir.net" {
  enabled  = false
  schedule = "19 9 * * *"
  domains  = ["www.lavenir.net"]
  start_urls = [
    "http://www.lavenir.net/",
    "https://www.lavenir.net/arc/outboundfeeds/rss/section/sports?outputType=xml",
    "https://www.lavenir.net/arc/outboundfeeds/rss/news/sports?outputType=xml",
    "https://www.lavenir.net/arc/outboundfeeds/rss/section/culture?outputType=xml",
    "https://www.lavenir.net/arc/outboundfeeds/rss/news/culture?outputType=xml",
    "https://www.lavenir.net/arc/outboundfeeds/rss/section/opinions?outputType=xml",
    "https://www.lavenir.net/arc/outboundfeeds/rss/news/opinions?outputType=xml",
    "https://www.lavenir.net/arc/outboundfeeds/rss/section/actu/belgique?outputType=xml",
    "https://www.lavenir.net/arc/outboundfeeds/rss/news/actu/belgique?outputType=xml",
    "https://www.lavenir.net/arc/outboundfeeds/rss/section/actu?outputType=xml",
    "https://www.lavenir.net/arc/outboundfeeds/rss/news/actu?outputType=xml",
    "https://www.lavenir.net/arc/outboundfeeds/rss/section/lifestyle?outputType=xml",
    "https://www.lavenir.net/arc/outboundfeeds/rss/news/lifestyle?outputType=xml",
    "https://www.lavenir.net/arc/outboundfeeds/rss/section/regions?outputType=xml",
    "https://www.lavenir.net/arc/outboundfeeds/rss/news/regions?outputType=xml",
    "https://www.lavenir.net/arc/outboundfeeds/rss/section/regions/luxembourg?outputType=xml",
    "https://www.lavenir.net/arc/outboundfeeds/rss/news/regions/luxembourg?outputType=xml",
    "https://www.lavenir.net/arc/outboundfeeds/rss/section/regions/namur?outputType=xml",
    "https://www.lavenir.net/arc/outboundfeeds/rss/news/regions/namur?outputType=xml",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id    = "feeds"
    hosts = ["www.lavenir.net"]
    allow = [
      "^/arc/outboundfeeds/rss/section/sports\\?outputType=xml$",
      "^/arc/outboundfeeds/rss/news/sports\\?outputType=xml$",
      "^/arc/outboundfeeds/rss/section/culture\\?outputType=xml$",
      "^/arc/outboundfeeds/rss/news/culture\\?outputType=xml$",
      "^/arc/outboundfeeds/rss/section/opinions\\?outputType=xml$",
      "^/arc/outboundfeeds/rss/news/opinions\\?outputType=xml$",
      "^/arc/outboundfeeds/rss/section/actu/belgique\\?outputType=xml$",
      "^/arc/outboundfeeds/rss/news/actu/belgique\\?outputType=xml$",
      "^/arc/outboundfeeds/rss/section/actu\\?outputType=xml$",
      "^/arc/outboundfeeds/rss/news/actu\\?outputType=xml$",
      "^/arc/outboundfeeds/rss/section/lifestyle\\?outputType=xml$",
      "^/arc/outboundfeeds/rss/news/lifestyle\\?outputType=xml$",
      "^/arc/outboundfeeds/rss/section/regions\\?outputType=xml$",
      "^/arc/outboundfeeds/rss/news/regions\\?outputType=xml$",
      "^/arc/outboundfeeds/rss/section/regions/luxembourg\\?outputType=xml$",
      "^/arc/outboundfeeds/rss/news/regions/luxembourg\\?outputType=xml$",
      "^/arc/outboundfeeds/rss/section/regions/namur\\?outputType=xml$",
      "^/arc/outboundfeeds/rss/news/regions/namur\\?outputType=xml$",
    ]
    content_types = ["xml"]
  }

  rule {
    id            = "articles"
    allow         = ["^/[a-z0-9-]+/?$"]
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
    country  = "BE"
    city     = "Arlon"
    wikidata = "Q12359550"
  }
}
