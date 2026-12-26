job "diarioarmenia.org.ar" {
  schedule = "20 5 * * *"
  topics   = ["politics and government"]
  domains  = ["www.diarioarmenia.org.ar"]
  start_urls = [
    "https://www.diarioarmenia.org.ar/",
    "https://www.diarioarmenia.org.ar/category/historia/feed/",
    "https://www.diarioarmenia.org.ar/category/entrevistas/feed/",
    "https://www.diarioarmenia.org.ar/category/opinion/feed/",
    "https://www.diarioarmenia.org.ar/category/institucionales/feed/",
    "https://www.diarioarmenia.org.ar/category/agenda/feed/",
    "https://www.diarioarmenia.org.ar/category/cultura/feed/",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id    = "feeds"
    hosts = ["www.diarioarmenia.org.ar"]
    allow = [
      "^/category/historia/feed/$",
      "^/category/entrevistas/feed/$",
      "^/category/opinion/feed/$",
      "^/category/institucionales/feed/$",
      "^/category/agenda/feed/$",
      "^/category/cultura/feed/$",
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
    country  = "AR"
    city     = "Buenos Aires"
    wikidata = "Q1486"
  }
}
