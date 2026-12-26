job "meituan.com" {
  domains    = ["meituan.com"]
  start_urls = ["https://www.meituan.com/"]

  rule {
    id            = "articles"
    allow         = ["^/news/N[A-Z]\\d+"]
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

  extractor "article" {
    extends = "article"

    prop "body" {
      type     = "list(string)"
      required = true
      selector {
        kind  = "css"
        value = "div.mt-rich-editor-view p"
      }
    }

    prop "published" {
      type = "date"
      selector {
        kind  = "css"
        value = "section span.dy"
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
