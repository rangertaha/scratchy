job "bismarcktribune.com" {
  title       = "The Bismarck Tribune"
  description = "The Bismarck Tribune, from Wikidata Q2904709"
  lang        = "en"
  domains     = ["bismarcktribune.com"]
  start_urls  = [
    "https://bismarcktribune.com/",
    "https://bismarcktribune.com/search/?f=rss&t=article&l=50&s=start_time&sd=desc&k%5B%5D=%23topstory",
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
    allow         = ["^/search/\\?f=rss&t=article&l=50&s=start_time&sd=desc&k%5B%5D=%23topstory$"]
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
    country  = "US"
    city     = "Bismarck"
    wikidata = "Q37066"
  }
}
