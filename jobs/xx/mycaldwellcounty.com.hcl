job "mycaldwellcounty.com" {
  title      = "Caldwell County News"
  domains    = ["mycaldwellcounty.com"]
  start_urls = ["http://mycaldwellcounty.com/", "http://mycaldwellcounty.com/rss.xml"]

  rule {
    id            = "articles"
    allow         = ["^/(news|opinions|sports|community)/[^/]+"]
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
    allow         = ["^/rss\\.xml$"]
    content_types = ["xml"]
  }

  extractor "article" {
    extends = "article"

    prop "title" {
      required = true
      selector {
        kind  = "css"
        value = "h1.title"
      }
    }

    prop "body" {
      type     = "list(string)"
      required = true
      selector {
        kind  = "css"
        value = "div.field-name-body p"
      }
    }

    prop "published" {
      type = "date"
      selector {
        kind  = "css"
        value = "div.submitted span.date"
        then {
          kind  = "regex"
          value = "\\d{2}/\\d{2}/\\d{4}"
        }
        transform "date" {
          format = "%m/%d/%Y"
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
