job "china.org.cn" {
  domains    = ["china.org.cn"]
  start_urls = ["http://china.org.cn/"]

  rule {
    id            = "articles"
    allow         = ["/\\d{4}-\\d{2}/\\d{2}/content_\\d+\\.s?html?$"]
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
        value = "h1"
      }
    }

    prop "body" {
      type     = "list(string)"
      required = true
      selector {
        kind  = "css"
        value = "div.content p"
      }
    }

    prop "published" {
      type = "date"
      selector {
        kind  = "attr"
        value = "meta[name=publishdate]@content"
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
