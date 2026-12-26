job "graphic.com.gh" {
  enabled  = false
  schedule = "2 16 * * *"
  topics   = ["celebrity", "election", "human interest", "politics and government", "sport"]
  domains  = ["www.graphic.com.gh"]
  start_urls = [
    "https://www.graphic.com.gh/",
    "https://www.graphic.com.gh/?format=feed&type=rss",
    "https://www.graphic.com.gh/?format=feed&type=atom",
  ]

  rule {
    id            = "feeds"
    hosts         = ["www.graphic.com.gh"]
    allow         = ["^/\\?format=feed\\&type=rss$", "^/\\?format=feed\\&type=atom$"]
    content_types = ["xml"]
  }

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
    country  = "GH"
    city     = "Accra"
    wikidata = "Q3761"
  }
}
