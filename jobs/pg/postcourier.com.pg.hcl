job "postcourier.com.pg" {
  enabled  = false
  schedule = "4 11 * * *"
  domains  = ["www.postcourier.com.pg"]
  start_urls = [
    "http://www.postcourier.com.pg/",
    "https://www.postcourier.com.pg/feed/",
    "https://www.postcourier.com.pg/comments/feed/",
    "https://www.postcourier.com.pg/web-stories/feed/",
    "https://www.postcourier.com.pg/weekender/feed/",
    "https://www.postcourier.com.pg/leisure/feed/",
    "https://www.postcourier.com.pg/sports/feed/",
    "https://www.postcourier.com.pg/author/jkisselpar/feed/",
    "https://www.postcourier.com.pg/business/feed/",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id    = "feeds"
    hosts = ["www.postcourier.com.pg"]
    allow = [
      "^/feed/$",
      "^/comments/feed/$",
      "^/web\\-stories/feed/$",
      "^/weekender/feed/$",
      "^/leisure/feed/$",
      "^/sports/feed/$",
      "^/author/jkisselpar/feed/$",
      "^/business/feed/$",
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
    country  = "PG"
    city     = "Konedobu"
    wikidata = "Q6429071"
  }
}
