job "thepeoplestribune.com" {
  title      = "People's Tribune"
  domains    = ["thepeoplestribune.com"]
  start_urls = ["http://thepeoplestribune.com/", "http://ThePeoplesTribune.com/feed/"]

  rule {
    id            = "articles"
    allow         = ["^/\\d{4}/\\d{2}/\\d{2}/[^/]+/?$"]
    deny          = ["edition/?$"]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id            = "links"
    content_types = ["html"]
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
    allow         = ["^/feed/$"]
    content_types = ["xml"]
  }

  extractor "article" {
    extends = "article"

    prop "title" {
      required = true
      selector {
        kind  = "css"
        value = "h1.singlePageTitle"
      }
    }

    prop "body" {
      type     = "list(string)"
      required = true
      selector {
        kind  = "css"
        value = "div.post > p"
      }
    }
  }

  settings {
    page_limit  = 40
    depth_limit = 2
    delay       = "2s"
    per_host    = 1
  }
}
