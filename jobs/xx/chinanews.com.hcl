job "chinanews.com" {
  domains    = ["chinanews.com.cn"]
  start_urls = ["https://www.chinanews.com.cn/"]

  rule {
    id            = "articles"
    allow         = ["/\\d{4}/\\d{2}-\\d{2}/\\d+\\.shtml$"]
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

    prop "title" {
      required = true
      selector {
        kind  = "css"
        value = "h1.content_left_title"
      }
    }

    prop "body" {
      type     = "list(string)"
      required = true
      selector {
        kind  = "css"
        value = "div.left_zw p"
      }
    }

    prop "published" {
      type = "date"
      selector {
        kind  = "css"
        value = "span#pubtime_baidu"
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
