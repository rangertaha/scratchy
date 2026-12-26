job "gazeta-ra.info" {
  enabled  = false
  schedule = "3 4 * * *"
  domains  = ["gazeta-ra.info"]
  start_urls = [
    "https://gazeta-ra.info/",
    "https://gazeta-ra.info/?format=feed&type=rss",
    "https://gazeta-ra.info/?format=feed&type=atom",
    "https://gazeta-ra.info/politika?format=feed&type=rss",
    "https://gazeta-ra.info/politika?format=feed&type=atom",
    "https://gazeta-ra.info/ekonomika?format=feed&type=rss",
    "https://gazeta-ra.info/ekonomika?format=feed&type=atom",
    "https://gazeta-ra.info/sport?format=feed&type=rss",
    "https://gazeta-ra.info/sport?format=feed&type=atom",
    "https://gazeta-ra.info/obshchestvo?format=feed&type=rss",
    "https://gazeta-ra.info/obshchestvo?format=feed&type=atom",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id    = "feeds"
    hosts = ["gazeta-ra.info"]
    allow = [
      "^/\\?format=feed\\&type=rss$",
      "^/\\?format=feed\\&type=atom$",
      "^/politika\\?format=feed\\&type=rss$",
      "^/politika\\?format=feed\\&type=atom$",
      "^/ekonomika\\?format=feed\\&type=rss$",
      "^/ekonomika\\?format=feed\\&type=atom$",
      "^/sport\\?format=feed\\&type=rss$",
      "^/sport\\?format=feed\\&type=atom$",
      "^/obshchestvo\\?format=feed\\&type=rss$",
      "^/obshchestvo\\?format=feed\\&type=atom$",
    ]
    content_types = ["xml"]
  }

  rule {
    id            = "articles"
    allow         = ["^/[a-z0-9-]+/[a-z0-9-]+/?$"]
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
    country  = "GE"
    city     = "Sokhumi"
    wikidata = "Q40811"
  }
}
