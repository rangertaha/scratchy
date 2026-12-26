job "patrikparizek.com" {
  enabled  = false
  schedule = "38 12 * * *"
  domains  = ["patrikparizek.com"]
  start_urls = [
    "https://patrikparizek.com/?p=23240",
    "https://patrikparizek.com/?feed=rss2&lang=cs",
    "https://patrikparizek.com/?feed=comments-rss2&lang=cs",
    "https://patrikparizek.com/?feed=rss2&p=23240",
  ]

  rule {
    id            = "feeds"
    hosts         = ["patrikparizek.com"]
    allow         = ["^/\\?feed=rss2\\&lang=cs$", "^/\\?feed=comments\\-rss2\\&lang=cs$", "^/\\?feed=rss2\\&p=23240$"]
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
    country  = "CZ"
    city     = "Beroun"
    wikidata = "Q827041"
  }
}
