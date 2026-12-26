job "banca-del-risparmio.blogspot.com" {
  title      = "Banca del Risparmio"
  lang       = "it"
  topics     = ["economy, business and finance"]
  domains    = ["banca-del-risparmio.blogspot.com"]
  start_urls = [
    "https://banca-del-risparmio.blogspot.com/",
    "https://banca-del-risparmio.blogspot.com/feeds/posts/default",
    "https://banca-del-risparmio.blogspot.com/feeds/posts/default?alt=rss",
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
    allow         = ["^/feeds/posts/default$", "^/feeds/posts/default\\?alt=rss$"]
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
}
