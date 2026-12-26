job "elcomercio.pe" {
  schedule = "21 10 * * *"
  topics   = ["politics and government"]
  domains  = ["elcomercio.pe"]
  start_urls = [
    "http://elcomercio.pe/",
    "https://elcomercio.pe/arcio/rss/",
    "https://elcomercio.pe/arcio/rss/category/somos/",
    "https://elcomercio.pe/arcio/rss/category/economia/?ref=ecr",
    "https://elcomercio.pe/arcio/rss/category/mundo/",
    "https://elcomercio.pe/arcio/rss/category/lima/",
    "https://elcomercio.pe/arcio/rss/category/politica/",
    "https://elcomercio.pe/arcio/rss/category/opinion/editorial/",
    "https://elcomercio.pe/arcio/rss/category/videos/",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id    = "feeds"
    hosts = ["elcomercio.pe"]
    allow = [
      "^/arcio/rss/$",
      "^/arcio/rss/category/somos/$",
      "^/arcio/rss/category/economia/\\?ref=ecr$",
      "^/arcio/rss/category/mundo/$",
      "^/arcio/rss/category/lima/$",
      "^/arcio/rss/category/politica/$",
      "^/arcio/rss/category/opinion/editorial/$",
      "^/arcio/rss/category/videos/$",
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
    country  = "PE"
    city     = "Lima"
    wikidata = "Q2868"
  }
}
