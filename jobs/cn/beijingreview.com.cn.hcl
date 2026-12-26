job "beijingreview.com.cn" {
  domains    = ["beijingreview.com.cn"]
  start_urls = ["http://www.beijingreview.com.cn/"]

  rule {
    id            = "articles"
    allow         = ["/\\d{6}/t\\d{8}_\\d+\\.html$"]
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
        value = "h4"
      }
    }

    prop "body" {
      type     = "list(string)"
      required = true
      selector {
        kind  = "css"
        value = "div.TRS_Editor p"
      }
    }

    prop "published" {
      type = "date"
      selector {
        kind  = "attr"
        value = "meta[name=publishdate]@content"
      }
    }

    prop "authors" {
      type = "list(string)"
      selector {
        kind  = "attr"
        value = "meta[name=author]@content"
      }
    }
  }

  settings {
    page_limit  = 40
    depth_limit = 2
    delay       = "2s"
    per_host    = 1
  }

  place {
    country = "CN"
  }
}
