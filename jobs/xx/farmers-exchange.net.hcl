job "farmers-exchange.net" {
  title      = "Farmer's Exchange"
  domains    = ["farmers-exchange.net"]
  start_urls = ["http://farmers-exchange.net/"]

  rule {
    id            = "articles"
    allow         = ["^/detailPage\\.aspx\\?articleID=\\d+"]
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
        value = "div#content h2"
      }
    }

    prop "body" {
      type     = "list(string)"
      required = true
      selector {
        kind  = "css"
        value = "div#content p ~ p"
      }
    }

    prop "published" {
      type = "date"
      selector {
        kind  = "css"
        value = "div#content p"
        then {
          kind  = "regex"
          value = "Published: \\w+, (\\w+ \\d+, \\d{4})"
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
