job "cand.com.vn" {
  title      = "Báo Công an nhân dân"
  domains    = ["cand.vn"]
  start_urls = ["https://cand.vn/", "https://cand.vn/rss/home.rss"]

  rule {
    id            = "articles"
    allow         = ["-post\\d+\\.html"]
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
    allow         = ["^/rss/home\\.rss$"]
    content_types = ["xml"]
  }

  extractor "article" {
    extends = "article"

    prop "title" {
      required = true
      selector {
        kind  = "css"
        value = "h1.article__title"
      }
    }

    prop "body" {
      type     = "list(string)"
      required = true
      selector {
        kind  = "css"
        value = "div.article__body p"
      }
    }

    prop "published" {
      type = "date"
      selector {
        kind  = "css"
        value = "div.article__meta time"
        then {
          kind  = "regex"
          value = "\\d{1,2}/\\d{1,2}/\\d{4}"
        }
        transform "date" {
          format = "%d/%m/%Y"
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

  place {
    country = "VN"
  }
}
