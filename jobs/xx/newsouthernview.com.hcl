job "newsouthernview.com" {
  title      = "The New Southern View"
  domains    = ["newsouthernview.com"]
  start_urls = ["http://newsouthernview.com/", "http://www.newsouthernview.com/nsvfeed.xml"]

  rule {
    id            = "articles"
    allow         = ["^/pages/nsv_\\w+\\.html"]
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
    allow         = ["^/nsvfeed\\.xml$"]
    content_types = ["xml"]
  }

  extractor "article" {
    extends = "article"

    prop "title" {
      required = true
      selector {
        kind  = "css"
        value = "title"
      }
    }

    prop "body" {
      type     = "list(string)"
      required = true
      selector {
        kind  = "css"
        value = "p.article_body"
      }
    }

    prop "authors" {
      type = "list(string)"
      selector {
        kind  = "css"
        value = "span.authors_name"
        then {
          kind  = "regex"
          value = "^by (.*)"
        }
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
