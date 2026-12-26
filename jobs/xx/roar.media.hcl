job "roar.media" {
  domains    = ["roar.global"]
  start_urls = ["https://www.roar.global/"]

  rule {
    id            = "articles"
    allow         = ["^/(newsroom|roar-global-blog)/[^/]+"]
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
        value = "div.w-richtext p"
      }
    }

    prop "published" {
      type = "date"
      selector {
        kind  = "css"
        value = "div.news-header-div"
        then {
          kind  = "regex"
          value = "\\w{3} \\d+, \\d{4}"
        }
        transform "date" {
          format = "%b %d, %Y"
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
