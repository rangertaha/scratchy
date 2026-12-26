job "people.com.cn" {
  domains    = ["people.com.cn"]
  start_urls = ["https://www.people.com.cn/"]

  rule {
    id            = "articles"
    allow         = ["^/n\\d?/\\d{4}/\\d{4}/c\\d+-\\d+\\.html"]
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
        value = "div.rm_txt_con p, div.show_text p"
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
        kind  = "css"
        value = "div.author"
      }
      transform "replace" {
        pattern = "^(F_)?\\d+$"
        with    = ""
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
