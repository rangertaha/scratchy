job "pacificpublishingcompany.com" {
  title      = "Pacific Publishing Newspapers"
  domains    = ["pacificpublishingcompany.com"]
  start_urls = ["https://www.pacificpublishingcompany.com/"]

  rule {
    id            = "articles"
    allow         = ["^/blog/[^/]+/[^/]+"]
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
        value = "div.o_wblog_post_content_field p"
      }
    }

    prop "published" {
      type = "date"
      selector {
        kind  = "css"
        value = "div#o_wblog_post_info"
        then {
          kind  = "regex"
          value = "\\w+ \\d+, \\d{4}"
        }
        transform "date" {
          format = "%B %d, %Y"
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
